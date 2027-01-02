//! What is above the fields of a form: what it is for, how good it gets, what is wrong, and the search.

use extension::form::{Control, Field, Ink};
use gpui::{AnyElement, Context, Focusable, FontWeight, IntoElement, Window, div, prelude::*, px, relative};

use super::{
    Find, FormView,
    drawing::{SMALL, color},
};
use crate::{picker, theme};

/// Whether a field has all these words, which are in small letters.
fn fits(field: &Field, group: &str, words: &str) -> bool {
    let mut text = [group, &field.name, &field.tag, &field.hint].join(" ");
    match &field.control {
        Control::Choice(all) => all.iter().for_each(|(_, name)| text.extend([" ", name])),
        Control::Cards(all) => all.iter().for_each(|card| text.extend([" ", &card.name])),
        Control::Switch | Control::Number(_) | Control::Words => {}
    }
    let text = text.to_lowercase();
    words.split_whitespace().all(|word| text.contains(word))
}

impl FormView {
    pub(super) fn is_sought(&self, field: &Field, group: &str) -> bool {
        fits(field, group, &self.sought)
    }

    /// Shows only the fields with what was typed.
    pub(super) fn seek(&mut self, cx: &mut Context<Self>) {
        self.sought = self.search.read(cx).text().trim().to_lowercase();
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    pub(super) fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.input = None;
        window.focus(&self.search.focus_handle(cx), cx);
        cx.notify();
    }

    /// Shows all fields again.
    pub(super) fn end_search(&mut self, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.set_text("", cx));
        self.sought.clear();
        cx.notify();
    }

    fn render_status(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.count_problems();
        let (ink, text) = match count {
            0 => (Ink::Good, "✓ No problems".to_owned()),
            count => (Ink::Careful, format!("⚠ {count} to check")),
        };
        let color = color(ink);
        div()
            .id("status")
            .flex_none()
            .px_2()
            .rounded_full()
            .border_1()
            .border_color(color)
            .text_color(color)
            .child(text)
            .when(count > 0, |d| {
                d.cursor_pointer().hover(|d| d.bg(theme::hover_strong())).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.hides_checks = !this.hides_checks;
                        this.scroll.scroll_to_item(0);
                        cx.notify();
                    },
                ))
            })
            .into_any_element()
    }

    pub(super) fn render_head(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.form.groups.is_empty() {
            return None;
        }
        let small = || div().text_size(theme::scaled(SMALL)).text_color(theme::muted());
        let title = div().text_size(theme::scaled(17.)).font_weight(FontWeight::BOLD);
        let title = title.truncate().child(self.form.title.clone());
        let words =
            div().flex_1().min_w_0().child(title).child(small().truncate().child(self.form.about.clone()));
        let search = picker::field(&self.search).w(theme::scaled(150.)).flex_none();
        let search = div().key_context("FormInput").child(search);
        let row =
            div().flex().items_center().gap_3().child(words).child(search).child(self.render_status(cx));
        let summary = (!self.form.summary.is_empty()).then(|| div().child(self.form.summary.clone()));
        let label = if self.hides_details { "Show explanations" } else { "Hide explanations" };
        let button = div().id("explanations").flex_none().cursor_pointer().text_color(theme::accent());
        let button = button.text_size(theme::scaled(SMALL)).child(label);
        let button = button.on_click(cx.listener(|this, _, _, cx| {
            this.hides_details = !this.hides_details;
            cx.notify();
        }));
        let sentence = div().flex().items_end().gap_3();
        let sentence = sentence.child(div().flex_1().min_w_0().children(summary)).child(button);
        let meters = self.form.meters.iter().map(|meter| {
            let full = div().h_full().rounded_sm().bg(color(meter.color));
            let full = full.w(relative(meter.part.clamp(0., 1.)));
            let line = div().w_full().h(px(5.)).rounded_sm().bg(theme::border()).child(full);
            let name = div().flex_none().text_size(theme::scaled(SMALL)).child(meter.name.clone());
            let label = small().min_w_0().truncate().child(meter.label.clone());
            let words = div().flex().justify_between().gap_2().child(name).child(label);
            div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(words).child(line)
        });
        let meters = div().flex().gap_4().children(meters);
        let head = div().flex_none().px_4().py_2().flex().flex_col().gap_2();
        let head = head.bg(theme::panel()).border_b_1().border_color(theme::border());
        Some(head.child(row).child(sentence).child(meters).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_found_by_its_name_its_tag_and_its_choices() {
        let field = Field {
            id: "ISMEAR".into(),
            name: "Smearing method".into(),
            tag: "ISMEAR".into(),
            hint: "Depends on whether it is a metal".into(),
            control: Control::Choice(vec![("0".into(), "Gaussian (always safe)".into())]),
            value: "0".into(),
            is_set: true,
            problem: String::new(),
            suggested: None,
        };
        for words in ["", "ismear", "method smear", "gauss", "metal", "electrons"] {
            assert!(fits(&field, "Electrons", words), "{words}");
        }
        assert!(!fits(&field, "Electrons", "smearing cutoff"));
    }
}
