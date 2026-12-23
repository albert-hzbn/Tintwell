//! Draws an `Editor` and turns input into commands.

use std::ops::Range;

use editor::{DisplayLine, Editor, Motion, Selection};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontStyle, FontWeight, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    Render, ScrollEvent, ShapedLine, SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use syntax::{Highlighter, Kind};
use text::{Anchor, Author, Bias, Buffer, Change, Edit, EditError, Snapshot};

use crate::{
    problem::{Diagnostic, Severity},
    theme,
};

actions!(
    editor,
    [
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        LineStart,
        LineEnd,
        DocumentStart,
        DocumentEnd,
        PageUp,
        PageDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectLineStart,
        SelectLineEnd,
        SelectDocumentStart,
        SelectDocumentEnd,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        SingleCursor,
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        NewLine,
        Indent,
        Outdent,
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
    ]
);

/// Keys for moving and typing, the same as in VS Code. Menu items bring their own keys.
/// Of the scroll bar.
const BAR_WIDTH: f32 = 14.;

pub fn bind_keys(cx: &mut App) {
    macro_rules! bind {
        ($context:literal; $($keys:literal => $action:expr),* $(,)?) => {
            $(crate::bind(cx, $keys, Box::new($action), $context);)*
        };
    }
    bind! { "Editor";
        "left" => Left, "right" => Right, "home" => LineStart, "end" => LineEnd,
        "shift-left" => SelectLeft, "shift-right" => SelectRight,
        "shift-home" => SelectLineStart, "shift-end" => SelectLineEnd,
        "backspace" => Backspace, "shift-backspace" => Backspace, "delete" => Delete,
    }
    // In single-line inputs these keys belong to whatever holds the input.
    bind! { "Editor && !single";
        "up" => Up, "down" => Down, "pageup" => PageUp, "pagedown" => PageDown,
        "shift-up" => SelectUp, "shift-down" => SelectDown,
        "shift-pageup" => SelectPageUp, "shift-pagedown" => SelectPageDown,
        "enter" => NewLine,
        "tab" => Indent, "shift-tab" => Outdent,
    }
    // And these to the notebook around a cell.
    bind! { "Editor && !single && !cell"; "escape" => SingleCursor, "shift-enter" => NewLine }
    if cfg!(target_os = "macos") {
        bind! { "Editor";
            "alt-left" => WordLeft, "alt-right" => WordRight,
            "alt-shift-left" => SelectWordLeft, "alt-shift-right" => SelectWordRight,
            "cmd-left" => LineStart, "cmd-right" => LineEnd,
            "cmd-shift-left" => SelectLineStart, "cmd-shift-right" => SelectLineEnd,
            "cmd-up" => DocumentStart, "cmd-down" => DocumentEnd,
            "cmd-shift-up" => SelectDocumentStart, "cmd-shift-down" => SelectDocumentEnd,
            "alt-backspace" => DeleteWordLeft, "alt-delete" => DeleteWordRight,
        }
    } else {
        bind! { "Editor";
            "ctrl-left" => WordLeft, "ctrl-right" => WordRight,
            "ctrl-shift-left" => SelectWordLeft, "ctrl-shift-right" => SelectWordRight,
            "ctrl-home" => DocumentStart, "ctrl-end" => DocumentEnd,
            "ctrl-shift-home" => SelectDocumentStart, "ctrl-shift-end" => SelectDocumentEnd,
            "ctrl-backspace" => DeleteWordLeft, "ctrl-delete" => DeleteWordRight,
            "ctrl-y" => Redo, "ctrl-insert" => Copy, "shift-insert" => Paste, "shift-delete" => Cut,
        }
    }
}

pub enum EditorEvent {
    /// The text changed, by anyone. Events arrive after the update that caused them, when there
    /// may have been further changes, so each brings the text that it led to.
    Changed(Vec<Change>, Snapshot),
    /// A right click at a place in the window.
    MenuWanted(Point<Pixels>),
    /// The cursor of a cell should be seen. It is between these heights in the window.
    Reveal(Range<Pixels>),
}

struct Mark {
    owner: String,
    start: Anchor,
    end: Anchor,
    severity: Severity,
    message: String,
}

