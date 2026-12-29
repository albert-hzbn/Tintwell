//! Find and replace in the active tab.

use std::{collections::VecDeque, ops::Range};

use editor::{Editor, Query, SearchOptions};
use gpui::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, actions, div,
    prelude::FluentBuilder, px,
};

use crate::{
    commands::{Find, FindNext, FindPrevious, Replace},
    editor_view::{AT_ONCE, EditorEvent, EditorView},
    picker::field,
    theme,
    workspace::{TabId, Workspace},
};

actions!(
    find,
    [CloseFind, FindEnter, FindShiftEnter, SwitchField, ReplaceAll, MatchCase, MatchWord, UseRegex]
);

/// Beyond this, only the first matches are shown and counted.
const MATCH_LIMIT: usize = 20_000;

/// What to do when the matches are known.
enum After {
    /// Show the first one from the cursor on.
    First,
    /// Go to the next one, or to the one before.
    Step(bool),
    /// Replace the selected one and go to the next. Without one selected, only go there.
    Replace,
}

fn neighbor<'a>(matches: &'a [Range<usize>], from: &Range<usize>, forward: bool) -> Option<&'a Range<usize>> {
    if forward {
        matches.iter().find(|m| m.start >= from.end).or(matches.first())
    } else {
        matches.iter().rfind(|m| m.end <= from.start).or(matches.last())
    }
}

pub fn bind_keys(cx: &mut App) {
    crate::bind(cx, "escape", Box::new(CloseFind), "Find");
    crate::bind(cx, "enter", Box::new(FindEnter), "Find");
    crate::bind(cx, "shift-enter", Box::new(FindShiftEnter), "Find");
    crate::bind(cx, "tab", Box::new(SwitchField), "Find");
    crate::bind(cx, "shift-tab", Box::new(SwitchField), "Find");
    crate::bind(cx, "secondary-alt-enter", Box::new(ReplaceAll), "Find");
    crate::bind(cx, "alt-c", Box::new(MatchCase), "Find");
    crate::bind(cx, "alt-w", Box::new(MatchWord), "Find");
    crate::bind(cx, "alt-r", Box::new(UseRegex), "Find");
}

pub(crate) struct FindBar {
    query: Entity<EditorView>,
    replacement: Entity<EditorView>,
    replacing: bool,
    visible: bool,
    options: SearchOptions,
    /// What the fields ask for, or why it cannot be searched.
    built: Result<Option<Query>, String>,
    matches: Vec<Range<usize>>,
    /// The tab they are from.
    tab: Option<TabId>,
    /// Counts what was asked for, to know an answer that comes too late.
    round: u64,
    /// The matches are not known yet.
    is_searching: bool,
    /// A search runs in the background, perhaps for something that nobody wants any more.
    is_busy: bool,
    /// What to do with the matches, in this order.
    waiting: VecDeque<After>,
    /// A step to another match while the bar is closed.
    stepping: Option<Task<()>>,
    _changes: Subscription,
}

impl FindBar {
    pub fn new(cx: &mut Context<Workspace>) -> Self {
        let query = cx.new(|cx| EditorView::single_line("Find", cx));
        let changes = cx.subscribe(&query, |this, _, event, cx| {
            if matches!(event, EditorEvent::Changed) {
                this.query_changed(cx);
            }
        });
        FindBar {
            query,
            replacement: cx.new(|cx| EditorView::single_line("Replace", cx)),
            replacing: false,
            visible: false,
            options: SearchOptions::default(),
            built: Ok(None),
            matches: vec![],
            tab: None,
            round: 0,
            is_searching: false,
            is_busy: false,
            waiting: VecDeque::new(),
            stepping: None,
            _changes: changes,
        }
    }
}

impl Workspace {
    /// How many matches are marked, for tests and the status text.
    pub fn match_count(&self) -> usize {
        self.find.matches.len()
    }

