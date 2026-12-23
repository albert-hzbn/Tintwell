//! A terminal running the user's shell. Alacritty's library does the emulation; this file connects
//! it to the window.

use std::{collections::HashMap, ops::Range, path::PathBuf, sync::Arc};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, TermMode, cell::Flags, color::Colors, viewport_to_point},
    tty::{self, Shell},
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, Bounds, ClipboardItem, Context, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, FontStyle, FontWeight, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement, IntoElement, KeyDownEvent, Keystroke, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, Render, ScrollEvent, SharedString, StrikethroughStyle,
    Style, Styled, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, font, point, px,
    relative, rgb, size,
};

use crate::{
    editor_view::{Copy, Paste},
    theme,
};

#[derive(Clone)]
struct Listener(mpsc::UnboundedSender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        // The other end closes with the window; the terminal is about to stop then.
        let _ = self.0.unbounded_send(event);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct GridSize {
    columns: usize,
    lines: usize,
    cell: gpui::Size<Pixels>,
}

impl GridSize {
    fn window_size(self) -> WindowSize {
        WindowSize {
            num_lines: self.lines as u16,
            num_cols: self.columns as u16,
            cell_width: f32::from(self.cell.width) as u16,
            cell_height: f32::from(self.cell.height) as u16,
        }
    }
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

pub enum TerminalEvent {
    TitleChanged,
    /// The shell ended.
    Closed,
}

pub struct TerminalView {
    term: Arc<FairMutex<Term<Listener>>>,
    input: EventLoopSender,
    size: GridSize,
    pub title: String,
    focus: FocusHandle,
    zoom: f32,
    /// Where the grid was drawn last.
    origin: Point<Pixels>,
    /// Text that an input method is still composing.
    composing: String,
    selecting: bool,
    /// Scrolling by less than a line, kept for the next time.
    scrolled: f32,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        // Ends the reading thread, which hangs up on the shell.
        let _ = self.input.send(Msg::Shutdown);
    }
}

/// A shell and the emulator that reads its output.
pub struct RunningShell {
    term: Arc<FairMutex<Term<Listener>>>,
    input: EventLoopSender,
    events: mpsc::UnboundedReceiver<Event>,
    size: GridSize,
}

impl RunningShell {
    /// Without a `shell`, starts the one from the user's account.
    pub fn start(shell: Option<Vec<String>>, folder: PathBuf) -> std::io::Result<Self> {
        let size = GridSize { columns: 80, lines: 24, cell: gpui::size(px(8.), px(18.)) };
        let mut shell = shell.unwrap_or_default().into_iter();
        let options = tty::Options {
            shell: shell.next().map(|program| Shell::new(program, shell.collect())),
            working_directory: Some(folder),
            env: HashMap::from([
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
                ("TERM_PROGRAM".into(), "texteditor".into()),
            ]),
            ..Default::default()
        };
        let (sender, events) = mpsc::unbounded();
        let listener = Listener(sender);
        let pty = tty::new(&options, size.window_size(), 0)?;
        let term = Arc::new(FairMutex::new(Term::new(Config::default(), &size, listener.clone())));
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let input = event_loop.channel();
        event_loop.spawn();
        Ok(RunningShell { term, input, events, size })
    }
}

impl TerminalView {
    pub fn new(shell: RunningShell, cx: &mut Context<Self>) -> Self {
        let RunningShell { term, input, mut events, size } = shell;
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                // Take what else is waiting, so that floods of output cause one redraw.
                let mut batch = vec![event];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                if this.update(cx, |this, cx| batch.into_iter().for_each(|e| this.handle(e, cx))).is_err() {
                    return;
                }
            }
        })
        .detach();
        TerminalView {
            term,
            input,
            size,
            title: "Terminal".into(),
            focus: cx.focus_handle(),
            zoom: 1.,
            origin: Point::default(),
            composing: String::new(),
            selecting: false,
            scrolled: 0.,
        }
    }

    fn handle(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Wakeup | Event::CursorBlinkingChange | Event::MouseCursorDirty => cx.notify(),
            Event::Title(title) => {
                self.title = title;
                cx.emit(TerminalEvent::TitleChanged);
            }
            Event::ResetTitle => {
                self.title = "Terminal".into();
                cx.emit(TerminalEvent::TitleChanged);
            }
            Event::PtyWrite(text) => self.send(text.into_bytes()),
            Event::ColorRequest(index, format) => {
                let color = self.term.lock().colors()[index].unwrap_or_else(|| default_color(index));
                self.send(format(color).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => self.send(format(self.size.window_size()).into_bytes()),
            Event::ChildExit(_) | Event::Exit => cx.emit(TerminalEvent::Closed),
            // Programs, possibly on other machines, do not get to use the clipboard.
            Event::ClipboardStore(..) | Event::ClipboardLoad(..) | Event::Bell => {}
        }
    }

    /// Sends bytes to the program in the terminal.
    fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.input.send(Msg::Input(bytes.into()));
        }
    }

    fn type_bytes(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        self.send(bytes);
        cx.notify();
    }

    /// Types text as pasted, which shells do not run before Enter is pressed.
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        // The text must not be able to end the paste itself.
        let text = text.replace('\x1b', "");
        self.type_bytes(
            if bracketed { format!("\x1b[200~{text}\x1b[201~").into_bytes() } else { text.into_bytes() },
            cx,
        );
    }

    /// Pastes text and presses Enter.
    pub fn run(&mut self, text: &str, cx: &mut Context<Self>) {
        self.paste_text(text.trim_end(), cx);
        self.send(vec![b'\r']);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.term.lock().grid_mut().clear_history();
        // Ctrl+L makes the shell draw its prompt again.
        self.type_bytes(vec![0x0c], cx);
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom;
        cx.notify();
    }

    /// What is on the screen, without trailing spaces.
    pub fn screen_text(&self) -> String {
        let term = self.term.lock();
        let bottom = GridPoint::new(term.bottommost_line(), term.last_column());
        term.bounds_to_string(GridPoint::new(Line(0), Column(0)), bottom).trim_end().to_owned()
    }

    /// The number of columns and lines.
    pub fn grid_size(&self) -> (usize, usize) {
        (self.size.columns, self.size.lines)
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.term.lock().selection_to_string().filter(|t| !t.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        if let Some(bytes) = key_bytes(&event.keystroke, app_cursor) {
            self.type_bytes(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn cell_at(&self, at: Point<Pixels>) -> (GridPoint, Side) {
        let x = ((at.x - self.origin.x) / self.size.cell.width).max(0.);
        let y = ((at.y - self.origin.y) / self.size.cell.height).max(0.);
        let column = (x as usize).min(self.size.columns - 1);
        let line = (y as usize).min(self.size.lines - 1);
        let side = if x.fract() > 0.5 || x as usize > column { Side::Right } else { Side::Left };
        let offset = self.term.lock().grid().display_offset();
        (viewport_to_point(offset, GridPoint::new(line, Column(column))), side)
    }

    /// The web address at a place, even if it goes on over several lines.
    fn link_at(&self, at: GridPoint) -> Option<String> {
        let term = self.term.lock();
        let (start, end) = (term.line_search_left(at), term.line_search_right(at));
        let line = term.bounds_to_string(start, end);
        let before = term.bounds_to_string(start, at).chars().count().saturating_sub(1);
        find_link(&line, before)
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (at, side) = self.cell_at(event.position);
        if event.modifiers.secondary(cx)
            && let Some(link) = self.link_at(at)
        {
            cx.open_url(&link);
            return;
        }
        let kind = match event.click_count {
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        self.term.lock().selection = Some(Selection::new(kind, at, side));
        self.selecting = true;
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
        }
        if self.selecting {
            let (at, side) = self.cell_at(event.position);
            if let Some(selection) = &mut self.term.lock().selection {
                selection.update(at, side);
            }
            cx.notify();
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.scrolled += event.delta.pixel_delta(self.size.cell.height).y / self.size.cell.height;
        let lines = self.scrolled.trunc();
        self.scrolled -= lines;
        let lines = lines as i32;
        let mut term = self.term.lock();
        let mode = *term.mode();
        if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // Full-screen programs such as `less` have no history; they get arrow keys.
            drop(term);
            let key = if lines > 0 { "up" } else { "down" };
            let key = Keystroke { key: key.into(), ..Default::default() };
            let bytes = key_bytes(&key, mode.contains(TermMode::APP_CURSOR)).unwrap_or_default();
            self.send(bytes.repeat(lines.unsigned_abs() as usize));
        } else {
            term.scroll_display(Scroll::Delta(lines));
        }
        cx.notify();
    }

    fn resize(&mut self, new: GridSize) {
        if self.size != new {
            self.size = new;
            self.term.lock().resize(new);
            let _ = self.input.send(Msg::Resize(new.window_size()));
        }
    }
}

/// The web address around a character of a line.
fn find_link(line: &str, at: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let ends = |c: &char| c.is_whitespace() || c.is_control() || "<>\"'`{}|\\".contains(*c);
    if ends(chars.get(at)?) {
        return None;
    }
    let start = chars[..at].iter().rposition(ends).map_or(0, |i| i + 1);
    let end = chars[at..].iter().position(ends).map_or(chars.len(), |i| at + i);
    let word: String = chars[start..end].iter().collect();
    let begin = word.find("https://").or_else(|| word.find("http://"))?;
    let link = word[begin..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
    (word[..begin].chars().count() <= at - start).then(|| link.to_owned())
}

/// What xterm sends for keys that do not simply type text.
fn key_bytes(key: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform {
        return None;
    }
    let modifier = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let plain = modifier == 1;
    let letter = |c: char| {
        let start = if app_cursor && plain { "\x1bO" } else { "\x1b[" };
        if plain { format!("{start}{c}") } else { format!("\x1b[1;{modifier}{c}") }
    };
    let number = |n: u8| if plain { format!("\x1b[{n}~") } else { format!("\x1b[{n};{modifier}~") };
    let function = |c: char| if plain { format!("\x1bO{c}") } else { format!("\x1b[1;{modifier}{c}") };
    let escape = if m.alt { "\x1b" } else { "" };
    let text = match key.key.as_str() {
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => function('P'),
        "f2" => function('Q'),
        "f3" => function('R'),
        "f4" => function('S'),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        "enter" => format!("{escape}\r"),
        "escape" => format!("{escape}\x1b"),
        "tab" if m.shift => "\x1b[Z".into(),
        "tab" => format!("{escape}\t"),
        "backspace" if m.control => format!("{escape}\x08"),
        "backspace" => format!("{escape}\x7f"),
        "space" if m.control => format!("{escape}\0"),
        "space" if m.alt => "\x1b ".into(),
        other => {
            let mut chars = other.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            if m.control {
                let code = match c.to_ascii_lowercase() {
                    c @ 'a'..='z' => c as u8 - b'a' + 1,
                    '@' | '2' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '-' | '/' | '7' => 0x1f,
                    '8' => 0x7f,
                    _ => return None,
                };
                format!("{escape}{}", code as char)
            } else if m.alt {
                let typed = key.key_char.clone().filter(|_| !cfg!(target_os = "macos"));
                format!("\x1b{}", typed.unwrap_or_else(|| other.to_owned()))
            } else {
                // Ordinary text, which arrives through the input method.
                return None;
            }
        }
    };
    Some(text.into_bytes())
}

const PALETTE: [u32; 16] = [
    0x2b2d30, 0xf26d6d, 0x7fc77f, 0xe5b454, 0x5fa8f5, 0xc58af0, 0x56c2c9, 0xc9ccd1, 0x6b7079, 0xff8a8a,
    0x9be09b, 0xf5cd78, 0x86c1ff, 0xd9a8ff, 0x7bdde3, 0xf2f3f5,
];

fn from_hex(hex: u32) -> Rgb {
    Rgb { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8 }
}

const BACKGROUND: usize = NamedColor::Background as usize;

/// The color with an index in alacritty's table: 256 colors, then foreground, background and cursor.
fn default_color(index: usize) -> Rgb {
    match index {
        0..16 => from_hex(PALETTE[index]),
        16..232 => {
            let level = |n: usize| if n == 0 { 0 } else { (55 + 40 * n) as u8 };
            let index = index - 16;
            Rgb { r: level(index / 36), g: level(index / 6 % 6), b: level(index % 6) }
        }
        232..=255 => {
            let gray = (8 + 10 * (index - 232)) as u8;
            Rgb { r: gray, g: gray, b: gray }
        }
        BACKGROUND => from_hex(0x18191b),
        // The dimmed versions of the first eight.
        259..267 => {
            let c = from_hex(PALETTE[index - 259]);
            let dim = |v: u8| (v as u16 * 2 / 3) as u8;
            Rgb { r: dim(c.r), g: dim(c.g), b: dim(c.b) }
        }
        _ => from_hex(0xd4d6da),
    }
}

fn resolve(color: Color, bold: bool, table: &Colors) -> Hsla {
    let index = match color {
        Color::Spec(c) => return to_hsla(c),
        Color::Indexed(i) => i as usize,
        Color::Named(name) => name as usize,
    };
    // Programs expect bold to brighten the first eight colors.
    let index = if bold && index < 8 { index + 8 } else { index };
    to_hsla(table[index].unwrap_or_else(|| default_color(index)))
}

fn to_hsla(c: Rgb) -> Hsla {
    rgb((c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32).into()
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .cursor(gpui::CursorStyle::IBeam)
            .bg(to_hsla(default_color(NamedColor::Background as usize)))
            .font(font(theme::FONT))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
            .on_scroll(cx.listener(Self::scroll))
            .child(TerminalElement(cx.entity()))
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composing.is_empty()).then(|| 0..self.composing.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing.clear();
        self.type_bytes(text.as_bytes().to_vec(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing = text.to_owned();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cursor = self.term.lock().grid().cursor.point;
        let cell = self.size.cell;
        let at = point(cell.width * cursor.column.0 as f32, cell.height * cursor.line.0 as f32);
        Some(Bounds::new(self.origin + at, cell))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

struct TerminalElement(Entity<TerminalView>);

/// Text in one style, starting at a cell.
struct Batch {
    at: Point<Pixels>,
    columns: usize,
    text: String,
    run: TextRun,
    background: Option<Hsla>,
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let base = window.text_style().font();
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let focused = focus.is_focused(window);
        let zoom = self.0.read(cx).zoom;
        let font_size = px(theme::FONT_SIZE * zoom);
        let plain = |text: &str, color: Hsla| TextRun {
            len: text.len(),
            font: base.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shape = |window: &Window, text: String, run: TextRun, width| {
            window.text_system().shape_line(SharedString::from(text), font_size, &[run], width)
        };
        let measured = shape(window, "0".into(), plain("0", theme::text().into()), None).width();
        let cell = size(measured, px((theme::FONT_SIZE * 1.3 * zoom).round()));
        let origin = bounds.origin + point(px(8.), px(4.));
        let columns = ((bounds.size.width - px(12.)) / cell.width) as usize;
        let lines = ((bounds.size.height - px(8.)) / cell.height) as usize;
        self.0.update(cx, |view, _| {
            view.origin = origin;
            view.resize(GridSize { columns: columns.max(2), lines: lines.max(1), cell });
        });

        let view = self.0.read(cx);
        let mut batches: Vec<Batch> = vec![];
        let place =
            |line: i32, column: usize| origin + point(cell.width * column as f32, cell.height * line as f32);
        let cursor = {
            let term = view.term.lock();
            let content = term.renderable_content();
            let offset = content.display_offset as i32;
            // Extends the last batch only when the cell is its direct neighbour.
            let mut next = None;
            for item in content.display_iter {
                let flags = item.flags;
                if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                let bold = flags.contains(Flags::BOLD);
                let mut color = resolve(item.fg, bold, content.colors);
                let mut back = resolve(item.bg, false, content.colors);
                let mut has_back = item.bg != Color::Named(NamedColor::Background);
                if flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut color, &mut back);
                    has_back = true;
                }
                if flags.contains(Flags::DIM) {
                    color.a *= 0.66;
                }
                if content.selection.is_some_and(|s| s.contains(item.point)) {
                    (back, has_back) = (theme::selection().into(), true);
                }
                let hidden = flags.contains(Flags::HIDDEN) || item.c == '\t';
                let mut text = String::from(if hidden { ' ' } else { item.c });
                text.extend(item.zerowidth().into_iter().flatten());
                let background = has_back.then_some(back);
                let line = flags.intersects(Flags::ALL_UNDERLINES).then(|| UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: flags.contains(Flags::UNDERCURL),
                });
                if text == " " && background.is_none() && line.is_none() {
                    next = None;
                    continue;
                }
                let mut face = base.clone();
                if bold {
                    face.weight = FontWeight::BOLD;
                }
                if flags.contains(Flags::ITALIC) {
                    face.style = FontStyle::Italic;
                }
                let strike = flags.contains(Flags::STRIKEOUT);
                let run = TextRun {
                    len: text.len(),
                    font: face,
                    color,
                    background_color: None,
                    underline: line,
                    strikethrough: strike
                        .then(|| StrikethroughStyle { color: Some(color), thickness: px(1.) }),
                };
                let wide = flags.contains(Flags::WIDE_CHAR);
                let simple = !wide && item.c.is_ascii() && item.zerowidth().is_none();
                match batches.last_mut() {
                    Some(last)
                        if simple
                            && next == Some(item.point)
                            && last.background == background
                            && TextRun { len: run.len, ..last.run.clone() } == run =>
                    {
                        last.text.push_str(&text);
                        last.run.len += text.len();
                        last.columns += 1;
                    }
                    _ => batches.push(Batch {
                        at: place(item.point.line.0 + offset, item.point.column.0),
                        columns: if wide { 2 } else { 1 },
                        text,
                        run,
                        background,
                    }),
                }
                // Other scripts may not fit the grid, so each such character is placed by itself.
                next = simple.then(|| GridPoint::new(item.point.line, item.point.column + 1usize));
            }
            let cursor = content.cursor;
            (cursor.shape != CursorShape::Hidden)
                .then(|| (place(cursor.point.line.0 + offset, cursor.point.column.0), cursor.shape))
        };
        let composing = view.composing.clone();

        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for batch in &batches {
                if let Some(color) = batch.background {
                    let area = size(cell.width * batch.columns as f32, cell.height);
                    window.paint_quad(fill(Bounds::new(batch.at, area), color));
                }
            }
            for batch in batches {
                let width = (batch.columns == batch.text.len()).then_some(cell.width);
                let line = shape(window, batch.text, batch.run, width);
                let _ = line.paint(batch.at, cell.height, TextAlign::Left, None, window, cx);
            }
            let Some((at, shape_of_cursor)) = cursor else { return };
            let color = theme::cursor();
            if !composing.is_empty() {
                let run = plain(&composing, theme::text().into());
                let line = shape(window, composing, run, None);
                window.paint_quad(fill(Bounds::new(at, size(line.width(), cell.height)), theme::panel()));
                let _ = line.paint(at, cell.height, TextAlign::Left, None, window, cx);
            } else if !focused {
                window.paint_quad(gpui::outline(Bounds::new(at, cell), color, gpui::BorderStyle::Solid));
            } else {
                let area = match shape_of_cursor {
                    CursorShape::Beam => Bounds::new(at, size(px(2.), cell.height)),
                    CursorShape::Underline => {
                        Bounds::new(at + point(px(0.), cell.height - px(2.)), size(cell.width, px(2.)))
                    }
                    _ => Bounds::new(at, cell),
                };
                let see_through = Hsla { a: 0.6, ..color.into() };
                window.paint_quad(fill(area, if area.size == cell { see_through } else { color.into() }));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(key: &'static str) -> Option<String> {
        key_bytes(&Keystroke::parse(key).unwrap(), false).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn keys_are_sent_as_xterm_does() {
        assert_eq!(bytes("ctrl-c").unwrap(), "\x03");
        assert_eq!(bytes("ctrl-[").unwrap(), "\x1b");
        assert_eq!(bytes("up").unwrap(), "\x1b[A");
        assert_eq!(bytes("ctrl-left").unwrap(), "\x1b[1;5D");
        assert_eq!(bytes("shift-tab").unwrap(), "\x1b[Z");
        assert_eq!(bytes("delete").unwrap(), "\x1b[3~");
        assert_eq!(bytes("ctrl-delete").unwrap(), "\x1b[3;5~");
        assert_eq!(bytes("alt-b").unwrap(), "\x1bb");
        assert_eq!(bytes("backspace").unwrap(), "\x7f");
        assert_eq!(bytes("a"), None, "text comes from the input method");
        assert_eq!(key_bytes(&Keystroke::parse("up").unwrap(), true).unwrap(), b"\x1bOA");
    }

    #[test]
    fn links_are_found() {
        let line = "Visit (https://login.example.com/a?b=c&d=1), or press Enter";
        for at in [7, 20, 40] {
            assert_eq!(find_link(line, at).as_deref(), Some("https://login.example.com/a?b=c&d=1"));
        }
        assert_eq!(find_link(line, 2), None);
        assert_eq!(find_link(line, 6), None, "before the address");
        assert_eq!(find_link("file:///etc/passwd", 9), None, "only web addresses");
    }

    #[test]
    fn the_color_table_matches_xterm() {
        assert_eq!(default_color(16), from_hex(0x000000));
        assert_eq!(default_color(196), from_hex(0xff0000));
        assert_eq!(default_color(231), from_hex(0xffffff));
        assert_eq!(default_color(255), from_hex(0xeeeeee));
    }
}
