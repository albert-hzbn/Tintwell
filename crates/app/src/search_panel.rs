//! The panel for finding text in all files, with what was found in each of them.

use std::{path::PathBuf, time::Duration};

use editor::{Query, SearchOptions};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, IntoElement,
    Render, ScrollStrategy, SharedString, StyledText, Subscription, Task, UniformListScrollHandle, Window,
    actions, div, prelude::*, uniform_list,
};

use crate::{
    editor_view::{EditorEvent, EditorView},
    picker::field,
    search::{Found, Hit, Job, LIMIT},
    theme,
};

actions!(search, [Next, Previous, NextPage, PreviousPage, Open, Close, MatchCase, MatchWord, UseRegex]);

/// A pause in typing after which the search starts.
const PAUSE: Duration = Duration::from_millis(200);
const PAGE: isize = 15;

pub fn bind_keys(cx: &mut App) {
    for (keys, action) in [
        ("down", Box::new(Next) as Box<dyn gpui::Action>),
        ("up", Box::new(Previous)),
        ("pagedown", Box::new(NextPage)),
        ("pageup", Box::new(PreviousPage)),
        ("enter", Box::new(Open)),
        ("escape", Box::new(Close)),
        ("alt-c", Box::new(MatchCase)),
        ("alt-w", Box::new(MatchWord)),
        ("alt-r", Box::new(UseRegex)),
    ] {
        crate::bind(cx, keys, action, "SearchPanel");
    }
}

pub enum SearchEvent {
    /// Something should be searched. The window knows where.
    Wanted,
    Open(PathBuf, Hit),
    Close,
}

/// A file, or a place in it.
#[derive(Clone, Copy)]
enum Row {
    File(usize),
    Hit(usize, usize),
}

