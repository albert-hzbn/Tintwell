//! Draws an `Editor` and turns input into commands.

mod behind;
mod blinking;
mod blocks;
mod changes;
mod color_marks;
mod element;
mod folds;
mod guides;
mod marks;
mod minimap;
mod mouse;
mod typing;
mod wrapping;

use behind::Work;
pub use behind::{AT_ONCE, Done};
use blinking::Blinking;
use changes::Changes;
pub use changes::MOST as MOST_COMPARED;
use element::{Drawn, EditorElement};
pub use folds::Folding;
use folds::Folds;
use guides::Pair;
pub use guides::{CursorShape, Looks};
use marks::Mark;
use wrapping::{CellRows, KnownRows};

use std::{cell::RefCell, collections::VecDeque, ops::Range, rc::Rc};

use editor::{Editor, Motion, Selection, Typing};
use gpui::{
    App, Context, CursorStyle, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton, Pixels, Point,
    Render, SharedString, Window, actions, div, prelude::*, px,
};
use syntax::Highlighter;
use text::{Anchor, Author, Bias, Buffer, Change, Edit, EditError};

use crate::{
    clipboard::{self, Pasted},
    file, theme,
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
    /// The text changed, by anyone.
    Changed,
    /// A right click at a place in the window.
    MenuWanted(Point<Pixels>),
    /// The cursor of a cell should be seen. It is between these heights in the window.
    Reveal(Range<Pixels>),
}

