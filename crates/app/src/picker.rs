//! A field with a list below it, for choosing a command, file, language or line.

use std::ops::Range;

use editor::{Motion, Selection};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render, Rgba, SharedString,
    Subscription, Window, actions, div, prelude::*, px,
};

use crate::{
    editor_view::{EditorEvent, EditorView},
    icons, theme,
};

actions!(picker, [Next, Previous, NextPage, PreviousPage, Confirm, Complete, Edit, Dismiss]);

const ROWS: usize = 12;

pub fn bind_keys(cx: &mut App) {
    crate::bind(cx, "down", Box::new(Next), "Picker");
    crate::bind(cx, "up", Box::new(Previous), "Picker");
    crate::bind(cx, "pagedown", Box::new(NextPage), "Picker");
    crate::bind(cx, "pageup", Box::new(PreviousPage), "Picker");
    crate::bind(cx, "enter", Box::new(Confirm), "Picker");
    crate::bind(cx, "tab", Box::new(Complete), "Picker");
    crate::bind(cx, "secondary-e", Box::new(Edit), "Picker");
    crate::bind(cx, "escape", Box::new(Dismiss), "Picker");
}

pub struct PickerItem {
    pub label: SharedString,
    pub detail: SharedString,
    /// Shows a button for changing it.
    pub is_editable: bool,
    icon: Option<(&'static [u8], Rgba)>,
}

impl PickerItem {
    pub fn new(label: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        PickerItem { label: label.into(), detail: detail.into(), is_editable: false, icon: None }
    }

    pub fn with_icon(self, drawing: &'static [u8], color: Rgba) -> Self {
        PickerItem { icon: Some((drawing, color)), ..self }
    }