pub struct EditorView {
    editor: Editor,
    focus: FocusHandle,
    /// The line at the top of the view. Lines rather than pixels, because 32-bit pixel offsets
    /// become inexact in files with millions of lines.
    top: f64,
    left: Pixels,
    /// Scroll to the newest cursor in the next frame.
    reveal: bool,
    /// Text that an input method is still composing.
    composing: Option<Range<usize>>,
    /// Where the mouse button went down, while selecting.
    drag: Option<Range<usize>>,
    marks: Vec<Mark>,
    /// Ranges of `marks` in a given version of the text.
    mark_ranges: (u64, Vec<Range<usize>>),
    /// Search matches in the current text, sorted.
    matches: Vec<Range<usize>>,
    /// For inputs such as the search field: one line, without line numbers.
    single_line: bool,
    /// Shows dots instead of the text.
    masked: bool,
    /// For the cells of a notebook: as high as its text, so that others scroll it.
    pub is_cell: bool,
    /// Commands may look at the text and select in it, but not change it.
    pub read_only: bool,
    placeholder: SharedString,
    pub line_numbers: bool,
    zoom: f32,
    /// Where the scroll bar was grabbed, from its top.
    grabbed: Option<Pixels>,
    drawn: Option<Drawn>,
    colors: Highlighter,
    language: &'static str,
    /// Colors are being worked out in the background.
    coloring: bool,
}

/// What the last frame showed, for finding the text under the mouse.
struct Drawn {
    bounds: Bounds<Pixels>,
    text_left: Pixels,
    first: usize,
    lines: Vec<DrawnLine>,
}

struct DrawnLine {
    start: usize,
    display: DisplayLine,
    shaped: ShapedLine,
}

impl DrawnLine {
    fn x(&self, offset: usize) -> Pixels {
        self.shaped.x_for_index(self.display.to_display(offset.saturating_sub(self.start)))
    }

    fn offset(&self, x: Pixels) -> usize {
        // A placeholder is longer than the empty text it stands for.
        let index = self.shaped.closest_index_for_x(x).min(self.display.text.len());
        self.start + self.display.from_display(index)
    }
}

impl EventEmitter<EditorEvent> for EditorView {}

impl Focusable for EditorView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EditorView {
    pub fn new(editor: Editor, cx: &mut Context<Self>) -> Self {
        let colors = Highlighter::new("plaintext", editor.snapshot());
        EditorView {
            editor,
            focus: cx.focus_handle(),
            top: 0.,
            left: px(0.),
            reveal: false,
            composing: None,
            drag: None,
            marks: vec![],
            mark_ranges: (u64::MAX, vec![]),
            matches: vec![],
            single_line: false,
            masked: false,
            is_cell: false,
            read_only: false,
            placeholder: SharedString::default(),
            line_numbers: true,
            zoom: 1.,
            grabbed: None,
            drawn: None,
            colors,
            language: "plaintext",
            coloring: false,
        }
    }

    pub fn single_line(placeholder: &str, cx: &mut Context<Self>) -> Self {
        let mut view = Self::new(Editor::new(Buffer::new("")), cx);
        view.single_line = true;
        view.line_numbers = false;
        view.placeholder = placeholder.to_owned().into();
        view
    }

    /// A field that does not show what is typed.
    pub fn password(placeholder: &str, cx: &mut Context<Self>) -> Self {
        let mut view = Self::single_line(placeholder, cx);
        view.masked = true;
        view
    }

    /// Starts over with another text, which cannot be undone.
    pub fn set_content(&mut self, text: &str, cx: &mut Context<Self>) {
        self.editor = Editor::new(Buffer::new(text));
        self.colors = Highlighter::new("plaintext", self.editor.snapshot());
        self.matches.clear();
        self.marks.clear();
        self.mark_ranges.0 = u64::MAX;
        cx.notify();
    }

    pub fn set_tab_size(&mut self, size: usize) {
        self.editor.tab_size = size;
    }

