//! Which groups and fields are shown, and the list of what has to be checked above them.

use extension::form::{Control, Field, Form, Group, Ink};
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*};

use super::{
    FormView, Wish,
    controls::parts,
    drawing::{SMALL, color},
};
use crate::theme;

/// What is below each other on the left.
pub(super) enum Row<'a> {
    Checks,
    Group(&'a Group),
    /// Above the groups that few people need to change.
    More,
    Nothing,
    Field(&'a Field),
}

/// What a click on the better value of a field says that it does.
pub(super) fn better(field: &Field) -> Option<String> {
    const MOST: usize = 28;
    let value = field.suggested.as_ref()?;
    let label = match &field.control {
        Control::Switch => return Some(if value == "on" { "Turn on" } else { "Turn off" }.into()),
        Control::Choice(options) => {
            let name = options.iter().find(|(option, _)| option == value).map_or(value, |(_, name)| name);
            parts(name).0.to_owned()
        }
        Control::Cards(cards) => {
            cards.iter().find(|card| card.value == *value).map_or(value, |card| &card.name).clone()
        }
        Control::Number(range) if !range.unit.is_empty() => format!("{value} {}", range.unit),
        Control::Number(_) | Control::Words => value.clone(),
    };
    Some(if label.chars().count() > MOST { "Use what fits".into() } else { format!("Use {label}") })
}

fn head(group: &Group) -> Option<Row<'_>> {
    (!group.name.is_empty()).then_some(Row::Group(group))
}

fn problems(form: &Form) -> impl Iterator<Item = &Field> {
    form.groups.iter().flat_map(|group| &group.fields).filter(|field| !field.problem.is_empty())
}

impl FormView {
    pub fn is_open(&self, group: &Group) -> bool {
        self.folds.get(&group.name).copied().unwrap_or(!group.is_folded)
    }

