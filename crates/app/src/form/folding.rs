//! Which groups are open, and the list of what has to be checked above them.

use extension::form::{Control, Field, Form, Group};
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*};

use super::FormView;
use crate::{form::drawing::color, theme};

/// What is below each other on the left.
pub(super) enum Row<'a> {
    Checks,
    Group(&'a Group),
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
            // What is in brackets explains it.
            name.split(" (").next().unwrap_or(name).to_owned()
        }
        Control::Number(range) if !range.unit.is_empty() => format!("{value} {}", range.unit),
        Control::Number(_) | Control::Words => value.clone(),
    };
    Some(if label.chars().count() > MOST { "Use what fits".into() } else { format!("Use {label}") })
}

fn problems(form: &Form) -> impl Iterator<Item = &Field> {
    form.groups.iter().flat_map(|group| &group.fields).filter(|field| !field.problem.is_empty())
}

impl FormView {
    pub fn is_open(&self, group: &Group) -> bool {
        self.folds.get(&group.name).copied().unwrap_or(!group.is_folded)
    }

    pub(super) fn rows(&self) -> Vec<Row<'_>> {
        let groups = self.form.groups.iter().flat_map(|group| {
            let fields = group.fields.iter().filter(|_| self.is_open(group)).map(Row::Field);
            std::iter::once(Row::Group(group)).chain(fields)
        });
        std::iter::once(Row::Checks).chain(groups).collect()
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

    /// The button for all groups, if there are any that fold.
    pub(super) fn render_fold_all(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.form.groups.iter().any(|group| group.is_folded).then(|| {
            let label = if self.are_all_open() { "Show fewer settings" } else { "Show all settings" };
            let button = div().id("fold-all").flex_none().cursor_pointer().text_color(theme::accent());
            button.child(label).on_click(cx.listener(|this, _, _, cx| this.fold_all(cx))).into_any_element()
        })
    }

    pub(super) fn render_group(&self, group: &Group, cx: &mut Context<Self>) -> AnyElement {
        let is_open = self.is_open(group);
        let count = group.fields.iter().filter(|field| !field.problem.is_empty()).count();
        let warning = (!is_open && count > 0).then(|| {
            div().flex_none().text_color(color(extension::form::Ink::Careful)).child(format!("⚠ {count}"))
        });
        let summary = (!is_open && !group.summary.is_empty())
            .then(|| div().text_color(theme::muted()).child(group.summary.clone()));
        let name = div().flex_none().text_color(theme::accent()).font_weight(FontWeight::BOLD);
        let name = name.child(format!("{} {}", if is_open { "▾" } else { "▸" }, group.name));
        let row = div().flex().flex_wrap().items_center().gap_x_2().child(name).children(warning);
        let key = group.name.clone();
        div()
            .id(SharedString::from(format!("group-{key}")))
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|d| d.bg(theme::hover()))
            .child(row.children(summary))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.folds.insert(key.clone(), !is_open);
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
        let (ink, text) = match rows.len() {
            0 => (extension::form::Ink::Good, "✓ No problems found".to_owned()),
            1 => (extension::form::Ink::Careful, "⚠ 1 thing to check".to_owned()),
            count => (extension::form::Ink::Careful, format!("⚠ {count} things to check")),
        };
        let head = div().px_2().font_weight(FontWeight::BOLD).text_color(color(ink)).child(text);
        let has_some = !rows.is_empty();
        let list = div().id("checks").flex().flex_col().flex_none().gap_1().child(head).children(rows);
        list.when(has_some, |d| {
            d.py_1().rounded_md().border_1().border_color(color(extension::form::Ink::Careful))
        })
        .into_any_element()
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