    /// The scale of the text, where 1 is normal.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom;
        cx.notify();
    }

    pub fn language(&self) -> &'static str {
        self.language
    }

    pub fn set_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        self.language = language;
        self.colors = Highlighter::new(language, self.editor.snapshot());
        cx.notify();
    }

    /// Works out the colors of what is on screen, until there is nothing left to do.
    fn color(&mut self, cx: &mut Context<Self>) {
        if self.coloring {
            return;
        }
        let Some(mut job) = self.colors.next_job() else { return };
        self.coloring = true;
        cx.spawn(async move |this, cx| {
            loop {
                let done = cx.background_spawn(async move { job.run() }).await;
                let next = this.update(cx, |this, cx| {
                    if this.colors.accept(done) {
                        cx.notify();
                    }
                    let next = this.colors.next_job();
                    this.coloring = next.is_some();
                    next
                });
                let Ok(Some(next)) = next else { break };
                job = next;
            }
        })
        .detach();
    }

    fn font_size(&self) -> f32 {
        // Fields belong to what is around the text.
        if self.single_line { theme::window_font_size() + 1. } else { theme::font_size() }
    }

    pub fn line_height(&self) -> Pixels {
        px((self.font_size() * 22. / 15. * self.zoom).round())
    }

    /// The height of all lines.
    pub fn whole_height(&self) -> Pixels {
        self.line_height() * self.editor.buffer().snapshot().rope().len_lines() as f32
    }

    pub fn text(&self) -> String {
        self.editor.buffer().text()
    }

    /// Replaces everything, as when an input is filled in, and selects it.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.update(cx, |e| {
            e.select_all();
            let changes = e.insert(text);
            e.select_all();
            changes
        });
    }

    /// Marks search matches, which must be valid in the current text.
    pub fn set_matches(&mut self, matches: Vec<Range<usize>>, cx: &mut Context<Self>) {
        self.matches = matches;
        cx.notify();
    }

    pub fn matches(&self) -> &[Range<usize>] {
        &self.matches
    }

    /// Selects a range and scrolls to it.
    pub fn show(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.update(cx, |e| {
            e.select(vec![Selection::new(range.start, range.end)]);
            vec![]
        });
    }

    /// The nearest diagnostic after the cursor, or before it, starting over at the end.
    pub fn next_problem(&mut self, forward: bool) -> Option<Range<usize>> {
        self.resolve_marks();
        let here = self.editor.newest().range().start;
        let mut ranges = self.mark_ranges.1.clone();
        ranges.sort_by_key(|r| (r.start, r.end));
        let found = if forward {
            ranges.iter().find(|r| r.start > here).or(ranges.first())
        } else {
            ranges.iter().rfind(|r| r.start < here).or(ranges.last())
        };
        found.cloned()
    }

    pub fn has_problems(&self) -> bool {
        !self.marks.is_empty()
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn first_visible_line(&self) -> usize {
        self.top as usize
    }

    /// Runs a command, then shows the cursor and reports changes.
    pub fn update(&mut self, cx: &mut Context<Self>, command: impl FnOnce(&mut Editor) -> Vec<Change>) {
        self.composing = None;
        let mut changes = command(&mut self.editor);
        if self.read_only && !changes.is_empty() {
            self.editor.undo();
            changes.clear();
        }
        if !changes.is_empty() {
            self.matches.clear();
        }
        self.reveal = true;
        self.report(changes, cx);
    }

    fn report(&mut self, changes: Vec<Change>, cx: &mut Context<Self>) {
        if !changes.is_empty() {
            self.colors.edited(&changes, self.editor.snapshot());
            cx.emit(EditorEvent::Changed(changes, self.editor.snapshot()));
        }
        cx.notify();
    }

    /// Applies edits by an extension or agent without moving the view.
    pub fn apply(
        &mut self,
        author: Author,
        edits: Vec<Edit>,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        let changes = self.editor.apply(author, edits)?;
        self.matches.clear();
        self.report(changes, cx);
        Ok(())
    }

    /// Remembers a range so that it can be found again after edits.
    pub fn anchors(&mut self, range: Range<usize>) -> Option<(Anchor, Anchor)> {
        let start = self.editor.anchor(range.start, Bias::Right).ok()?;
        let end = if range.is_empty() { start } else { self.editor.anchor(range.end, Bias::Left).ok()? };
        Some((start, end))
    }

    pub fn seal(&mut self) {
        self.editor.seal();
    }

    /// Replaces the diagnostics that one source reported.
    pub fn set_diagnostics(&mut self, owner: &str, diagnostics: &[Diagnostic], cx: &mut Context<Self>) {
        self.marks.retain(|m| m.owner != owner);
        let text = self.editor.snapshot();
        for d in diagnostics {
            let start = text.utf16_to_byte(d.start);
            let end = text.utf16_to_byte(d.end).max(start);
            let anchors = self
                .editor
                .anchor(start, Bias::Right)
                .and_then(|s| Ok((s, self.editor.anchor(end, Bias::Left)?)));
            if let Ok((start, end)) = anchors {
                let message = d.message.clone();
                self.marks.push(Mark { owner: owner.into(), start, end, severity: d.severity, message });
            }
        }
        self.mark_ranges.0 = u64::MAX;
        cx.notify();
    }

    pub fn clear_diagnostics(&mut self, cx: &mut Context<Self>) {
        self.marks.clear();
        self.mark_ranges.0 = u64::MAX;
        cx.notify();
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.marks.iter().filter(|m| m.severity == severity).count()
    }

    /// The most serious diagnostic at the cursor.
    pub fn message_at_cursor(&mut self) -> Option<(Severity, String)> {
        let head = self.editor.newest().head;
        self.resolve_marks();
        let here =
            self.marks.iter().zip(&self.mark_ranges.1).filter(|(_, r)| r.start <= head && head <= r.end);
        let worst = here.min_by_key(|(m, _)| m.severity as u8)?.0;
        Some((worst.severity, worst.message.clone()))
    }

    fn resolve_marks(&mut self) {
        let version = self.editor.buffer().version();
        if self.mark_ranges.0 != version {
            let anchors: Vec<_> = self.marks.iter().flat_map(|m| [m.start, m.end]).collect();
            let offsets = self.editor.buffer().resolve(&anchors);
            self.mark_ranges = (version, offsets.chunks(2).map(|o| o[0]..o[1].max(o[0])).collect());
        }
    }

    fn page(&self) -> usize {
        let height = self.drawn.as_ref().map_or(px(0.), |d| d.bounds.size.height);
        ((height / self.line_height()) as usize).saturating_sub(1).max(1)
    }

    fn go(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        self.update(cx, |e| {
            e.go(motion, extend);
            vec![]
        });
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.editor.copy()));
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        let mut copied = String::new();
        self.update(cx, |e| {
            let (text, changes) = e.cut();
            copied = text;
            changes
        });
        cx.write_to_clipboard(ClipboardItem::new_string(copied));
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            if self.single_line {
                text = text.lines().collect::<Vec<_>>().join(" ");
            }
            self.update(cx, |e| e.paste(&text));
        }
    }

    fn single_cursor(&mut self, _: &SingleCursor, _: &mut Window, cx: &mut Context<Self>) {
        self.update(cx, |e| {
            let newest = e.newest();
            let one = if e.selections().len() > 1 { newest } else { Selection::cursor(newest.head) };
            e.select(vec![one]);
            vec![]
        });
    }

    /// The text offset nearest to a point in the window.
    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let drawn = self.drawn.as_ref()?;
        let line = self.top + ((position.y - drawn.bounds.top()) / self.line_height()) as f64;
        let index = (line.max(0.) as usize).saturating_sub(drawn.first);
        let line = drawn.lines.get(index).or(drawn.lines.last())?;
        let offset = line.offset(position.x - drawn.text_left + self.left);
        Some(offset.min(self.editor.buffer().len()))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(bar) = self.scroll_bar().filter(|bar| event.position.x >= bar.left()) {
            let inside = bar.top() <= event.position.y && event.position.y <= bar.bottom();
            self.grabbed = Some(if inside { event.position.y - bar.top() } else { bar.size.height / 2. });
            return self.drag_bar(event.position.y, cx);
        }
        let Some(at) = self.offset_at(event.position) else { return };
        let picked = match event.click_count {
            1 => at..at,
            2 => self.editor.word_at(at),
            _ => {
                let text = self.editor.snapshot();
                let line = text.rope().byte_to_line(at);
                let end = if line + 1 < text.rope().len_lines() {
                    text.rope().line_to_byte(line + 1)
                } else {
                    text.len()
                };
                text.rope().line_to_byte(line)..end
            }
        };
        let mut selections = if event.modifiers.alt { self.editor.selections().to_vec() } else { vec![] };
        if event.modifiers.shift && event.click_count == 1 {
            let anchor = self.editor.newest().anchor;
            self.drag = Some(anchor..anchor);
            selections.push(Selection::new(anchor, at));
        } else {
            selections.push(Selection::new(picked.start, picked.end));
            self.drag = Some(picked);
        }
        self.composing = None;
        self.editor.select(selections);
        cx.notify();
    }

    fn right_click(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(at) = self.offset_at(event.position)
            && !self.editor.selections().iter().any(|s| s.range().start <= at && at <= s.range().end)
        {
            self.editor.select(vec![Selection::cursor(at)]);
        }
        cx.emit(EditorEvent::MenuWanted(event.position));
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            self.grabbed = None;
        }
        if self.grabbed.is_some() {
            return self.drag_bar(event.position.y, cx);
        }
        let (Some(origin), Some(at)) = (self.drag.clone(), self.offset_at(event.position)) else { return };
        // Keep the word or line that was picked first inside the selection.
        let selection = if at < origin.start {
            Selection::new(origin.end, at)
        } else {
            Selection::new(origin.start, at.max(origin.end))
        };
        self.editor.select(vec![selection]);
        self.reveal = true;
        cx.notify();
    }

    /// Where the part of the scroll bar is that can be moved, if not all lines fit.
    fn scroll_bar(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.drawn.as_ref()?.bounds;
        let last = self.editor.buffer().snapshot().rope().len_lines().saturating_sub(1) as f32;
        let rows = bounds.size.height / self.line_height();
        if self.single_line || self.is_cell || last + 1. <= rows {
            return None;
        }
        let height = (bounds.size.height * (rows / (last + rows))).max(px(28.));
        let top = bounds.top() + (bounds.size.height - height) * (self.top as f32 / last).min(1.);
        Some(Bounds::new(point(bounds.right() - px(BAR_WIDTH), top), size(px(BAR_WIDTH), height)))
    }

    fn drag_bar(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let (Some(bar), Some(grabbed), Some(drawn)) = (self.scroll_bar(), self.grabbed, &self.drawn) else {
            return;
        };
        let last = self.editor.buffer().snapshot().rope().len_lines().saturating_sub(1) as f64;
        let room = drawn.bounds.size.height - bar.size.height;
        self.top = ((y - grabbed - drawn.bounds.top()) / room).clamp(0., 1.) as f64 * last;
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(self.line_height());
        if !self.is_cell {
            self.top -= (delta.y / self.line_height()) as f64;
        }
        self.left -= delta.x;
        cx.notify();
    }

    /// Reads a UTF-16 range, as input methods use, as bytes.
    fn from_utf16(text: &Snapshot, range: &Range<usize>) -> Range<usize> {
        let rope = text.rope();
        let byte = |at: usize| rope.char_to_byte(rope.utf16_cu_to_char(at.min(rope.len_utf16_cu())));
        byte(range.start)..byte(range.end)
    }

    fn to_utf16(text: &Snapshot, range: &Range<usize>) -> Range<usize> {
        let rope = text.rope();
        let utf16 = |at: usize| rope.char_to_utf16_cu(rope.byte_to_char(at));
        utf16(range.start)..utf16(range.end)
    }
}