    pub(crate) fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(false, window, cx);
    }

    pub(crate) fn replace(&mut self, _: &Replace, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(true, window, cx);
    }

    fn open_find(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Pictures have no text.
        if !self.is_enabled(&Find, cx) {
            return;
        }
        self.find.visible = true;
        self.find.replacing = replacing && self.active_viewer().is_none();
        if let Some(viewer) = self.active_viewer().cloned() {
            viewer.update(cx, |v, cx| {
                v.read_text(cx);
                v.start_here(cx);
            });
        }
        let selected = {
            let editor = self.editor().read(cx).editor();
            let range = editor.newest().range();
            let text = editor.snapshot();
            let one_line =
                range.len() < 1000 && !text.rope().byte_slice(range.clone()).chars().any(|c| c == '\n');
            (!range.is_empty() && one_line).then(|| text.rope().byte_slice(range).to_string())
        };
        let text = selected.unwrap_or_else(|| self.find.query.read(cx).text());
        self.find.query.update(cx, |q, cx| q.set_text(&text, cx));
        window.focus(&self.find.query.focus_handle(cx), cx);
        self.refresh_matches(cx);
    }

    fn close_find(&mut self, _: &CloseFind, window: &mut Window, cx: &mut Context<Self>) {
        self.find.visible = false;
        self.find.is_searching = false;
        self.find.waiting.clear();
        self.find.matches.clear();
        self.editor().update(cx, |e, cx| e.set_matches(vec![], cx));
        window.focus(&self.editor().focus_handle(cx), cx);
        cx.notify();
    }

    /// The text of pages can be searched now.
    pub(crate) fn text_ready(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.tab_id() == id && self.find.visible {
            self.query_changed(cx);
        }
    }

    fn query_changed(&mut self, cx: &mut Context<Self>) {
        self.find.built = Query::new(&self.find.query.read(cx).text(), self.find.options);
        self.refresh_matches(cx);
        self.find.waiting.clear();
        if self.find.visible {
            self.after_search(After::First, cx);
        }
    }

    /// Searches again. Called whenever the text, the tab or the query changes. Large texts are searched in the
    /// background, and have no matches until that is done.
    pub(crate) fn refresh_matches(&mut self, cx: &mut Context<Self>) {
        self.find.round += 1;
        if self.find.tab.replace(self.tab_id()) != Some(self.tab_id()) {
            self.find.waiting.clear();
        }
        let query = self.find.built.as_ref().ok().and_then(|q| q.as_ref()).filter(|_| self.find.visible);
        let text = self.editor().read(cx).editor().snapshot();
        self.find.is_searching = query.is_some() && text.len() > AT_ONCE;
        if self.find.is_searching {
            self.set_matches(vec![], cx);
            return self.search(cx);
        }
        let matches = query.map_or(vec![], |q| q.find_all(&text, MATCH_LIMIT));
        self.set_matches(matches, cx);
    }

    fn set_matches(&mut self, matches: Vec<Range<usize>>, cx: &mut Context<Self>) {
        self.find.matches = matches.clone();
        self.editor().update(cx, |e, cx| e.set_matches(matches, cx));
        cx.notify();
    }

    /// Searches in the background, once more if something changed meanwhile. Only one search runs at a time.
    fn search(&mut self, cx: &mut Context<Self>) {
        let Ok(Some(query)) = self.find.built.clone() else { return };
        if std::mem::replace(&mut self.find.is_busy, true) {
            return;
        }
        let (round, text) = (self.find.round, self.editor().read(cx).editor().snapshot());
        let searching = cx.background_spawn(async move { query.find_all(&text, MATCH_LIMIT) });
        cx.spawn(async move |this, cx| {
            let matches = searching.await;
            let _ = this.update(cx, |this, cx| {
                this.find.is_busy = false;
                if !this.find.is_searching {
                    return;
                }
                if this.find.round != round {
                    return this.search(cx);
                }
                this.find.is_searching = false;
                this.set_matches(matches, cx);
                while !this.find.is_searching
                    && let Some(after) = this.find.waiting.pop_front()
                {
                    this.after_search(after, cx);
                }
            });
        })
        .detach();
    }

    /// Does something with the matches, as soon as they are known.
    fn after_search(&mut self, after: After, cx: &mut Context<Self>) {
        if self.find.is_searching {
            return self.find.waiting.push_back(after);
        }
        let current = self.editor().read(cx).editor().newest().range();
        let matches = &self.find.matches;
        let next = match after {
            // While typing, starting where the cursor is.
            After::First => matches.iter().find(|m| m.start >= current.start).or(matches.first()),
            After::Step(forward) => neighbor(matches, &current, forward),
            After::Replace => {
                if matches.contains(&current) {
                    self.replace_ranges(vec![current], cx);
                    self.refresh_matches(cx);
                    // Before anything that was asked for later.
                    if self.find.is_searching {
                        return self.find.waiting.push_front(After::Step(true));
                    }
                }
                return self.after_search(After::Step(true), cx);
            }
        };
        if let Some(range) = next.cloned() {
            self.show(range, cx);
        }
    }

    fn show(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.editor().update(cx, |e, cx| e.show(range, cx));
    }

    fn step_match(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.query.read(cx).text().is_empty() {
            return self.open_find(false, window, cx);
        }
        if self.find.visible {
            return self.after_search(After::Step(forward), cx);
        }
        // The keys also work while the bar is closed.
        let Ok(Some(query)) = self.find.built.clone() else { return };
        let (id, text) = (self.tab_id(), self.editor().read(cx).editor().snapshot());
        let step = move |this: &mut Self, matches: &[Range<usize>], cx: &mut Context<Self>| {
            let current = this.editor().read(cx).editor().newest().range();
            if let Some(range) = neighbor(matches, &current, forward) {
                this.show(range.clone(), cx);
            }
        };
        if text.len() <= AT_ONCE {
            return step(self, &query.find_all(&text, MATCH_LIMIT), cx);
        }
        let version = text.version();
        let searching = cx.background_spawn(async move { query.find_all(&text, MATCH_LIMIT) });
        // A key that is held down steps as fast as the text can be searched.
        self.find.stepping = Some(cx.spawn(async move |this, cx| {
            let matches = searching.await;
            let _ = this.update(cx, |this, cx| {
                let is_same = this.editor().read(cx).editor().buffer().version() == version;
                if this.tab_id() == id && is_same {
                    step(this, &matches, cx);
                }
            });
        }));
    }

    pub(crate) fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.step_match(true, window, cx);
    }

    pub(crate) fn find_previous(&mut self, _: &FindPrevious, window: &mut Window, cx: &mut Context<Self>) {
        self.step_match(false, window, cx);
    }

    fn find_enter(&mut self, _: &FindEnter, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.replacement.focus_handle(cx).is_focused(window) {
            self.replace_one(window, cx);
        } else {
            self.step_match(true, window, cx);
        }
    }

    /// Replaces the selected match and goes to the next. Without one selected, only goes there.
    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.query.read(cx).text().is_empty() {
            return self.open_find(false, window, cx);
        }
        self.after_search(After::Replace, cx);
    }

    fn replace_all(&mut self, _: &ReplaceAll, _: &mut Window, cx: &mut Context<Self>) {
        let Ok(Some(query)) = self.find.built.clone() else { return };
        let with = self.find.replacement.read(cx).text();
        let replace = move |e: &mut Editor| {
            // More than are shown, but still an exact answer.
            let matches = query.find_all(&e.snapshot(), usize::MAX);
            e.replace_matches(&query, &matches, &with)
        };
        self.editor().update(cx, |e, cx| e.run_behind(replace, cx));
    }

    fn replace_ranges(&mut self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let with = self.find.replacement.read(cx).text();
        if let Ok(Some(query)) = self.find.built.clone() {
            self.editor().update(cx, |e, cx| e.update(cx, |e| e.replace_matches(&query, &ranges, &with)));
        }
    }

    fn switch_field(&mut self, _: &SwitchField, window: &mut Window, cx: &mut Context<Self>) {
        let on_query = self.find.query.focus_handle(cx).is_focused(window);
        let next = if on_query && self.find.replacing { &self.find.replacement } else { &self.find.query };
        window.focus(&next.focus_handle(cx), cx);
    }

    fn toggle_option(&mut self, option: fn(&mut SearchOptions) -> &mut bool, cx: &mut Context<Self>) {
        let value = option(&mut self.find.options);
        *value = !*value;
        self.query_changed(cx);
    }

    pub(crate) fn render_find(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.find.visible {
            return None;
        }
        let find = &self.find;
        let current = self.editor().read(cx).editor().newest().range();
        let count = find.matches.len();
        let reading = self.active_viewer().is_some_and(|v| v.read(cx).is_reading_text());
        let state = match (&find.built, find.matches.binary_search_by_key(&current.start, |m| m.start)) {
            (Err(error), _) => error.clone(),
            (Ok(None), _) => String::new(),
            _ if reading => "Reading the pages…".into(),
            _ if find.is_searching => "Searching…".into(),
            _ if count == 0 => "No results".into(),
            (_, Ok(i)) => format!("{} of {count}", i + 1),
            _ => format!("{count} results"),
        };
        let button = |id: &'static str, label: &'static str| {
            let base = div().id(id).flex_none().px_2().py(px(2.)).rounded_sm().cursor_pointer();
            base.hover(|b| b.bg(theme::hover())).child(label)
        };
        let option = |id, label, on: bool| {
            button(id, label).when(on, |b| b.bg(theme::button()).text_color(theme::button_text()))
        };
        Some(
            div()
                .key_context("Find")
                .on_action(cx.listener(Self::close_find))
                .on_action(cx.listener(Self::find_enter))
                .on_action(cx.listener(|this, _: &FindShiftEnter, w, cx| this.step_match(false, w, cx)))
                .on_action(cx.listener(Self::switch_field))
                .on_action(cx.listener(Self::replace_all))
                .on_action(cx.listener(|this, _: &MatchCase, _, cx| this.toggle_option(|o| &mut o.case, cx)))
                .on_action(cx.listener(|this, _: &MatchWord, _, cx| this.toggle_option(|o| &mut o.word, cx)))
                .on_action(cx.listener(|this, _: &UseRegex, _, cx| this.toggle_option(|o| &mut o.regex, cx)))
                .flex_none()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .bg(theme::panel())
                .border_b_1()
                .border_color(theme::border())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(field(&find.query).flex_1())
                        .child(
                            option("case", "Aa", find.options.case).on_click(
                                cx.listener(|this, _, _, cx| this.toggle_option(|o| &mut o.case, cx)),
                            ),
                        )
                        .child(
                            option("word", "Word", find.options.word).on_click(
                                cx.listener(|this, _, _, cx| this.toggle_option(|o| &mut o.word, cx)),
                            ),
                        )
                        .child(
                            option("regex", ".*", find.options.regex).on_click(
                                cx.listener(|this, _, _, cx| this.toggle_option(|o| &mut o.regex, cx)),
                            ),
                        )
                        .child(
                            button("previous", "↑")
                                .on_click(cx.listener(|t, _, w, cx| t.step_match(false, w, cx))),
                        )
                        .child(
                            button("next", "↓")
                                .on_click(cx.listener(|t, _, w, cx| t.step_match(true, w, cx))),
                        )
                        .child(
                            div()
                                .w(px(170.))
                                .flex_none()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_color(theme::muted())
                                .child(SharedString::from(state)),
                        )
                        .child(
                            button("close", "×")
                                .on_click(cx.listener(|t, _, w, cx| t.close_find(&CloseFind, w, cx))),
                        ),
                )
                .when(find.replacing, |bar| {
                    bar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(field(&find.replacement).flex_1())
                            .child(
                                button("replace", "Replace")
                                    .on_click(cx.listener(|t, _, w, cx| t.replace_one(w, cx))),
                            )
                            .child(
                                button("replace-all", "Replace All")
                                    .on_click(cx.listener(|t, _, w, cx| t.replace_all(&ReplaceAll, w, cx))),
                            ),
                    )
                }),
        )
    }
}
