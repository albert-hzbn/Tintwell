//! A terminal running the user's shell. Alacritty's library does the emulation; this file connects
//! it to the window.

mod colors;
mod element;
mod keys;
mod typing;

use colors::{default_color, to_hsla};
use element::TerminalElement;
use keys::key_bytes;

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, TermMode, viewport_to_point},
    tty::{self, Shell},
    vte::ansi::NamedColor,
};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point,
    Render, ScrollEvent, Styled, Window, div, px,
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
                ("TERM_PROGRAM".into(), "tintwell".into()),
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

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .cursor(gpui::CursorStyle::IBeam)
            .bg(to_hsla(default_color(NamedColor::Background as usize)))
            .font(theme::code_font())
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