pub struct EditorView {
    editor: Editor,
    focus: FocusHandle,
    /// The line at the top of the view, and how much of it is above. Lines rather than pixels, because
    /// 32-bit pixel offsets become inexact in files with millions of lines.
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
    /// What differs from the last commit.
    changes: Changes,
    /// Blocks of which only the first line is shown.
    folds: Folds,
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
    /// Lines that do not fit go on in the next row.
    pub word_wrap: bool,
    pub looks: Looks,
    /// The brackets at the cursor, for a version of the text and a place in it.
    pair: Pair,
    /// The first lines of the blocks around the cursor, for a version of the text, its line and the tab size.
    blocks: (Option<(u64, usize, usize)>, Vec<usize>),
    blinking: Blinking,
    /// The width for that, while it is done.
    wrap_width: Option<Pixels>,
    /// The line at the top and its number of rows, to stay there when that number changes.
    top_rows: (usize, usize),
    cell_rows: Option<CellRows>,
    /// The rows of the long lines seen last.
    known_rows: Rc<RefCell<VecDeque<KnownRows>>>,
    zoom: f32,
    /// Where the scroll bar was grabbed, from its top.
    grabbed: Option<Pixels>,
    /// Where the small picture of the text was grabbed, and `top` then.
    map_grabbed: Option<(Pixels, f64)>,
    drawn: Option<Drawn>,
    colors: Highlighter,
    language: &'static str,
    /// Colors are being worked out in the background.
    coloring: bool,
    /// Commands that run in the background, from the first to the last.
    working: Vec<Work>,
    last_work: usize,
    /// Whether the cursor was moved by hand while something was going on.
    has_moved: bool,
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
            changes: Changes::default(),
            folds: Folds::default(),
            single_line: false,
            masked: false,
            is_cell: false,
            read_only: false,
            placeholder: SharedString::default(),
            line_numbers: true,
            word_wrap: false,
            looks: Looks::plain(),
            pair: Pair::default(),
            blocks: Default::default(),
            blinking: Blinking::default(),
            wrap_width: None,
            top_rows: (0, 1),
            cell_rows: None,
            known_rows: Default::default(),
            zoom: 1.,
            grabbed: None,
            map_grabbed: None,
            drawn: None,
            colors,
            language: "plaintext",
            coloring: false,
            working: vec![],
            last_work: 0,
            has_moved: false,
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
        self.cell_rows = None;
        self.folds = Folds::default();
        self.marks.clear();
        self.mark_ranges.0 = u64::MAX;
        cx.notify();
    }

    /// How the Tab key indents.
    pub fn set_indentation(&mut self, size: usize, uses_tabs: bool) {
        self.editor.tab_size = size;
        self.editor.uses_tabs = uses_tabs;
    }

    /// What typing does by itself. Which quotes come in pairs depends on the language.
    pub fn set_typing(&mut self, close_pairs: bool, indent_more: bool) {
        self.editor.typing = Typing { close_pairs, indent_more, ..self.editor.typing };
    }

    pub fn typing(&self) -> Typing {
        self.editor.typing
    }

    /// Cleans up before saving, without moving the view.
    pub fn tidy(&mut self, trim: bool, end_with_break: bool, cx: &mut Context<Self>) -> Option<Done> {
        self.run_behind(move |e| e.tidy(trim, end_with_break), cx)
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
        self.blocks.0 = None;
        self.editor.typing.quotes = file::quotes(language);
        self.editor.typing.colon_opens = matches!(language, "python" | "yaml");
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
        let height = if self.single_line { theme::LINE_HEIGHT } else { theme::line_height() };
        px((self.font_size() * height * self.zoom).round())
    }

    /// The height of all lines, if they are not wrapped.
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

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn first_visible_line(&self) -> usize {
        self.top as usize
    }

    /// Runs a command, then shows the cursor and reports changes.
    pub fn update(&mut self, cx: &mut Context<Self>, command: impl FnOnce(&mut Editor) -> Vec<Change>) {
        self.composing = None;
        self.note_move();
        self.keep_cursor();
        let selections = self.read_only.then(|| self.editor.selections().to_vec());
        let mut changes = command(&mut self.editor);
        if let Some(selections) = selections.filter(|_| !changes.is_empty()) {
            self.editor.undo();
            self.editor.select(selections);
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
            cx.emit(EditorEvent::Changed);
            if changes.len() > 1000 || changes.iter().any(|change| change.text.len() > AT_ONCE) {
                // Even letting go of so much takes a moment.
                cx.background_spawn(async move { drop(changes) }).detach();
            }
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

    fn page(&self) -> usize {
        let height = self.drawn.as_ref().map_or(px(0.), |d| d.bounds.size.height);
        ((height / self.line_height()) as usize).saturating_sub(1).max(1)
    }

    fn go(&mut self, motion: Motion, extend: bool, window: &Window, cx: &mut Context<Self>) {
        self.finish_if_moved(cx);
        if self.is_working_in_order() {
            // Rows depend on the text that is still being made.
            let wrapping = self.wrapping_elsewhere(cx);
            let go = move |e: &mut Editor| {
                let wrapping = wrapping.as_ref().map(|wrapping| wrapping(e.snapshot()));
                e.go_with(motion, extend, |at, goal| wrapping.as_ref()?.go(at, motion, goal));
                vec![]
            };
            return self.run_in_turn(go, cx);
        }
        self.go_over(motion, extend, window, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        if self.copy_in_turn(cx) {
            return;
        }
        let whole_lines = behind::copies_line(&self.editor, self.single_line);
        if self.copies_much() {
            let editor = self.editor.clone();
            return clipboard::copy_later(move || editor.copy(), whole_lines, cx);
        }
        let keep = if whole_lines { clipboard::copy_lines } else { clipboard::copy };
        keep(self.editor.copy(), cx);
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        self.copy(&Copy, window, cx);
        let is_large = self.copies_much();
        self.run(|e| e.cut().1, is_large, cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        self.finish_copying(cx);
        if let Some(pasted) = clipboard::pasted(cx) {
            self.paste_item(pasted, cx);
        }
    }

    fn paste_item(&mut self, pasted: Pasted, cx: &mut Context<Self>) {
        let single_line = self.single_line;
        let is_large = pasted.item().is_some_and(|item| clipboard::size(item) > AT_ONCE);
        let coming = matches!(pasted, Pasted::Coming(_)).then(|| pasted.clone());
        let paste = move |e: &mut Editor| {
            let Some(item) = pasted.item() else { return vec![] };
            match item.text() {
                Some(text) if single_line => e.paste(&text.lines().collect::<Vec<_>>().join(" ")),
                Some(text) if clipboard::is_whole_lines(item) => e.paste_lines(&text),
                Some(text) => e.paste(&text),
                None => vec![],
            }
        };
        match coming {
            Some(coming) => self.run_when_here(paste, coming, cx),
            None => self.run(paste, is_large && !single_line, cx),
        }
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        let is_large = self.editor.buffer().undo_size() > AT_ONCE;
        self.run(Editor::undo, is_large, cx);
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        let is_large = self.editor.buffer().redo_size() > AT_ONCE;
        self.run(Editor::redo, is_large, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let select = |e: &mut Editor| {
            e.select_all();
            vec![]
        };
        self.run_in_turn(select, cx);
    }

    fn single_cursor(&mut self, _: &SingleCursor, _: &mut Window, cx: &mut Context<Self>) {
        let select = |e: &mut Editor| {
            let newest = e.newest();
            let one = if e.selections().len() > 1 { newest } else { Selection::cursor(newest.head) };
            e.select(vec![one]);
            vec![]
        };
        self.run_in_turn(select, cx);
    }
}

macro_rules! motions {
    ($div:expr, $cx:expr, $($action:ident, $select:ident => $motion:expr;)*) => {
        $div$(
            .on_action($cx.listener(|this: &mut EditorView, _: &$action, window, cx| {
                let motion = $motion(&*this);
                this.go(motion, false, window, cx)
            }))
            .on_action($cx.listener(|this: &mut EditorView, _: &$select, window, cx| {
                let motion = $motion(&*this);
                this.go(motion, true, window, cx)
            }))
        )*
    };
}

macro_rules! commands {
    ($div:expr, $cx:expr, $($action:ident => $command:expr;)*) => {
        $div$(.on_action($cx.listener(|this: &mut EditorView, _: &$action, _, cx| {
            this.run(|e: &mut Editor| $command(e), false, cx)
        })))*
    };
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
            // Fields belong to what is around the text.
            .font(if self.single_line { theme::window_font() } else { theme::code_font() })
            .text_size(px(self.font_size()))
            .line_height(self.line_height())
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::single_cursor))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::select_all))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_click))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::middle_click))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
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
            Backspace => Editor::backspace;
            Delete => |e: &mut Editor| e.delete(Motion::Right);
            DeleteWordLeft => |e: &mut Editor| e.delete(Motion::WordLeft);
            DeleteWordRight => |e: &mut Editor| e.delete(Motion::WordRight);
            NewLine => Editor::new_line;
            Indent => Editor::indent;
            Outdent => Editor::outdent;
        };
        root.child(EditorElement(cx.entity()))
    }
}
