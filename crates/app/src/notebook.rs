//! Shows a notebook: cells with code or words, and what the code has printed and drawn. The extension keeps
//! the file, and says how everything looks.

use std::{ops::Range, sync::Arc};

use base64::Engine;
use extension::notebook::{
    Act, Block, Cell, Kind, Notebook, Output, Picture, Run, Shown, Start, State, Style,
};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontStyle, FontWeight, Image,
    ImageFormat, InteractiveText, IntoElement, ListAlignment, ListOffset, ListState, MouseButton, Pixels,
    Point, Render, SharedString, StrikethroughStyle, StyledText, Subscription, Task, TextRun, UnderlineStyle,
    Window, actions, canvas, div, img, list, prelude::*, px, relative,
};

use crate::{
    editor_view::{Down, EditorEvent, EditorView, Redo, Undo, Up},
    file::LANGUAGES,
    form_files::difference,
    kernel::{self, Kernel, Said},
    picker, theme,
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

struct CellView {
    cell: Cell,
    editor: Entity<EditorView>,
    outputs: Vec<(u64, OutputView)>,
    /// How words look.
    words: Vec<Drawn>,
    /// Whether words show how they are written.
    is_open: bool,
    /// Whether long outputs show everything.
    is_long: bool,
    _changes: Subscription,
}

enum OutputView {
    Text(Entity<EditorView>, bool),
    Blocks(Vec<Drawn>),
}

/// A block that is ready to be drawn.
enum Drawn {
    Block(Block),
    Picture(Arc<Image>, f32, f32),
    /// It cannot be read.
    Broken,
}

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

fn drawn(blocks: Vec<Block>) -> Vec<Drawn> {
    let ready = |block| match block {
        Block::Picture(picture) => load(&picture)
            .map_or(Drawn::Broken, |image| Drawn::Picture(Arc::new(image), picture.width, picture.height)),
        block => Drawn::Block(block),
    };
    blocks.into_iter().map(ready).collect()
}

fn load(picture: &Picture) -> Option<Image> {
    let format = match picture.format.as_str() {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "svg" => ImageFormat::Svg,
        _ => return None,
    };
    let data = base64::engine::general_purpose::STANDARD.decode(&picture.data).ok()?;
    Some(Image::from_bytes(format, data))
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

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.4, 5.);
        for view in &self.cells {
            let texts = view.outputs.iter().filter_map(|(_, output)| match output {
                OutputView::Text(text, _) => Some(text),
                OutputView::Blocks(_) => None,
            });
            for text in std::iter::once(&view.editor).chain(texts) {
                text.update(cx, |text, cx| text.set_zoom(self.zoom, cx));
            }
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

    /// Shows what the extension has answered. Its text is in the file already.
    pub fn show(&mut self, mut book: Notebook, window: &mut Window, cx: &mut Context<Self>) {
        self.is_asked = false;
        let changed = std::mem::take(&mut book.changed);
        let (order, chosen) = (book.order.clone(), book.chosen);
        if book.stop {
            self.kernel = None;
        }
        if let Some(start) = book.start.take() {
            cx.emit(NotebookEvent::Start(start));
        }
        if let Some((kernel, _)) = &self.kernel {
            book.say.drain(..).for_each(|line| kernel.say(line));
        }
        let language = LANGUAGES.iter().find(|name| **name == book.language).copied().unwrap_or("plaintext");
        self.about = book;

        let was_typing = self.typed_in(window, cx).is_some();
        let mut before: Vec<Option<CellView>> = self.cells.drain(..).map(Some).collect();
        let old: Vec<u64> = before.iter().flatten().map(|view| view.cell.id).collect();
        let mut changed: Vec<Option<Cell>> = changed.into_iter().map(Some).collect();
        for id in &order {
            let new = changed.iter_mut().find(|cell| cell.as_ref().is_some_and(|cell| cell.id == *id));
            let new = new.and_then(Option::take);
            let view = before.iter_mut().find(|view| view.as_ref().is_some_and(|view| view.cell.id == *id));
            let view = match (view.and_then(Option::take), new) {
                (Some(view), Some(cell)) => self.changed_view(view, cell, language, cx),
                (Some(view), None) => view,
                (None, Some(cell)) => self.new_view(cell, language, window, cx),
                (None, None) => continue,
            };
            self.cells.push(view);
        }
        let new: Vec<u64> = self.cells.iter().map(|view| view.cell.id).collect();
        // The rest of the list stays where it is.
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let most = old.len().min(new.len()) - start;
        let end = old.iter().rev().zip(new.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
        if old != new {
            let focuses =
                self.cells[start..new.len() - end].iter().map(|view| Some(view.editor.focus_handle(cx)));
            let focuses: Vec<_> = focuses.collect();
            self.list.splice_focusable(start..old.len() - end, focuses);
            if old.is_empty() {
                // It would be at the end now.
                self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
            }
        }
        if let Some(chosen) = chosen.filter(|chosen| self.index(*chosen).is_some()) {
            self.choose(chosen, cx);
            self.is_adding = false;
            if std::mem::take(&mut self.wants_typing) {
                self.type_in(chosen, window, cx);
            }
        }
        if self.chosen.is_none_or(|chosen| self.index(chosen).is_none()) {
            self.chosen = self.cells.first().map(|view| view.cell.id);
        }
        // The cell that was typed in may be gone.
        if was_typing && self.typed_in(window, cx).is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
        self.go_on(cx);
    }

    fn editor_for(&self, text: &str, language: &'static str, cx: &mut Context<Self>) -> Entity<EditorView> {
        let zoom = self.zoom;
        cx.new(|cx| {
            let mut view = EditorView::new(editor::Editor::new(text::Buffer::new(text)), cx);
            view.is_cell = true;
            view.line_numbers = false;
            view.set_language(language, cx);
            view.set_zoom(zoom, cx);
            view
        })
    }

    fn new_view(
        &mut self,
        cell: Cell,
        language: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CellView {
        let id = cell.id;
        let editor = self.editor_for(&cell.text, language_of(&cell, language), cx);
        let changes = cx.subscribe_in(&editor, window, move |this, editor, event, window, cx| match event {
            EditorEvent::Changed(..) => {
                let text = editor.read(cx).text();
                let Some(index) = this.index(id) else { return };
                let cell = &mut this.cells[index].cell;
                if cell.text != text {
                    cell.text.clone_from(&text);
                    this.act(Act::Write { cell: id, text }, cx);
                }
                cx.notify();
            }
            EditorEvent::Reveal(range) => this.reveal(range.clone(), window, cx),
            EditorEvent::MenuWanted(at) => cx.emit(NotebookEvent::MenuWanted(*at)),
        });
        let view = CellView {
            cell: Cell { outputs: vec![], ..cell.clone() },
            editor,
            outputs: vec![],
            words: vec![],
            is_open: false,
            is_long: false,
            _changes: changes,
        };
        self.changed_view(view, cell, language, cx)
    }

    fn changed_view(
        &mut self,
        mut view: CellView,
        mut cell: Cell,
        language: &'static str,
        cx: &mut Context<Self>,
    ) -> CellView {
        let outputs = std::mem::take(&mut cell.outputs);
        let is_ahead =
            self.acts.iter().any(|act| matches!(act, Act::Write { cell: other, .. } if *other == cell.id));
        if is_ahead {
            // The extension will hear of it.
            cell.text = std::mem::take(&mut view.cell.text);
        }
        let old = view.editor.read(cx).text();
        if old != cell.text {
            let (range, new) = difference(&old, &cell.text);
            view.editor.update(cx, |editor, cx| editor.update(cx, |e| e.replace(range, new)));
        }
        if view.cell.kind != cell.kind {
            view.editor.update(cx, |editor, cx| editor.set_language(language_of(&cell, language), cx));
        }
        forget(std::mem::replace(&mut view.words, drawn(cell.blocks.clone())), cx);
        view.cell = cell;
        let mut before = std::mem::take(&mut view.outputs);
        for Output { mark, shown } in outputs {
            let output = match shown {
                None => match before.iter().position(|(old, _)| *old == mark) {
                    Some(at) => before.swap_remove(at).1,
                    None => continue,
                },
                Some(Shown::Blocks(blocks)) => OutputView::Blocks(drawn(blocks)),
                Some(Shown::Text { text, is_problem }) => {
                    let text = self.editor_for(&text, "plaintext", cx);
                    text.update(cx, |text, _| text.read_only = true);
                    cx.subscribe(&text, |_, _, event, cx| {
                        if let EditorEvent::MenuWanted(at) = event {
                            cx.emit(NotebookEvent::MenuWanted(*at));
                        }
                    })
                    .detach();
                    OutputView::Text(text, is_problem)
                }
            };
            view.outputs.push((mark, output));
        }
        for (_, output) in before {
            if let OutputView::Blocks(blocks) = output {
                forget(blocks, cx);
            }
        }
        view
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

    pub fn choose(&mut self, id: u64, cx: &mut Context<Self>) {
        self.chosen = Some(id);
        if let Some(index) = self.index(id) {
            self.list.scroll_to_reveal_item(index);
        }
        cx.notify();
    }

    /// How far it is scrolled: the first cell that can be seen, and how much of it cannot.
    pub fn top(&self) -> (usize, f32) {
        let top = self.list.logical_scroll_top();
        (top.item_ix, top.offset_in_item.into())
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen.and_then(|id| self.index(id))
    }

    pub fn type_in(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.index(id) {
            let view = &mut self.cells[index];
            view.is_open = true;
            window.focus(&view.editor.focus_handle(cx), cx);
            self.choose(id, cx);
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(at) = self.chosen() else { return };
        if let Some(view) = self.cells.get(at.saturating_add_signed(by)) {
            self.choose(view.cell.id, cx);
        }
    }

    fn leave(&mut self, _: &Leave, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Runs the chosen cell. For words, this shows how they look.
    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.chosen() else { return };
        let view = &mut self.cells[at];
        let id = view.cell.id;
        if view.cell.kind == Kind::Code {
            self.act(Act::Run { cells: vec![id] }, cx);
        } else {
            view.is_open = false;
            if self.typed_in(window, cx).is_some() {
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }

    fn run_next(&mut self, _: &RunNext, window: &mut Window, cx: &mut Context<Self>) {
        let was_typing = self.typed_in(window, cx).is_some();
        self.run(window, cx);
        match self.chosen().and_then(|at| self.cells.get(at + 1)) {
            Some(view) => {
                let (id, kind) = (view.cell.id, view.cell.kind);
                match was_typing && kind == Kind::Code {
                    true => self.type_in(id, window, cx),
                    false => {
                        window.focus(&self.focus, cx);
                        self.choose(id, cx);
                    }
                }
            }
            None => self.add(true, Kind::Code, true, cx),
        }
    }

    pub fn run_all(&mut self, cx: &mut Context<Self>) {
        let cells = self.cells.iter().map(|view| view.cell.id).collect();
        self.act(Act::Run { cells }, cx);
    }

    /// Adds a cell below the chosen one, or above it.
    pub fn add(&mut self, below: bool, kind: Kind, and_type: bool, cx: &mut Context<Self>) {
        let at = self.chosen().map(|at| if below { at + 1 } else { at }).unwrap_or(0);
        let after = at.checked_sub(1).and_then(|at| self.cells.get(at)).map(|view| view.cell.id);
        self.is_adding = true;
        self.wants_typing = and_type;
        self.act(Act::Add { after, kind }, cx);
    }

    fn with_chosen(&mut self, act: impl FnOnce(u64) -> Act, cx: &mut Context<Self>) {
        if let Some(cell) = self.chosen {
            self.act(act(cell), cx);
        }
    }

    pub fn change(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.with_chosen(|cell| Act::Change { cell, kind }, cx);
    }

    /// Goes to the next cell from the first or last line of one.
    fn step_out(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.typed_in(window, cx) else { return };
        let is_at_end = {
            let editor = editor.read(cx).editor();
            let line = if down { editor.snapshot().rope().len_lines() - 1 } else { 0 };
            editor.selections().len() == 1 && editor.position().line == line
        };
        let next = self.chosen().map(|at| at.saturating_add_signed(if down { 1 } else { -1 }));
        let Some(view) = next.filter(|_| is_at_end).and_then(|at| self.cells.get(at)) else { return };
        let (id, kind, editor) = (view.cell.id, view.cell.kind, view.editor.clone());
        if Some(id) == self.chosen {
            return;
        }
        cx.stop_propagation();
        if kind == Kind::Words {
            window.focus(&self.focus, cx);
            return self.choose(id, cx);
        }
        let end = if down { 0 } else { editor.read(cx).editor().snapshot().len() };
        editor.update(cx, |editor, cx| editor.show(end..end, cx));
        self.type_in(id, window, cx);
    }

    fn type_python(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| EditorView::single_line("Path of Python, or nothing for the usual one", cx));
        input.update(cx, |input, cx| input.set_text(&self.chosen_python, cx));
        window.focus(&input.focus_handle(cx), cx);
        self.python = Some(input);
        cx.notify();
    }

    fn accept_python(&mut self, _: &AcceptPython, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.python.take() else { return };
        self.chosen_python = input.read(cx).text().trim().to_owned();
        cx.emit(NotebookEvent::ChoosePython(self.chosen_python.clone()));
        window.focus(&self.focus, cx);
        self.act(Act::Restart, cx);
    }

    fn cancel_python(&mut self, _: &CancelPython, window: &mut Window, cx: &mut Context<Self>) {
        self.python = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn size(&self, factor: f32) -> Pixels {
        px((theme::window_font_size() + 1.) * factor * self.zoom)
    }

    /// The width that is there for the content of cells.
    fn width(&self) -> f32 {
        (self.wide - MARGIN * self.zoom - 40.).max(80.)
    }

    fn render_runs(&self, id: String, runs: &[Run], bold: bool) -> AnyElement {
        let mut text = String::new();
        let (mut all, mut links) = (vec![], vec![]);
        let words = self.font.clone();
        for run in runs {
            let start = text.len();
            text.push_str(&run.text);
            let is_link = ["https://", "http://", "mailto:"].iter().any(|kind| run.link.starts_with(kind));
            if is_link {
                links.push((start..text.len(), run.link.clone()));
            }
            let mut font = if run.code { theme::code_font() } else { words.clone() };
            font.weight = if run.bold || bold { FontWeight::BOLD } else { FontWeight::NORMAL };
            font.style = if run.italic { FontStyle::Italic } else { FontStyle::Normal };
            let color = if run.link.is_empty() { theme::text() } else { theme::accent() };
            all.push(TextRun {
                len: run.text.len(),
                font,
                color: color.into(),
                background_color: run.code.then(|| theme::hover().into()),
                underline: is_link.then(|| UnderlineStyle { thickness: px(1.), ..Default::default() }),
                strikethrough: run
                    .strike
                    .then(|| StrikethroughStyle { thickness: px(1.), color: Some(color.into()) }),
            });
        }
        let styled = StyledText::new(text).with_runs(all);
        if links.is_empty() {
            return styled.into_any_element();
        }
        let (ranges, targets): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        InteractiveText::new(SharedString::from(id), styled)
            .on_click(ranges, move |index, _, cx| cx.open_url(&targets[index]))
            .into_any_element()
    }

    fn render_block(&self, id: &str, block: &Drawn) -> AnyElement {
        let block = match block {
            Drawn::Block(block) => block,
            Drawn::Broken => {
                return div()
                    .text_color(theme::muted())
                    .child("A picture that cannot be read")
                    .into_any_element();
            }
            Drawn::Picture(image, width, height) => {
                // Many pictures have dark letters and nothing behind them.
                let paper = div().flex_none().bg(gpui::white()).rounded_sm().overflow_hidden();
                let picture = img(image.clone());
                if *width < 1. || *height < 1. {
                    return div()
                        .flex()
                        .child(paper.child(picture.max_w(px(self.width()))))
                        .into_any_element();
                }
                let scale = self.zoom.min(self.width() / width);
                let picture = picture.w(px(width * scale)).h(px(height * scale));
                return div().flex().child(paper.child(picture)).into_any_element();
            }
        };
        match block {
            Block::Text { style, depth, mark, runs } => {
                let (size, bold) = match style {
                    Style::Heading(level) => {
                        ([1.9, 1.55, 1.3, 1.15, 1.05, 1.][(level - 1) as usize % 6], true)
                    }
                    _ => (1.05, false),
                };
                let text = div().flex_1().min_w_0().child(self.render_runs(id.to_owned(), runs, bold));
                let step = self.size(1.6);
                let row = div()
                    .flex()
                    .pl(step * *depth as f32)
                    .text_size(self.size(size))
                    .line_height(relative(1.5));
                let row = match mark.is_empty() {
                    true => row.child(text),
                    // The mark is left of the text.
                    false => row
                        .pl(step * depth.saturating_sub(1) as f32)
                        .child(
                            div()
                                .flex_none()
                                .min_w(step)
                                .pr_1()
                                .text_color(theme::muted())
                                .child(mark.clone()),
                        )
                        .child(text),
                };
                let row = if *style == Style::Quote {
                    row.border_l_2().border_color(theme::muted()).pl(step * (*depth as f32 + 0.6))
                } else {
                    row
                };
                row.when(bold, |row| row.pt(self.size(0.4))).into_any_element()
            }
            Block::Code { text } => {
                let code = div().p_2().rounded_md().bg(theme::input()).font(theme::code_font());
                code.text_size(self.size(1.)).child(text.clone()).into_any_element()
            }
            Block::Table(rows) => {
                let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                let long = |column: usize| {
                    let size = |row: &Vec<Vec<Run>>| {
                        row.get(column)
                            .map_or(0, |runs| runs.iter().map(|run| run.text.chars().count()).sum())
                    };
                    rows.iter().map(size).max().unwrap_or(0).clamp(3, 60)
                };
                let widths: Vec<Pixels> =
                    (0..columns).map(|column| self.size(long(column) as f32 * 0.62 + 1.6)).collect();
                let rows = rows.iter().enumerate().map(|(at, row)| {
                    let cells = row.iter().enumerate().map(|(column, runs)| {
                        let text = self.render_runs(format!("{id}-{at}-{column}"), runs, at == 0);
                        div().w(widths[column]).px_2().py_1().min_w_0().child(text)
                    });
                    let row = div().flex().border_b_1().border_color(theme::border());
                    row.when(at == 0, |row| row.bg(theme::hover())).children(cells.collect::<Vec<_>>())
                });
                let table = div().text_size(self.size(1.)).border_1().border_color(theme::border());
                div().flex().child(table.children(rows.collect::<Vec<_>>())).into_any_element()
            }
            Block::Rule => div().h(px(1.)).my_2().bg(theme::border()).into_any_element(),
            Block::Picture(_) => div().into_any_element(),
        }
    }

    fn render_text(&self, view: &Entity<EditorView>, most: Option<usize>, cx: &App) -> gpui::Div {
        let view_ = view.read(cx);
        let height = match most {
            Some(most) => view_.line_height() * most as f32,
            None => view_.whole_height(),
        };
        div().h(height).overflow_hidden().child(view.clone())
    }

    fn render_output(
        &self,
        at: usize,
        view: &CellView,
        output: &(u64, OutputView),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = view.cell.id;
        match &output.1 {
            OutputView::Blocks(blocks) => {
                let blocks = blocks.iter().enumerate();
                let blocks =
                    blocks.map(|(i, block)| self.render_block(&format!("output-{id}-{at}-{i}"), block));
                div().flex().flex_col().gap_2().py_1().children(blocks.collect::<Vec<_>>()).into_any_element()
            }
            OutputView::Text(text, is_problem) => {
                let lines = text.read(cx).editor().snapshot().rope().len_lines();
                let is_cut = lines > FEW_LINES + 6 && !view.is_long;
                let shown = self.render_text(text, is_cut.then_some(FEW_LINES), cx);
                let more = is_cut.then(|| {
                    button(format!("more-{id}-{at}"), format!("Show all {lines} lines")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(index) = this.index(id) {
                                this.cells[index].is_long = true;
                                cx.notify();
                            }
                        }),
                    )
                });
                let color = if *is_problem { theme::danger() } else { gpui::rgba(0) };
                div()
                    .py_1()
                    .child(div().border_l_2().border_color(color).child(shown))
                    .children(more.map(|more| div().flex().pt_1().child(more)))
                    .into_any_element()
            }
        }
    }

    fn render_cell(&mut self, index: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.cells.get(index) else { return div().into_any_element() };
        let cell = &view.cell;
        let id = cell.id;
        let is_chosen = self.chosen == Some(id);
        let is_code = cell.kind == Kind::Code;
        let shows_words = cell.kind == Kind::Words && !view.is_open;

        let content = if shows_words {
            let words = div().id(("words", id)).flex().flex_col().gap_2().py_1().cursor_text();
            let words = words.on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.type_in(id, window, cx);
                }
            }));
            match cell.blocks.is_empty() {
                true => words.text_color(theme::muted()).text_size(self.size(1.05)).child("Empty text"),
                false => {
                    let blocks = view.words.iter().enumerate();
                    let blocks =
                        blocks.map(|(i, block)| self.render_block(&format!("words-{id}-{i}"), block));
                    words.children(blocks.collect::<Vec<_>>())
                }
            }
            .into_any_element()
        } else {
            div()
                .py(px(6.))
                .rounded_md()
                .bg(theme::background())
                .border_1()
                .border_color(theme::border())
                .child(self.render_text(&view.editor, None, cx))
                .into_any_element()
        };
        let outputs: Vec<_> = view
            .outputs
            .iter()
            .enumerate()
            .map(|(at, output)| self.render_output(at, view, output, cx))
            .collect();

        let can_run = is_code && self.about.can_run;
        let is_running = cell.is_running;
        let run = button(format!("run-{id}"), if is_running { "■" } else { "▶" }.into())
            .text_size(self.size(0.85))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose(id, cx);
                match is_running {
                    true => this.act(Act::Interrupt, cx),
                    false => this.run(window, cx),
                }
            }));
        let margin = div()
            .flex_none()
            .w(px(MARGIN * self.zoom))
            .pt(px(7.))
            .pr_2()
            .flex()
            .justify_end()
            .items_start()
            .gap_1()
            .text_size(self.size(0.9))
            .text_color(if is_running { theme::accent() } else { theme::muted() })
            .children((can_run && (is_chosen || is_running)).then_some(run))
            .child(div().font(theme::code_font()).child(cell.label.clone()));
        let tools = is_chosen.then(|| {
            let tool = |name: &str, label: &str, act: Act| {
                button(format!("{name}-{id}"), label.to_owned())
                    .on_click(cx.listener(move |this, _, _, cx| this.act(act.clone(), cx)))
            };
            let other = if is_code { ("Text", Kind::Words) } else { ("Code", Kind::Code) };
            div()
                .absolute()
                .top(px(if index == 0 { 2. } else { -10. }))
                .right(px(14.))
                .flex()
                .gap_1()
                .p(px(2.))
                .rounded_md()
                .bg(theme::panel())
                .border_1()
                .border_color(theme::border())
                .text_size(self.size(0.85))
                .child(tool("kind", other.0, Act::Change { cell: id, kind: other.1 }))
                .child(tool("up", "↑", Act::Move { cell: id, up: true }))
                .child(tool("down", "↓", Act::Move { cell: id, up: false }))
                .child(tool("remove", "×", Act::Remove { cell: id }))
        });
        div()
            .relative()
            .w_full()
            .flex()
            .pt_3()
            // Room for the buttons of the first one.
            .when(index == 0, |cell| cell.pt_6())
            .pr_5()
            .pb_1()
            .border_l_2()
            .border_color(if is_chosen { theme::accent() } else { gpui::rgba(0) })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if this.chosen != Some(id) {
                        this.chosen = Some(id);
                        cx.notify();
                    }
                    if this.typed_in(window, cx).is_none() && shows_words {
                        window.focus(&this.focus, cx);
                    }
                }),
            )
            .child(margin)
            .child(div().flex_1().min_w_0().child(content).children(outputs))
            .children(tools)
            .into_any_element()
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = self.about.state;
        let is_on = matches!(state, State::Busy | State::Starting);
        let tool = |name: &str, label: &str| button(format!("bar-{name}"), label.to_owned());
        let light = match state {
            State::Off => theme::muted(),
            State::Starting | State::Busy => gpui::rgb(0xd9952c),
            State::Ready => gpui::rgb(0x3fa564),
        };
        let program = match &self.python {
            Some(input) => div()
                .key_context("NotebookPython")
                .on_action(cx.listener(Self::accept_python))
                .on_action(cx.listener(Self::cancel_python))
                .w(theme::scaled(380.))
                .child(picker::field(input))
                .into_any_element(),
            None => {
                let light = div().flex_none().size(px(8.)).rounded_full().bg(light);
                let name = div().overflow_hidden().whitespace_nowrap().child(self.about.program.clone());
                let label =
                    div().id("python").min_w_0().flex().items_center().gap_2().px_2().py_1().rounded_md();
                let label = label.text_color(theme::muted()).child(light).child(name);
                match self.about.can_run {
                    true => label
                        .cursor_pointer()
                        .hover(|label| label.bg(theme::hover()))
                        .on_click(cx.listener(|this, _, window, cx| this.type_python(window, cx)))
                        .into_any_element(),
                    false => label.into_any_element(),
                }
            }
        };
        let running = self.about.can_run.then(|| {
            [
                tool("all", "Run All").on_click(cx.listener(|this, _, _, cx| this.run_all(cx))),
                tool("stop", "Stop")
                    .when(!is_on, |stop| stop.text_color(theme::muted()))
                    .on_click(cx.listener(|this, _, _, cx| this.act(Act::Interrupt, cx))),
                tool("restart", "Restart").on_click(cx.listener(|this, _, _, cx| this.act(Act::Restart, cx))),
            ]
        });
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(theme::border())
            .child(
                tool("code", "+ Code")
                    .on_click(cx.listener(|this, _, _, cx| this.add(true, Kind::Code, true, cx))),
            )
            .child(
                tool("words", "+ Text")
                    .on_click(cx.listener(|this, _, _, cx| this.add(true, Kind::Words, true, cx))),
            )
            .children(running.into_iter().flatten())
            .child(
                tool("clear", "Clear Outputs")
                    .on_click(cx.listener(|this, _, _, cx| this.act(Act::Clear, cx))),
            )
            .child(div().flex_1())
            .child(program)
    }
}

fn language_of(cell: &Cell, language: &'static str) -> &'static str {
    match cell.kind {
        Kind::Code => language,
        Kind::Words => "markdown",
        Kind::Raw => "plaintext",
    }
}

fn forget(blocks: Vec<Drawn>, cx: &mut App) {
    for block in blocks {
        if let Drawn::Picture(image, ..) = block {
            image.remove_asset(cx);
        }
    }
}

fn button(id: String, label: String) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .flex_none()
        .px_2()
        .py(px(2.))
        .rounded_md()
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(|button| button.bg(theme::hover_strong()))
        .child(label)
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
