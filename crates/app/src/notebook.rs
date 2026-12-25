//! Shows a notebook: cells with code or words, and what the code has printed and drawn. The extension keeps
//! the file, and says how everything looks.

mod cells;
mod commands;
mod drawing;

use cells::{CellView, OutputView, forget};

use std::ops::Range;

use extension::notebook::{Act, Cell, Kind, Notebook, Start};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, ListAlignment, ListState,
    Pixels, Point, Render, Task, Window, actions, canvas, div, list, prelude::*, px,
};

use crate::{
    editor_view::{Down, EditorView, Redo, Undo, Up},
    kernel::{self, Kernel, Said},
    theme,
};

actions!(
    notebook,
    [
        Next,
        Previous,
        Edit,
        Leave,
        Run_,
        RunNext,
        RunInsert,
        AddAbove,
        AddBelow,
        Remove,
        MakeCode,
        MakeWords,
        MoveUp,
        MoveDown,
        Interrupt,
        Restart,
        AcceptPython,
        CancelPython
    ]
);

pub fn bind_keys(cx: &mut App) {
    // While no cell is typed in, single letters do something, as in Jupyter.
    for (keys, action) in [
        ("down", Box::new(Next) as Box<dyn gpui::Action>),
        ("up", Box::new(Previous)),
        ("j", Box::new(Next)),
        ("k", Box::new(Previous)),
        ("enter", Box::new(Edit)),
        ("a", Box::new(AddAbove)),
        ("b", Box::new(AddBelow)),
        ("d d", Box::new(Remove)),
        ("delete", Box::new(Remove)),
        ("y", Box::new(MakeCode)),
        ("m", Box::new(MakeWords)),
        ("i i", Box::new(Interrupt)),
        ("0 0", Box::new(Restart)),
        ("alt-up", Box::new(MoveUp)),
        ("alt-down", Box::new(MoveDown)),
    ] {
        crate::bind(cx, keys, action, "Notebook && !typing");
    }
    crate::bind(cx, "secondary-z", Box::new(Undo), "Notebook && !typing");
    crate::bind(cx, "secondary-shift-z", Box::new(Redo), "Notebook && !typing");
    for context in ["Notebook && !typing", "Editor && cell"] {
        crate::bind(cx, "shift-enter", Box::new(RunNext), context);
        crate::bind(cx, "secondary-enter", Box::new(Run_), context);
        crate::bind(cx, "alt-enter", Box::new(RunInsert), context);
    }
    crate::bind(cx, "escape", Box::new(Leave), "Editor && cell");
    crate::bind(cx, "enter", Box::new(AcceptPython), "NotebookPython");
    crate::bind(cx, "escape", Box::new(CancelPython), "NotebookPython");
}

pub enum NotebookEvent {
    /// The extension should do something, for which `acts` are taken.
    Work,
    Start(Start),
    /// The user wants this Python. It starts with the next cell.
    ChoosePython(String),
    MenuWanted(Point<Pixels>),
}

/// Long outputs show this many lines until the user wants more.
const FEW_LINES: usize = 24;
/// How far the content is from the left, for the numbers of the cells.
const MARGIN: f32 = 64.;

pub struct NotebookView {
    about: Notebook,
    cells: Vec<CellView>,
    chosen: Option<u64>,
    list: ListState,
    focus: FocusHandle,
    /// Whether the extension works on something.
    is_asked: bool,
    acts: Vec<Act>,
    /// Whether a new cell is on its way, and whether to type in it then.
    is_adding: bool,
    wants_typing: bool,
    kernel: Option<(Kernel, Task<()>)>,
    /// The program that the user has chosen, while it is typed.
    python: Option<Entity<EditorView>>,
    pub chosen_python: String,
    zoom: f32,
    word_wrap: bool,
    typing: (bool, bool),
    /// Of the window.
    font: gpui::Font,
    /// How wide the view was drawn.
    wide: f32,
}

impl EventEmitter<NotebookEvent> for NotebookView {}

impl Focusable for NotebookView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NotebookView {
    pub fn new(focus: FocusHandle, _: &mut Context<Self>) -> NotebookView {
        NotebookView {
            about: Notebook::default(),
            cells: vec![],
            chosen: None,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            focus,
            is_asked: false,
            acts: vec![],
            is_adding: false,
            wants_typing: false,
            kernel: None,
            python: None,
            chosen_python: String::new(),
            zoom: 1.,
            word_wrap: false,
            typing: (false, false),
            font: theme::code_font(),
            wide: 800.,
        }
    }

