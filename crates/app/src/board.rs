//! Shows a page of an extension with lists, texts, fields and buttons, and says what was pressed on it.

mod drawing;

use std::{collections::HashMap, time::Duration};

use editor::Editor;
use extension::{
    board::{Board, Button, Field, Part, Press, Row},
    form::Ink,
};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, ListAlignment, ListState, Subscription, Task,
    Window, actions, prelude::*, px,
};
use text::Buffer;

use crate::{
    blocks::{Drawn, drawn},
    editor_view::{EditorEvent, EditorView},
    picker::to_end,
};

actions!(board, [Next, Previous, Use, Back, Send, LeaveField]);

/// So many lines are laid out at once, of which there may be thousands.
const TOGETHER: usize = 30;

pub fn bind_keys(cx: &mut App) {
    for (keys, action) in [
        ("down", Box::new(Next) as Box<dyn gpui::Action>),
        ("tab", Box::new(Next)),
        ("up", Box::new(Previous)),
        ("shift-tab", Box::new(Previous)),
        ("enter", Box::new(Use)),
        ("space", Box::new(Use)),
        ("escape", Box::new(Back)),
        ("backspace", Box::new(Back)),
    ] {
        crate::bind(cx, keys, action, "Board");
    }
    crate::bind(cx, "enter", Box::new(Send), "BoardLine > Editor");
    crate::bind(cx, "secondary-enter", Box::new(Send), "BoardText > Editor");
    for context in ["BoardLine > Editor", "BoardText > Editor"] {
        crate::bind(cx, "escape", Box::new(LeaveField), context);
        crate::bind(cx, "tab", Box::new(Next), context);
        crate::bind(cx, "shift-tab", Box::new(Previous), context);
    }
}

pub enum BoardEvent {
    /// The extension has to say what comes now.
    Press(Press),
    /// Whether something was typed that would be lost.
    Unsaved(bool),
}

/// A part of the page that is laid out by itself.
enum Item {
    Heading(String),
    Row(Row),
    Words { about: String, blocks: Vec<Drawn> },
    Lines(Vec<(Ink, String)>),
    Field(Field),
    Buttons(Vec<Button>),
}

/// What is typed into a field. It stays while other pages are shown.
struct Input {
    editor: Entity<EditorView>,
    /// What the extension has put there.
    given: String,
    is_draft: bool,
    _changes: Subscription,
}

pub struct BoardView {
    /// What is on screen, with its parts in `items`.
    board: Board,
    items: Vec<Item>,
    inputs: HashMap<String, Input>,
    /// The item and the ID of what the keyboard is at.
    chosen: Option<(usize, String)>,
    /// A button that asks before it does something.
    question: Option<Button>,
    /// What the extension works on, and what it should do after that.
    asked: Option<String>,
    wish: Option<Press>,
    is_unsaved: bool,
    list: ListState,
    /// The width for texts.
    wide: f32,
    focus: FocusHandle,
    clock: Option<Task<()>>,
}

/// Puts a text into a field, with the cursor behind it.
fn fill(editor: &Entity<EditorView>, text: &str, cx: &mut App) {
    editor.update(cx, |editor, cx| editor.set_text(text, cx));
    to_end(editor, cx);
}

impl EventEmitter<BoardEvent> for BoardView {}

impl Focusable for BoardView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BoardView {
    pub fn new(focus: FocusHandle, _: &mut Context<Self>) -> BoardView {
        BoardView {
            board: Board::default(),
            items: vec![],
            inputs: HashMap::new(),
            chosen: None,
            question: None,
            asked: None,
            wish: None,
            is_unsaved: false,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            wide: 800.,
            focus,
            clock: None,
        }
    }

    /// The page on screen, without its parts.
    pub fn board(&self) -> &Board {
        &self.board
    }

    /// The names of all rows and headings, from the top.
    pub fn names(&self) -> Vec<String> {
        let names = self.items.iter().filter_map(|item| match item {
            Item::Heading(name) => Some(name.clone()),
            Item::Row(row) => Some(row.name.clone()),
            _ => None,
        });
        names.collect()
    }

    /// The lines of code on the page, from the top.
    pub fn lines(&self) -> Vec<String> {
        let lines = self.items.iter().filter_map(|item| match item {
            Item::Lines(lines) => Some(lines.iter().map(|(_, line)| line.clone())),
            _ => None,
        });
        lines.flatten().collect()
    }

    /// What is asked before a button does something.
    pub fn question(&self) -> Option<&str> {
        self.question.as_ref().map(|button| button.question.as_str())
    }

    /// What is typed into a field.
    pub fn input(&self, id: &str) -> Option<&Entity<EditorView>> {
        self.inputs.get(id).map(|input| &input.editor)
    }