    pub(super) fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = vec![];
        let is_search = !self.sought.is_empty();
        if self.count_problems() > 0 && !self.hides_checks && !is_search {
            rows.push(Row::Checks);
        }
        let mut has_more = false;
        for group in &self.form.groups {
            if is_search {
                let mut fields = group.fields.iter().filter(|f| self.is_sought(f, &group.name)).peekable();
                if fields.peek().is_some() {
                    rows.extend(head(group));
                    rows.extend(fields.map(Row::Field));
                }
                continue;
            }
            if group.is_folded && !has_more {
                has_more = true;
                rows.push(Row::More);
            }
            rows.extend(head(group));
            rows.extend(group.fields.iter().filter(|_| self.is_open(group)).map(Row::Field));
        }
        if is_search && rows.is_empty() {
            rows.push(Row::Nothing);
        }
        rows
    }

    pub(super) fn count_problems(&self) -> usize {
        self.form.notes.iter().filter(|note| note.is_problem).count() + problems(&self.form).count()
    }

    /// Solves all problems that have a solution. Each waits for the one before, which may solve it too.
    pub fn mend_all(&mut self, cx: &mut Context<Self>) {
        self.mending = Some(vec![]);
        self.input = None;
        self.mend_next();
        self.go_on(cx);
        cx.notify();
    }

    /// Wishes for the next solution. Nothing is tried twice, so there is an end.
    pub(super) fn mend_next(&mut self) {
        let Some(tried) = &mut self.mending else { return };
        let solution = |field: &Field| Some((field.id.clone(), field.suggested.clone()?));
        let next = problems(&self.form).filter_map(solution).find(|next| !tried.contains(next));
        match next {
            Some(next) => {
                tried.push(next.clone());
                self.wishes.push(Wish { set: Some(next), is_draft: false });
            }
            None => self.mending = None,
        }
    }

    /// Opens the group of a field.
    pub(super) fn unfold(&mut self, id: &str) {
        let has_it = |group: &&Group| group.fields.iter().any(|field| field.id == id);
        if let Some(group) = self.form.groups.iter().find(has_it).filter(|group| !self.is_open(group)) {
            self.folds.insert(group.name.clone(), true);
        }
    }

    /// Opens all groups, or folds those that were folded at first.
    fn fold_all(&mut self, cx: &mut Context<Self>) {
        let opens = !self.are_all_open();
        self.folds.clear();
        if opens {
            self.folds.extend(self.form.groups.iter().map(|group| (group.name.clone(), true)));
        }
        cx.notify();
    }

    fn are_all_open(&self) -> bool {
        self.form.groups.iter().all(|group| self.is_open(group))
    }

    /// Says that the groups below are for those who want more, and opens all of them.
    pub(super) fn render_more(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = if self.are_all_open() { "Show fewer settings" } else { "Show all settings" };
        let button = div().id("fold-all").flex_none().cursor_pointer().text_color(theme::accent());
        let button = button.child(label).on_click(cx.listener(|this, _, _, cx| this.fold_all(cx)));
        let hint = div().text_size(theme::scaled(SMALL)).text_color(theme::muted());
        let words = div().flex_1().child(div().font_weight(FontWeight::BOLD).child("More settings"));
        let words = words.child(hint.child("Few people need to change these"));
        let row = div().flex_none().mt_3().px_2().pt_3().flex().items_center().gap_2();
        row.border_t_1().border_color(theme::border()).child(words).child(button).into_any_element()
    }

    pub(super) fn render_nothing(&self) -> AnyElement {
        div().p_2().text_color(theme::muted()).child("No setting has these words").into_any_element()
    }

    pub(super) fn render_group(&self, group: &Group, cx: &mut Context<Self>) -> AnyElement {
        let is_search = !self.sought.is_empty();
        let is_open = self.is_open(group) || is_search;
        let count = group.fields.iter().filter(|field| !field.problem.is_empty()).count();
        let warning = (!is_open && count > 0)
            .then(|| div().flex_none().text_color(color(Ink::Careful)).child(format!("⚠ {count}")));
        let summary = div().flex_1().min_w_0().truncate().text_right().text_color(theme::muted());
        let summary = summary.children((!is_open).then(|| group.summary.clone()));
        let name = div().flex_none().font_weight(FontWeight::BOLD).child(group.name.clone());
        let sign = div().flex_none().text_color(theme::muted()).child(if is_open { "▾" } else { "▸" });
        let key = group.name.clone();
        div()
            .id(SharedString::from(format!("group-{key}")))
            .flex_none()
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(if is_open { gpui::transparent_black().into() } else { theme::border() })
            .cursor_pointer()
            .hover(|d| d.bg(theme::hover()))
            .child(sign)
            .child(name)
            .children(warning)
            .child(summary)
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                if this.sought.is_empty() {
                    this.folds.insert(key.clone(), !is_open);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// A click on this takes the better value of a field.
    pub(super) fn render_better(
        &self,
        field: &Field,
        place: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (label, value) = (better(field)?, field.suggested.clone()?);
        let id = field.id.clone();
        let button = div()
            .id(SharedString::from(format!("{place}-{id}")))
            .flex_none()
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(theme::accent())
            .text_color(theme::accent())
            .cursor_pointer()
            .hover(|d| d.bg(theme::hover_strong()))
            .child(label);
        let button = button.on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            window.focus(&this.focus, cx);
            this.input = None;
            this.set(&id, value.clone(), false, cx);
        }));
        Some(button.into_any_element())
    }

    /// Everything that is wrong, each with a way to it and, if there is one, a way out.
    pub(super) fn render_checks(&self, cx: &mut Context<Self>) -> AnyElement {
        let notes = self.form.notes.iter().filter(|note| note.is_problem);
        let mut rows: Vec<AnyElement> =
            notes.map(|note| div().px_2().child(note.text.clone()).into_any_element()).collect();
        // One has its own button.
        let count = problems(&self.form).filter(|field| field.suggested.is_some()).count();
        if count > 1 {
            let button = div().id("fix-all").px_2().rounded_md().cursor_pointer();
            let button = button.bg(theme::button()).text_color(theme::button_text());
            let button = button.child(format!("Fix all {count}"));
            let button = button.on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.mend_all(cx);
            }));
            rows.push(div().px_2().flex().child(button).into_any_element());
        }
        for field in problems(&self.form) {
            let id = field.id.clone();
            let name = div().font_weight(FontWeight::MEDIUM).child(field.name.clone());
            let row = div()
                .id(SharedString::from(format!("check-{id}")))
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(theme::hover()))
                .flex()
                .flex_col()
                .items_start()
                .child(name)
                .child(div().text_color(theme::muted()).child(field.problem.clone()))
                .children(self.render_better(field, "fix", cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.choose(&id, cx);
                    this.show_field(&id);
                }));
            rows.push(row.into_any_element());
        }
        let list = div().id("checks").flex().flex_col().flex_none().gap_1().children(rows);
        list.py_2().rounded_md().border_1().border_color(color(Ink::Careful)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use extension::form::Range;

    use super::*;

    #[test]
    fn a_better_value_is_named_as_in_the_form() {
        let field = |control, suggested: &str| Field {
            id: "a".into(),
            name: "A".into(),
            tag: String::new(),
            hint: String::new(),
            control,
            value: "x".into(),
            is_set: true,
            problem: String::new(),
            suggested: Some(suggested.into()),
        };
        let energy = Range { unit: "eV".into(), ..Default::default() };
        let ways = vec![("0".to_owned(), "Gaussian (always safe)".to_owned())];
        let long = "5 -5 5 -5 5 -5 5 -5 5 -5 5 -5 5 -5";
        for (control, value, label) in [
            (Control::Number(energy), "520", "Use 520 eV"),
            (Control::Choice(ways), "0", "Use Gaussian"),
            (Control::Switch, "on", "Turn on"),
            (Control::Words, long, "Use what fits"),
        ] {
            assert_eq!(better(&field(control, value)).as_deref(), Some(label));
        }
    }
}