    pub fn about(&self) -> &Notebook {
        &self.about
    }

    /// The cells from the top.
    pub fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.cells.iter().map(|view| &view.cell)
    }

    /// The texts that a cell has printed.
    pub fn printed(&self, index: usize, cx: &App) -> Vec<String> {
        let outputs = self.cells.get(index).into_iter().flat_map(|view| &view.outputs);
        let text = |(_, output): &(u64, OutputView)| match output {
            OutputView::Text(view, _) => view.read(cx).text(),
            OutputView::Blocks(blocks) => format!("{} blocks", blocks.len()),
        };
        outputs.map(text).collect()
    }

    pub fn program(&self) -> Option<u32> {
        self.kernel.as_ref().and_then(|(kernel, _)| kernel.id())
    }

    /// Whether the extension has answered everything.
    pub fn is_settled(&self) -> bool {
        !self.is_asked && self.acts.is_empty()
    }

    /// Whether something that was typed is not in the text of the file yet.
    pub fn is_ahead(&self) -> bool {
        self.is_asked || self.acts.iter().any(|act| !matches!(act, Act::Heard { .. }))
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// The texts of all cells, and those that they have printed.
    fn texts(&self) -> impl Iterator<Item = &Entity<EditorView>> {
        self.cells.iter().flat_map(|view| {
            let texts = view.outputs.iter().filter_map(|(_, output)| match output {
                OutputView::Text(text, _) => Some(text),
                OutputView::Blocks(_) => None,
            });
            std::iter::once(&view.editor).chain(texts)
        })
    }

    /// Whether cells close brackets, and indent after them.
    pub fn set_typing(&mut self, close_pairs: bool, indent_more: bool, cx: &mut Context<Self>) {
        self.typing = (close_pairs, indent_more);
        for text in self.texts() {
            text.update(cx, |text, _| text.set_typing(close_pairs, indent_more));
        }
    }

    pub fn set_word_wrap(&mut self, word_wrap: bool, cx: &mut Context<Self>) {
        self.word_wrap = word_wrap;
        for text in self.texts() {
            text.update(cx, |text, _| text.word_wrap = word_wrap);
        }
        self.list.remeasure();
        cx.notify();
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.4, 5.);
        for text in self.texts() {
            text.update(cx, |text, cx| text.set_zoom(self.zoom, cx));
        }
        self.list.remeasure();
        cx.notify();
    }

    /// The text that is typed in, for commands that change it.
    pub fn typed_in(&self, window: &Window, cx: &App) -> Option<Entity<EditorView>> {
        let mut editors = self.cells.iter().map(|view| &view.editor);
        editors.find(|editor| editor.focus_handle(cx).is_focused(window)).cloned()
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        if let Act::Write { cell, .. } = &act {
            // Only the last text of a cell matters, unless something happened in between.
            if matches!(self.acts.last(), Some(Act::Write { cell: last, .. }) if last == cell) {
                self.acts.pop();
            }
        }
        self.acts.push(act);
        self.go_on(cx);
    }

    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        self.is_asked = true;
        cx.emit(NotebookEvent::Work);
    }

    /// Begins anew, as the extension knows nothing yet.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.kernel = None;
        self.acts.clear();
        self.ask_again(cx);
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        if !self.is_asked && !self.acts.is_empty() {
            self.ask_again(cx);
        }
    }

    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.cells.iter().position(|view| view.cell.id == id)
    }

    /// Lets go of the pictures and the program.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.kernel = None;
        for view in self.cells.drain(..) {
            forget(view.words, cx);
            for (_, output) in view.outputs {
                if let OutputView::Blocks(blocks) = output {
                    forget(blocks, cx);
                }
            }
        }
        self.list.reset(0);
        self.chosen = None;
        cx.notify();
    }

    /// Talks to a program that was started, or says why there is none.
    pub fn started(
        &mut self,
        started: Result<(Kernel, futures::channel::mpsc::Receiver<Said>), String>,
        cx: &mut Context<Self>,
    ) {
        let (kernel, mut said) = match started {
            Ok(started) => started,
            Err(reason) => return self.act(Act::Ended { reason }, cx),
        };
        self.about.say.drain(..).for_each(|line| kernel.say(line));
        let listening = cx.spawn(async move |this, cx| {
            while let Some(all) = kernel::next(&mut said).await {
                let heard = this.update(cx, |this, cx| {
                    let (mut lines, mut end) = (vec![], None);
                    for one in all {
                        match one {
                            Said::Line(line) => lines.push(line),
                            Said::Ended(reason) => end = Some(reason),
                        }
                    }
                    if !lines.is_empty() {
                        this.act(Act::Heard { lines }, cx);
                    }
                    if let Some(reason) = end {
                        this.act(Act::Ended { reason }, cx);
                    }
                });
                if heard.is_err() {
                    return;
                }
                // When there is a lot to hear, one answer after the other is enough.
                while this.read_with(cx, |this, _| this.is_asked).unwrap_or(false) {
                    cx.background_executor().timer(std::time::Duration::from_millis(5)).await;
                }
            }
        });
        self.kernel = Some((kernel, listening));
    }

    /// Scrolls so that a part of a cell, given by its heights in the window, can be seen.
    fn reveal(&mut self, range: Range<Pixels>, _: &mut Window, cx: &mut Context<Self>) {
        let area = self.list.viewport_bounds();
        let space = px(8.);
        let by = if range.start < area.top() + space {
            range.start - area.top() - space
        } else if range.end > area.bottom() - space {
            range.end - area.bottom() + space
        } else {
            return;
        };
        self.list.scroll_by(by);
        cx.notify();
    }
}