    /// Whether the extension has answered everything.
    pub fn is_ready(&self) -> bool {
        self.asked.is_none() && !self.board.page.is_empty()
    }

    /// Asks for the first page, although the answer to an earlier question will never come.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.asked = None;
        self.wish = None;
        self.question = None;
        self.send(String::new(), cx);
    }

    /// Does what a row or button is for, or asks first if it wants that.
    pub fn press(&mut self, id: &str, cx: &mut Context<Self>) {
        let buttons = self.items.iter().filter_map(|item| match item {
            Item::Buttons(buttons) => Some(buttons),
            _ => None,
        });
        let button = buttons.flatten().find(|button| button.id == id && !button.question.is_empty());
        match button {
            Some(button) => {
                self.question = Some(button.clone());
                cx.notify();
            }
            None => self.send(id.to_owned(), cx),
        }
    }

    fn send(&mut self, id: String, cx: &mut Context<Self>) {
        let fields = self.items.iter().filter_map(|item| match item {
            Item::Field(field) => Some(&field.id),
            _ => None,
        });
        let texts = fields.filter_map(|id| Some((id.clone(), self.inputs.get(id)?.editor.read(cx).text())));
        let press = Press { id, texts: texts.collect() };
        match &self.asked {
            // Pressed twice, it should not be done twice.
            Some(asked) if *asked == press.id => {}
            Some(_) => self.wish = Some(press),
            None => {
                self.asked = Some(press.id.clone());
                self.clock = None;
                cx.emit(BoardEvent::Press(press));
            }
        }
        cx.notify();
    }

    /// Shows the page that the extension answered with.
    pub fn show(&mut self, mut board: Board, window: &mut Window, cx: &mut Context<Self>) {
        self.asked = None;
        let is_same = board.page == self.board.page;
        let mut items = vec![];
        for part in std::mem::take(&mut board.parts) {
            match part {
                Part::Heading(text) => items.push(Item::Heading(text)),
                Part::Row(row) => items.push(Item::Row(row)),
                Part::Words { about, blocks } => items.push(Item::Words { about, blocks: drawn(blocks) }),
                Part::Lines(mut lines) => {
                    while !lines.is_empty() {
                        let rest = lines.split_off(lines.len().min(TOGETHER));
                        items.push(Item::Lines(std::mem::replace(&mut lines, rest)));
                    }
                }
                Part::Field(field) => items.push(Item::Field(field)),
                Part::Buttons(buttons) => items.push(Item::Buttons(buttons)),
            }
        }
        for id in &board.clear {
            if let Some(input) = self.inputs.get(id) {
                let given = input.given.clone();
                fill(&input.editor.clone(), &given, cx);
            }
        }
        for item in &items {
            if let Item::Field(field) = item {
                self.prepare(field, cx);
            }
        }
        self.items = items;
        self.board = board;
        let place = self.list.logical_scroll_top();
        self.list.reset(self.items.len());
        if is_same {
            self.list.scroll_to(place);
        } else {
            self.question = None;
            if self.inputs.values().any(|input| input.editor.focus_handle(cx).is_focused(window)) {
                window.focus(&self.focus, cx);
            }
        }
        let stops = self.stops();
        let chosen = self.chosen.take().filter(|_| is_same);
        let is_there = |(_, id): &(usize, String)| stops.iter().find(|(_, other)| other == id).cloned();
        self.chosen = chosen.as_ref().and_then(is_there).or_else(|| self.first_stop(&stops));
        self.look_for_drafts(cx);
        if let Some(wish) = self.wish.take() {
            self.asked = Some(wish.id.clone());
            cx.emit(BoardEvent::Press(wish));
        }
        cx.notify();
    }

    /// Makes room for what is typed into a field, unless there is some.
    fn prepare(&mut self, field: &Field, cx: &mut Context<Self>) {
        if let Some(input) = self.inputs.get_mut(&field.id) {
            // What the user typed counts more.
            if input.given != field.value && input.editor.read(cx).text() == input.given {
                input.given.clone_from(&field.value);
                fill(&input.editor.clone(), &field.value, cx);
            }
            return;
        }
        let editor = cx.new(|cx| {
            if !field.is_long {
                return EditorView::single_line(&field.hint, cx);
            }
            let mut editor = EditorView::new(Editor::new(Buffer::new("")), cx);
            editor.line_numbers = false;
            editor.word_wrap = true;
            editor.looks.minimap = false;
            editor.looks.headers = false;
            editor.set_language("markdown", cx);
            editor
        });
        if !field.value.is_empty() {
            fill(&editor, &field.value, cx);
        }
        let changes = cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::Changed) {
                this.look_for_drafts(cx);
            }
        });
        let input = Input { editor, given: field.value.clone(), is_draft: field.is_draft, _changes: changes };
        self.inputs.insert(field.id.clone(), input);
    }

    /// Says when there is something to lose, or not any more.
    fn look_for_drafts(&mut self, cx: &mut Context<Self>) {
        let is_unsaved = self.inputs.values().filter(|input| input.is_draft).any(|input| {
            let text = input.editor.read(cx).text();
            text != input.given && !text.trim().is_empty()
        });
        if std::mem::replace(&mut self.is_unsaved, is_unsaved) != is_unsaved {
            cx.emit(BoardEvent::Unsaved(is_unsaved));
        }
    }

    /// Everything that the keyboard can go to, with its item.
    fn stops(&self) -> Vec<(usize, String)> {
        let mut stops = vec![];
        for (index, item) in self.items.iter().enumerate() {
            match item {
                Item::Row(row) if !row.id.is_empty() => stops.push((index, row.id.clone())),
                Item::Field(field) => stops.push((index, field.id.clone())),
                Item::Buttons(all) => stops.extend(all.iter().map(|button| (index, button.id.clone()))),
                _ => {}
            }
        }
        stops
    }

    /// Lists are what a page is for, so the first row comes before fields and buttons above it.
    fn first_stop(&self, stops: &[(usize, String)]) -> Option<(usize, String)> {
        let is_row = |(index, _): &&(usize, String)| matches!(self.items[*index], Item::Row(_));
        stops.iter().find(is_row).or(stops.first()).cloned()
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.stops();
        let now = self.chosen.as_ref().and_then(|chosen| stops.iter().position(|stop| stop == chosen));
        let next = match now {
            Some(now) => now.saturating_add_signed(by).min(stops.len().saturating_sub(1)),
            None => 0,
        };
        let Some(stop) = stops.get(next).cloned() else { return };
        self.list.scroll_to_reveal_item(stop.0);
        // From field to field one can go on typing, but a list should not end in one by accident.
        let was_typing = !self.focus.is_focused(window);
        match self.inputs.get(&stop.1).filter(|_| was_typing) {
            Some(input) if matches!(self.items[stop.0], Item::Field(_)) => {
                window.focus(&input.editor.focus_handle(cx), cx);
            }
            _ => window.focus(&self.focus, cx),
        }
        self.chosen = Some(stop);
        cx.notify();
    }

    /// Presses what is chosen, goes into a field, or says yes to a question.
    fn use_chosen(&mut self, _: &Use, window: &mut Window, cx: &mut Context<Self>) {
        if self.question.is_some() {
            return self.agree(cx);
        }
        let Some((index, id)) = self.chosen.clone() else { return };
        match (self.items.get(index), self.inputs.get(&id)) {
            (Some(Item::Field(_)), Some(input)) => window.focus(&input.editor.focus_handle(cx), cx),
            _ => self.press(&id, cx),
        }
        cx.notify();
    }

    fn agree(&mut self, cx: &mut Context<Self>) {
        if let Some(button) = self.question.take() {
            self.send(button.id, cx);
        }
    }

    fn go_back(&mut self, _: &Back, _: &mut Window, cx: &mut Context<Self>) {
        if self.question.take().is_some() {
            return cx.notify();
        }
        if !self.board.back.is_empty() {
            let back = self.board.back.clone();
            self.send(back, cx);
        }
    }

    /// Presses the button of the field that is typed in.
    fn send_field(&mut self, _: &Send, window: &mut Window, cx: &mut Context<Self>) {
        let is_typed_in = |field: &&Field| {
            let input = self.inputs.get(&field.id);
            input.is_some_and(|input| input.editor.focus_handle(cx).is_focused(window))
        };
        let fields = self.items.iter().filter_map(|item| match item {
            Item::Field(field) => Some(field),
            _ => None,
        });
        let enter = fields.into_iter().find(is_typed_in).map(|field| field.enter.clone());
        if let Some(enter) = enter.filter(|enter| !enter.is_empty()) {
            window.focus(&self.focus, cx);
            self.press(&enter, cx);
        }
    }

    /// Only a page that is drawn is brought up to date by itself.
    fn wait_for_news(&mut self, cx: &mut Context<Self>) {
        let Some((id, after)) = self.board.again.clone().filter(|_| self.asked.is_none()) else { return };
        if self.clock.is_some() {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(after.max(1000) as u64));
        self.clock = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                if this.asked.is_none() && this.question.is_none() {
                    this.send(id, cx);
                }
                this.clock = None;
            });
        }));
    }
}