macro_rules! motions {
    ($div:expr, $cx:expr, $($action:ident, $select:ident => $motion:expr;)*) => {
        $div$(
            .on_action($cx.listener(|this: &mut EditorView, _: &$action, _, cx| {
                let motion = $motion(&*this);
                this.go(motion, false, cx)
            }))
            .on_action($cx.listener(|this: &mut EditorView, _: &$select, _, cx| {
                let motion = $motion(&*this);
                this.go(motion, true, cx)
            }))
        )*
    };
}

macro_rules! commands {
    ($div:expr, $cx:expr, $($action:ident => $command:expr;)*) => {
        $div$(.on_action($cx.listener(|this: &mut EditorView, _: &$action, _, cx| {
            this.update(cx, |e: &mut Editor| $command(e))
        })))*
    };
}

/// Wraps a command that only moves cursors.
fn moving(command: impl Fn(&mut Editor)) -> impl Fn(&mut Editor) -> Vec<Change> {
    move |editor| {
        command(editor);
        vec![]
    }
}

impl Render for EditorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .key_context(match (self.single_line, self.is_cell) {
                (true, _) => "Editor single",
                (_, true) => "Editor cell",
                _ => "Editor",
            })
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            // What a cell has printed is on the same ground as words.
            .when(!(self.is_cell && self.read_only), |root| root.bg(theme::background()))
            .text_color(theme::text())
            .font(theme::code_font())
            .text_size(px(self.font_size()))
            .line_height(self.line_height())
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::single_cursor))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_click))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.drag = None))
            .on_scroll(cx.listener(Self::scroll));
        let root = motions! { root, cx,
            Left, SelectLeft => |_| Motion::Left;
            Right, SelectRight => |_| Motion::Right;
            Up, SelectUp => |_| Motion::Up(1);
            Down, SelectDown => |_| Motion::Down(1);
            WordLeft, SelectWordLeft => |_| Motion::WordLeft;
            WordRight, SelectWordRight => |_| Motion::WordRight;
            LineStart, SelectLineStart => |_| Motion::LineStart;
            LineEnd, SelectLineEnd => |_| Motion::LineEnd;
            DocumentStart, SelectDocumentStart => |_| Motion::DocumentStart;
            DocumentEnd, SelectDocumentEnd => |_| Motion::DocumentEnd;
            PageUp, SelectPageUp => |this: &EditorView| Motion::Up(this.page());
            PageDown, SelectPageDown => |this: &EditorView| Motion::Down(this.page());
        };
        let root = commands! { root, cx,
            SelectAll => moving(|e| e.select_all());
            Backspace => |e: &mut Editor| e.delete(Motion::Left);
            Delete => |e: &mut Editor| e.delete(Motion::Right);
            DeleteWordLeft => |e: &mut Editor| e.delete(Motion::WordLeft);
            DeleteWordRight => |e: &mut Editor| e.delete(Motion::WordRight);
            NewLine => Editor::new_line;
            Indent => Editor::indent;
            Outdent => Editor::outdent;
            Undo => Editor::undo;
            Redo => Editor::redo;
        };
        root.child(EditorElement(cx.entity()))
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.editor.snapshot();
        let range = Self::from_utf16(&text, &range);
        *actual = Some(Self::to_utf16(&text, &range));
        Some(text.rope().byte_slice(range).to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let newest = self.editor.newest();
        Some(UTF16Selection {
            range: Self::to_utf16(&self.editor.snapshot(), &newest.range()),
            reversed: newest.head < newest.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.as_ref().map(|r| Self::to_utf16(&self.editor.snapshot(), r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing = None;
        cx.notify();
    }

    /// Receives ordinary typing as well as finished input method text.
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| Self::from_utf16(&self.editor.snapshot(), &r)).or(self.composing.take());
        self.update(cx, |e| match range {
            Some(range) => e.replace(range, text),
            None => e.insert(text),
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|r| Self::from_utf16(&self.editor.snapshot(), &r))
            .or(self.composing.take())
            .unwrap_or(self.editor.newest().range());
        let start = range.start;
        self.update(cx, |e| {
            let changes = e.replace(range, text);
            if let Some(selected) = selected {
                // Given in UTF-16 units from the start of the composed text.
                let byte = |units: usize| {
                    let mut left = units;
                    let fits = text.char_indices().find(|(_, c)| {
                        let done = left == 0;
                        left = left.saturating_sub(c.len_utf16());
                        done
                    });
                    start + fits.map_or(text.len(), |(i, _)| i)
                };
                e.select(vec![Selection::new(byte(selected.start), byte(selected.end))]);
            }
            changes
        });
        self.composing = (!text.is_empty()).then(|| start..start + text.len());
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let text = self.editor.snapshot();
        let range = Self::from_utf16(&text, &range);
        let drawn = self.drawn.as_ref()?;
        let line_height = self.line_height();
        let line = text.rope().byte_to_line(range.start);
        let row = drawn.lines.get(line.checked_sub(drawn.first)?)?;
        let y = drawn.bounds.top() + line_height * (line as f64 - self.top) as f32;
        let left = drawn.text_left - self.left;
        Some(Bounds::from_corners(
            point(left + row.x(range.start), y),
            point(left + row.x(range.end), y + line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_at(at)?;
        Some(Self::to_utf16(&self.editor.snapshot(), &(offset..offset)).start)
    }
}

struct EditorElement(Entity<EditorView>);

struct Frame {
    first: usize,
    lines: Vec<DrawnLine>,
    numbers: Vec<ShapedLine>,
    text_left: Pixels,
    top: f64,
    left: Pixels,
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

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
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        self.0.update(cx, |view, cx| {
            let had_reveal = view.reveal;
            let frame = view.lay_out(bounds, window);
            if view.is_cell && had_reveal {
                let line = view.editor.position().line as f32;
                let top = bounds.top() + view.line_height() * line;
                cx.emit(EditorEvent::Reveal(top..top + view.line_height()));
            }
            view.colors.show(frame.first..frame.first + frame.lines.len());
            view.color(cx);
            frame
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let focused = focus.is_focused(window);
        let view = self.0.read(cx);
        let line_height = view.line_height();
        let (single_line, is_cell) = (view.single_line, view.is_cell);
        let selections = view.editor.selections().to_vec();
        let end = frame.lines.last().map_or(0, |l| l.start + l.display.text.len());
        let begin = frame.lines.first().map_or(0, |l| l.start);
        let from = view.matches.partition_point(|m| m.end < begin);
        let to = view.matches.partition_point(|m| m.start <= end);
        let matches = view.matches[from.min(to)..to].to_vec();

        let y = |index: usize| bounds.top() + line_height * ((frame.first + index) as f64 - frame.top) as f32;
        let across = |y| Bounds::new(point(bounds.left(), y), size(bounds.size.width, line_height));
        let text_area =
            Bounds::from_corners(point(frame.text_left - px(4.), bounds.top()), bounds.bottom_right());
        let origin = frame.text_left - frame.left;
        let shows = |line: &DrawnLine, at: usize, next: Option<usize>| {
            at >= line.start && next.is_none_or(|n| at < n)
        };

        for (i, line) in frame.lines.iter().enumerate() {
            let next = frame.lines.get(i + 1).map(|l| l.start);
            if let [only] = selections.as_slice()
                && only.is_empty()
                && !single_line
                && (!is_cell || focused)
                && shows(line, only.head, next)
            {
                window.paint_quad(fill(across(y(i)), theme::current_line()));
            }
        }
        window.with_content_mask(Some(gpui::ContentMask { bounds: text_area }), |window| {
            for (i, line) in frame.lines.iter().enumerate() {
                let next = frame.lines.get(i + 1).map(|l| l.start);
                let marked = matches.iter().map(|m| (m.clone(), theme::search_match()));
                let selected = selections.iter().map(|s| (s.range(), theme::selection()));
                for (range, color) in marked.chain(selected).filter(|(r, _)| !r.is_empty()) {
                    if range.end < line.start || next.is_some_and(|n| range.start >= n) {
                        continue;
                    }
                    let left = line.x(range.start);
                    // A selected line break shows as a little extra width.
                    let right = match next {
                        Some(next) if range.end >= next => line.shaped.width() + px(6.),
                        _ => line.x(range.end),
                    };
                    let area = Bounds::from_corners(
                        point(origin + left, y(i)),
                        point(origin + right, y(i) + line_height),
                    );
                    window.paint_quad(fill(area, color));
                }
                // Missing glyphs are drawn as boxes, so errors here only concern the GPU atlas.
                let _ =
                    line.shaped.paint(point(origin, y(i)), line_height, TextAlign::Left, None, window, cx);
            }
            for (i, line) in frame.lines.iter().enumerate().filter(|_| focused) {
                let next = frame.lines.get(i + 1).map(|l| l.start);
                for s in selections.iter().filter(|s| shows(line, s.head, next)) {
                    let at = point(origin + line.x(s.head), y(i));
                    window.paint_quad(fill(Bounds::new(at, size(px(2.), line_height)), theme::cursor()));
                }
            }
        });
        for (i, number) in frame.numbers.iter().enumerate() {
            let at = point(frame.text_left - px(16.) - number.width(), y(i));
            let _ = number.paint(at, line_height, TextAlign::Left, None, window, cx);
        }

        let (first, text_left) = (frame.first, frame.text_left);
        let lines = std::mem::take(&mut frame.lines);
        let bar = self.0.update(cx, |view, _| {
            view.drawn = Some(Drawn { bounds, text_left, first, lines });
            view.scroll_bar().map(|bar| (bar, view.grabbed.is_some()))
        });
        if let Some((bar, is_grabbed)) = bar {
            let inner = Bounds::from_corners(
                point(bar.left() + px(3.), bar.top() + px(2.)),
                point(bar.right() - px(3.), bar.bottom() - px(2.)),
            );
            let color = if is_grabbed { theme::muted() } else { theme::hover_strong() };
            window.paint_quad(fill(inner, color).corner_radii(px((BAR_WIDTH - 6.) / 2.)));
        }
    }
}

impl EditorView {
    fn lay_out(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Frame {
        let text = self.editor.snapshot();
        let rope = text.rope();
        let count = rope.len_lines();
        let line_height = self.line_height();
        let rows = (bounds.size.height / line_height) as f64;
        let cursor = self.editor.newest().head;
        let cursor_line = rope.byte_to_line(cursor);
        if self.is_cell {
            self.top = 0.;
        } else if self.reveal {
            let line = cursor_line as f64;
            self.top = self.top.min(line).max(line + 1. - rows.max(1.));
        }
        // Allow scrolling until only the last line is left, as VS Code does.
        self.top = self.top.clamp(0., (count - 1) as f64);

        let style = window.text_style();
        let font_size = px(self.font_size() * self.zoom);
        let run = |len: usize, color: Hsla| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shape = |window: &Window, text: String, runs: &[TextRun]| {
            window.text_system().shape_line(SharedString::from(text), font_size, runs, None)
        };

        self.resolve_marks();
        let mut first = self.top as usize;
        let mut last = (first + rows.ceil() as usize + 1).min(count);
        if self.is_cell {
            // Only what can be seen of it.
            let seen = window.content_mask().bounds.intersect(&bounds);
            first = ((seen.top() - bounds.top()) / line_height).max(0.) as usize;
            last = ((seen.bottom() - bounds.top()) / line_height).max(0.).ceil() as usize;
            (first, last) = (first.min(count), last.clamp(first.min(count), count));
        }
        let mut lines = vec![];
        let mut numbers = vec![];
        for index in first..last {
            let start = rope.line_to_byte(index);
            let content = rope.line(index).to_string();
            let content = content.trim_end_matches(['\n', '\r']);
            let display = if self.masked {
                DisplayLine::masked(content)
            } else {
                DisplayLine::new(content, self.editor.tab_size)
            };

            let end = start + content.len();
            let mut underlines: Vec<(Range<usize>, UnderlineStyle)> = vec![];
            for (mark, range) in self.marks.iter().zip(&self.mark_ranges.1) {
                if range.start <= end && range.end >= start {
                    let mut range = display
                        .range_to_display(range.start.saturating_sub(start)..range.end.saturating_sub(start));
                    if range.is_empty() {
                        // Point at the character before, or the whole line if it starts here.
                        range.start = display.text[..range.start].char_indices().last().map_or(0, |(i, _)| i);
                    }
                    let color = Some(theme::severity(mark.severity).into());
                    underlines.push((range, UnderlineStyle { color, thickness: px(1.), wavy: true }));
                }
            }
            if let Some(range) = self.composing.as_ref().filter(|r| r.start >= start && r.end <= end) {
                let range = display.range_to_display(range.start - start..range.end - start);
                underlines.push((range, UnderlineStyle { color: None, thickness: px(1.), wavy: false }));
            }
            let colors: Vec<_> =
                self.colors.line(index).iter().map(|(end, kind)| (display.to_display(*end), *kind)).collect();
            let runs = split_runs(run(display.text.len(), style.color), &colors, &underlines);
            let shaped = if count == 1 && display.text.is_empty() && !self.placeholder.is_empty() {
                let hint = self.placeholder.to_string();
                let runs = [run(hint.len(), theme::muted().into())];
                shape(window, hint, &runs)
            } else {
                shape(window, display.text.clone(), &runs)
            };
            lines.push(DrawnLine { start, display, shaped });

            let number = (index + 1).to_string();
            let color = if index == cursor_line { theme::text() } else { theme::line_number() };
            if self.line_numbers {
                let runs = [run(number.len(), color.into())];
                numbers.push(shape(window, number, &runs));
            }
        }

        let digits = count.to_string().len().max(3);
        let widest = shape(window, "0".repeat(digits), &[run(digits, style.color)]);
        let gutter = if self.line_numbers { widest.width() + px(32.) } else { px(6.) };
        let text_left = bounds.left() + gutter;
        let width = bounds.right() - text_left;
        if std::mem::take(&mut self.reveal)
            && let Some(line) = cursor_line.checked_sub(first).and_then(|i| lines.get(i))
        {
            let x = line.x(cursor);
            self.left = self.left.min(x).max(x + px(24.) - width);
        }
        let widest = lines.iter().map(|l| l.shaped.width()).fold(px(0.), Pixels::max);
        self.left = self.left.min(widest - width / 2.).max(px(0.));
        Frame { first, lines, numbers, text_left, top: self.top, left: self.left }
    }
}

/// Splits one run where colors and underlines start and end. Colors are given by their ends. Of
/// overlapping underlines, the first wins.
fn split_runs(
    run: TextRun,
    colors: &[(usize, Kind)],
    underlines: &[(Range<usize>, UnderlineStyle)],
) -> Vec<TextRun> {
    let mut edges: Vec<usize> = underlines.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    edges.extend(colors.iter().map(|(end, _)| *end));
    edges.extend([0, run.len]);
    edges.retain(|e| *e <= run.len);
    edges.sort_unstable();
    edges.dedup();
    let part = |edge: &[usize]| {
        let covers = |r: &Range<usize>| r.start <= edge[0] && edge[1] <= r.end;
        let underline = underlines.iter().find(|(r, _)| covers(r)).map(|(_, u)| *u);
        let mut part = TextRun { len: edge[1] - edge[0], underline, ..run.clone() };
        let kind = colors.get(colors.partition_point(|(end, _)| *end <= edge[0])).map(|(_, kind)| *kind);
        if let Some(kind) = kind.filter(|kind| *kind != Kind::Plain) {
            part.color = theme::syntax(kind).into();
            let style = theme::style(kind);
            if style.bold || matches!(kind, Kind::Bold | Kind::Heading) {
                part.font.weight = FontWeight::BOLD;
            }
            if style.italic || kind == Kind::Italic {
                part.font.style = FontStyle::Italic;
            }
        }
        part
    };
    edges.windows(2).map(part).collect()
}