impl Render for NotebookView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.font = window.text_style().font();
        let is_typing = self.typed_in(window, cx).is_some() || self.python.is_some();
        let view = cx.entity();
        let measured = view.clone();
        let width = canvas(
            move |bounds, _, cx| {
                measured.update(cx, |view, cx| {
                    if view.wide != f32::from(bounds.size.width) {
                        view.wide = bounds.size.width.into();
                        view.list.remeasure();
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        );
        let cells = list(self.list.clone(), move |index, window, cx| {
            view.update(cx, |view, cx| view.render_cell(index, window, cx))
        });
        div()
            .key_context(if is_typing { "Notebook typing" } else { "Notebook" })
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme::text())
            .capture_action(cx.listener(|this, _: &Up, window, cx| this.step_out(false, window, cx)))
            .capture_action(cx.listener(|this, _: &Down, window, cx| this.step_out(true, window, cx)))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Edit, window, cx| {
                if this.is_adding {
                    this.wants_typing = true;
                    return;
                }
                this.chosen.into_iter().for_each(|id| this.type_in(id, window, cx));
            }))
            .on_action(cx.listener(Self::leave))
            .on_action(cx.listener(|this, _: &Run_, window, cx| this.run(window, cx)))
            .on_action(cx.listener(Self::run_next))
            .on_action(cx.listener(|this, _: &RunInsert, window, cx| {
                this.run(window, cx);
                this.add(true, Kind::Code, true, cx);
            }))
            .on_action(cx.listener(|this, _: &AddAbove, _, cx| this.add(false, Kind::Code, false, cx)))
            .on_action(cx.listener(|this, _: &AddBelow, _, cx| this.add(true, Kind::Code, false, cx)))
            .on_action(
                cx.listener(|this, _: &Remove, _, cx| this.with_chosen(|cell| Act::Remove { cell }, cx)),
            )
            .on_action(cx.listener(|this, _: &MakeCode, _, cx| this.change(Kind::Code, cx)))
            .on_action(cx.listener(|this, _: &MakeWords, _, cx| this.change(Kind::Words, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.with_chosen(|cell| Act::Move { cell, up: true }, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.with_chosen(|cell| Act::Move { cell, up: false }, cx);
            }))
            .on_action(cx.listener(|this, _: &Interrupt, _, cx| this.act(Act::Interrupt, cx)))
            .on_action(cx.listener(|this, _: &Restart, _, cx| this.act(Act::Restart, cx)))
            .child(width.absolute().size_full())
            .child(self.render_bar(cx))
            .child(cells.flex_1().min_h_0())
    }
}