pub struct SearchPanel {
    input: Entity<EditorView>,
    options: SearchOptions,
    found: Vec<Found>,
    rows: Vec<Row>,
    count: usize,
    selected: usize,
    /// Why nothing can be searched.
    problem: Option<String>,
    is_searching: bool,
    scroll: UniformListScrollHandle,
    /// The search ends when this goes away.
    task: Option<Task<()>>,
    _changes: Subscription,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl Focusable for SearchPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl SearchPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| EditorView::single_line("Find in all files", cx));
        let changes = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, EditorEvent::Changed(..)) {
                this.search_soon(cx);
            }
        });
        SearchPanel {
            input,
            options: SearchOptions::default(),
            found: vec![],
            rows: vec![],
            count: 0,
            selected: 0,
            problem: None,
            is_searching: false,
            scroll: UniformListScrollHandle::new(),
            task: None,
            _changes: changes,
        }
    }

    /// Searches for this, or once more for what is in the field.
    pub fn start(&mut self, wanted: Option<String>, cx: &mut Context<Self>) {
        let text = wanted.unwrap_or_else(|| self.input.read(cx).text());
        self.input.update(cx, |input, cx| input.set_text(&text, cx));
        self.search_soon(cx);
    }

    fn search_soon(&mut self, cx: &mut Context<Self>) {
        self.is_searching = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |_, cx| cx.emit(SearchEvent::Wanted));
        }));
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        (self.found, self.rows) = (vec![], vec![]);
        (self.count, self.selected) = (0, 0);
        self.problem = None;
        self.is_searching = false;
        self.task = None;
        cx.notify();
    }

    /// Says why nothing can be searched.
    pub fn cannot(&mut self, why: &str, cx: &mut Context<Self>) {
        self.clear(cx);
        self.problem = Some(why.to_owned());
    }

    /// Runs the search that `job` makes from the query. What it finds shows up at once.
    pub fn search(&mut self, job: impl FnOnce(Query) -> Job, cx: &mut Context<Self>) {
        let query = Query::new(&self.input.read(cx).text(), self.options);
        self.clear(cx);
        let job = match query {
            Ok(Some(query)) => job(query),
            Ok(None) => return,
            Err(error) => return self.cannot(&error, cx),
        };
        let (sender, found) = mpsc::unbounded();
        // It notices when the receiver is gone.
        cx.background_spawn(async move { job.run(sender) }).detach();
        self.is_searching = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            // Everything that is ready is shown together, so that many files do not mean many frames.
            let mut found = found.ready_chunks(200);
            while let Some(more) = found.next().await {
                if this.update(cx, |this, cx| this.add(more, cx)).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.is_searching = false;
                cx.notify();
            });
        }));
    }

    fn add(&mut self, more: Vec<Found>, cx: &mut Context<Self>) {
        for found in more {
            let file = self.found.len();
            self.rows.push(Row::File(file));
            self.rows.extend((0..found.hits.len()).map(|hit| Row::Hit(file, hit)));
            self.count += found.hits.len();
            self.found.push(found);
        }
        // The first place, and not its file.
        self.selected = self.selected.max(1);
        cx.notify();
    }

    /// What the panel says above the list.
    pub fn state(&self, cx: &App) -> String {
        let files = self.found.len();
        let (places, files) = match (self.count, files) {
            (1, _) => ("1 place".to_owned(), "1 file".to_owned()),
            (count, 1) => (format!("{count} places"), "1 file".to_owned()),
            (count, files) => (format!("{count} places"), format!("{files} files")),
        };
        match &self.problem {
            Some(problem) => problem.clone(),
            None if self.is_searching && self.count == 0 => "Searching…".into(),
            None if self.is_searching => format!("{places} in {files} so far…"),
            None if self.count >= LIMIT => format!("The first {places}, in {files}"),
            None if self.count > 0 => format!("{places} in {files}"),
            None if self.input.read(cx).text().is_empty() => String::new(),
            None => "Nothing found".into(),
        }
    }

    /// What the rows say, for tests.
    pub fn labels(&self) -> Vec<String> {
        let label = |row: &Row| match *row {
            Row::File(file) => self.found[file].name.clone(),
            Row::Hit(file, hit) => {
                let hit = &self.found[file].hits[hit];
                format!("{}: {}", hit.line + 1, hit.shown)
            }
        };
        self.rows.iter().map(label).collect()
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        let mut to = self.selected.saturating_add_signed(by).min(last);
        if matches!(self.rows[to], Row::File(_)) {
            // A file is always followed by a place in it, and only the first has none before.
            to = if by < 0 && to > 0 { to - 1 } else { to + 1 };
        }
        self.selected = to;
        // With its file, if that is right above.
        let shown = to - matches!(self.rows[to - 1], Row::File(_)) as usize;
        self.scroll.scroll_to_item(if by < 0 { shown } else { to }, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        let (file, hit) = match self.rows.get(index) {
            Some(Row::File(file)) => (*file, 0),
            Some(Row::Hit(file, hit)) => (*file, *hit),
            None => return,
        };
        self.selected = index;
        let found = &self.found[file];
        cx.emit(SearchEvent::Open(found.path.clone(), found.hits[hit].clone()));
        cx.notify();
    }

    fn toggle(&mut self, option: fn(&mut SearchOptions) -> &mut bool, cx: &mut Context<Self>) {
        *option(&mut self.options) ^= true;
        self.search_soon(cx);
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = div()
            .id(index)
            .h(theme::scaled(24.))
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(|row| row.bg(theme::hover()))
            .on_click(cx.listener(move |this, _, _, cx| this.open(index, cx)));
        match self.rows[index] {
            Row::File(file) => {
                let found = &self.found[file];
                row.px_2()
                    .child(div().min_w_0().truncate().child(SharedString::from(found.name.clone())))
                    .child(div().flex_none().text_color(theme::muted()).child(found.hits.len().to_string()))
            }
            Row::Hit(file, hit) => {
                let hit = &self.found[file].hits[hit];
                let mark = HighlightStyle {
                    background_color: Some(theme::search_match().into()),
                    ..Default::default()
                };
                let text = StyledText::new(hit.shown.clone()).with_highlights([(hit.marked.clone(), mark)]);
                row.pl_4()
                    .when(index == self.selected, |row| row.bg(theme::selection()))
                    .child(div().flex_none().text_color(theme::muted()).child((hit.line + 1).to_string()))
                    .child(div().flex_1().min_w_0().overflow_hidden().child(text))
            }
        }
        .into_any_element()
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let option = |id: &'static str, on: bool, change: fn(&mut SearchOptions) -> &mut bool| {
            let button = div().id(id).flex_none().px_2().rounded_sm().cursor_pointer().child(id);
            button
                .hover(|b| b.bg(theme::hover()))
                .when(on, |b| b.bg(theme::button()).text_color(theme::button_text()))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(change, cx)))
        };
        let options = div()
            .flex()
            .gap_1()
            .child(option("Aa", self.options.case, |o| &mut o.case))
            .child(option("Word", self.options.word, |o| &mut o.word))
            .child(option(".*", self.options.regex, |o| &mut o.regex))
            .child(div().flex_1())
            .child(
                div()
                    .id("close-search")
                    .px_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|b| b.bg(theme::hover()))
                    .child("×")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchEvent::Close))),
            );
        let rows = cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
            let range = range.start..range.end.min(this.rows.len());
            range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
        });
        div()
            .key_context("SearchPanel")
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.step(PAGE, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.step(-PAGE, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.open(this.selected, cx)))
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(SearchEvent::Close)))
            .on_action(cx.listener(|this, _: &MatchCase, _, cx| this.toggle(|o| &mut o.case, cx)))
            .on_action(cx.listener(|this, _: &MatchWord, _, cx| this.toggle(|o| &mut o.word, cx)))
            .on_action(cx.listener(|this, _: &UseRegex, _, cx| this.toggle(|o| &mut o.regex, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::panel())
            .child(
                div()
                    .flex_none()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(field(&self.input))
                    .child(options)
                    .child(div().text_color(theme::muted()).child(self.state(cx))),
            )
            .child(uniform_list("found", self.rows.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0())
    }
}