    pub fn editable(self) -> Self {
        PickerItem { is_editable: true, ..self }
    }
}

pub enum PickerEvent {
    /// The index of the chosen item, if there is one, and what was typed.
    Confirmed(Option<usize>, String),
    /// The item should be changed instead of being chosen.
    Edited(usize),
    Dismissed,
    /// An address was typed, and other items may fit it.
    Typed(String),
    /// The address should go on with this item.
    Completed(usize),
    /// Another item is selected, but not chosen yet.
    Selected(usize),
}

pub struct Picker {
    input: Entity<EditorView>,
    items: Vec<PickerItem>,
    /// Indexes of the items that match, best first.
    shown: Vec<usize>,
    selected: usize,
    empty: SharedString,
    /// What an address is for, and which keys help. Whoever asked for one chooses the items while it is typed.
    address: Option<(SharedString, SharedString)>,
    _changes: Subscription,
}

impl EventEmitter<PickerEvent> for Picker {}

impl Focusable for Picker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Picker {
    /// `empty` is shown when nothing matches.
    pub fn new(placeholder: &str, empty: &str, items: Vec<PickerItem>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| EditorView::single_line(placeholder, cx));
        let changes = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, EditorEvent::Changed(..)) {
                this.filter(cx);
            }
        });
        let shown = (0..items.len()).collect();
        Picker {
            input,
            items,
            shown,
            selected: 0,
            empty: empty.to_owned().into(),
            address: None,
            _changes: changes,
        }
    }

    /// A field for an address, which reports what is typed instead of choosing among its items.
    pub fn for_address(title: &str, hint: &str, cx: &mut Context<Self>) -> Self {
        let address = Some((title.to_owned().into(), hint.to_owned().into()));
        Picker { address, ..Picker::new("Type an address", "", vec![], cx) }
    }

    /// Shows the items that fit the address.
    pub fn show(&mut self, items: Vec<PickerItem>, empty: &str, cx: &mut Context<Self>) {
        self.shown = (0..items.len()).collect();
        self.items = items;
        self.empty = empty.to_owned().into();
        self.selected = 0;
        cx.notify();
    }

    /// Fills in a text to change, with a part of it selected.
    pub fn fill(&mut self, text: &str, selected: Range<usize>, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_text(text, cx);
            input.update(cx, |e| {
                e.select(vec![Selection::new(selected.start, selected.end)]);
                vec![]
            });
        });
    }

    /// Supplies items that took time to collect.
    pub fn set_items(&mut self, items: Vec<PickerItem>, empty: &str, cx: &mut Context<Self>) {
        self.items = items;
        self.empty = empty.to_owned().into();
        self.filter(cx);
    }

    /// What was typed.
    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).text()
    }

    /// What is shown when there is nothing on offer.
    pub fn empty(&self) -> &str {
        &self.empty
    }

    /// The labels on offer, best first.
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.shown.iter().map(|i| self.items[*i].label.as_ref())
    }

    /// Starts with this item instead of the first.
    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.shown.len().saturating_sub(1));
    }

    fn report(&self, cx: &mut Context<Self>) {
        if let Some(index) = self.shown.get(self.selected) {
            cx.emit(PickerEvent::Selected(*index));
        }
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let wanted = self.input.read(cx).text();
        if self.address.is_some() {
            return cx.emit(PickerEvent::Typed(wanted));
        }
        let scored =
            self.items.iter().enumerate().filter_map(|(i, item)| Some((score(&item.label, &wanted)?, i)));
        let mut scored: Vec<_> = scored.collect();
        scored.sort();
        self.shown = scored.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
        self.report(cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, wrap: bool, cx: &mut Context<Self>) {
        let count = self.shown.len() as isize;
        if count > 0 {
            let to = self.selected as isize + by;
            self.selected = if wrap { to.rem_euclid(count) } else { to.clamp(0, count - 1) } as usize;
            self.report(cx);
            cx.notify();
        }
    }

    fn edit(&mut self, cx: &mut Context<Self>) {
        let index = self.shown.get(self.selected).filter(|index| self.items[**index].is_editable);
        if let Some(index) = index {
            cx.emit(PickerEvent::Edited(*index));
        }
    }

    fn complete(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.shown.get(self.selected).filter(|_| self.address.is_some()) {
            cx.emit(PickerEvent::Completed(*index));
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text();
        cx.emit(PickerEvent::Confirmed(self.shown.get(self.selected).copied(), text));
    }
}

/// How well a label matches, smaller being better. All characters must occur in order.
fn score(label: &str, wanted: &str) -> Option<(usize, usize, usize)> {
    let label = label.to_lowercase();
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return Some((0, 0, 0));
    }
    if let Some(at) = label.find(&wanted) {
        // Prefer matches at the start of a word or in the file name.
        let starts = at == 0 || !label[..at].ends_with(char::is_alphanumeric);
        let from_end = label.len() - at;
        return Some((!starts as usize, from_end, label.len()));
    }
    let mut rest = label.char_indices();
    let mut gaps = 0;
    let mut last = None;
    for c in wanted.chars().filter(|c| !c.is_whitespace()) {
        let at = rest.find(|(_, l)| *l == c)?.0;
        gaps += last.map_or(0, |last| at - last - 1);
        last = Some(at);
    }
    Some((2, gaps, label.len()))
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = self.selected.saturating_sub(ROWS - 1);
        let rows = self.shown.iter().enumerate().skip(first).take(ROWS).map(|(at, i)| {
            let item = &self.items[*i];
            let edit = item.is_editable.then(|| {
                let keys = if cfg!(target_os = "macos") { "⌘E" } else { "Ctrl+E" };
                div()
                    .id(("edit", at))
                    .px_1()
                    .rounded_sm()
                    .text_color(theme::accent())
                    .hover(|button| button.bg(theme::hover_strong()))
                    .child(if at == self.selected { format!("Edit  {keys}") } else { "Edit".to_owned() })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.selected = at;
                        this.edit(cx);
                    }))
            });
            div()
                .id(at)
                .flex()
                .justify_between()
                .gap_4()
                .px_2()
                .py(px(5.))
                .rounded_md()
                .cursor_pointer()
                .when(at == self.selected, |row| row.bg(theme::selection()))
                .hover(|row| row.bg(theme::hover()))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .children(item.icon.map(|(i, color)| icons::icon(i, theme::scaled(16.), color)))
                        .child(
                            div().min_w_0().overflow_hidden().whitespace_nowrap().child(item.label.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap_3()
                        .child(div().text_color(theme::muted()).child(item.detail.clone()))
                        .children(edit),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = at;
                    this.confirm(cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        let (title, hint) = self.address.clone().unzip();
        div()
            .key_context("Picker")
            .occlude()
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, true, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, true, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.step(ROWS as isize, false, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.step(-(ROWS as isize), false, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|this, _: &Complete, _, cx| this.complete(cx)))
            .on_action(cx.listener(|this, _: &Edit, _, cx| this.edit(cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(PickerEvent::Dismissed)))
            .w(px(640.))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .rounded_lg()
            .shadow_lg()
            .children(title.map(|text| div().px_2().child(text)))
            .child(field(&self.input))
            .when(rows.is_empty() && !self.empty.is_empty(), |list| {
                list.child(div().px_2().text_color(theme::muted()).child(self.empty.clone()))
            })
            .children(rows)
            .children(hint.map(|text| div().px_2().pt_1().text_color(theme::muted()).child(text)))
    }
}

/// Draws the frame around a one-line input.
pub fn field(input: &Entity<EditorView>) -> gpui::Div {
    div()
        .h(theme::scaled(32.))
        .px(px(4.))
        .py(theme::scaled(4.))
        .bg(theme::input())
        .border_1()
        .border_color(theme::border())
        .rounded_md()
        .overflow_hidden()
        .child(input.clone())
}

/// Moves the cursor of an input to its end.
pub fn to_end(input: &Entity<EditorView>, cx: &mut App) {
    input.update(cx, |input, cx| {
        input.update(cx, |e| {
            e.go(Motion::DocumentEnd, false);
            vec![]
        })
    });
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn better_matches_come_first() {
        let order = |wanted: &str, labels: &[&'static str]| {
            let mut found: Vec<_> = labels.iter().filter_map(|l| Some((score(l, wanted)?, *l))).collect();
            found.sort();
            found.into_iter().map(|(_, l)| l).collect::<Vec<_>>()
        };
        assert_eq!(order("line", &["Outline", "Select Line", "File"]), ["Select Line", "Outline"]);
        assert_eq!(order("gtl", &["Go to Line…", "Toggle"]), ["Go to Line…"]);
        assert_eq!(order("main", &["main/lib.rs", "src/main.rs"]), ["src/main.rs", "main/lib.rs"]);
        assert_eq!(order("", &["b", "a"]).len(), 2);
    }
}
