//! How the fields of a form look: cards, choices, sliders, switches and words.

use extension::form::{Card, Control, Field, Ink, Range};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, MouseDownEvent, Rgba, SharedString, canvas,
    div, prelude::*, px, relative,
};

use super::{
    FormView,
    drawing::{SMALL, color, picture},
    numbers::{number, place, usual, written},
};
use crate::{picker, theme};

/// The most letters that choices may have together to be in one row.
const ONE_ROW: usize = 32;

/// The name of a choice, and what explains it, which is in brackets.
pub(super) fn parts(name: &str) -> (&str, Option<&str>) {
    let split = name.strip_suffix(')').and_then(|name| name.split_once(" ("));
    split.map_or((name, None), |(name, why)| (name, Some(why)))
}

/// The color of what is chosen, behind words.
fn chosen_back() -> Rgba {
    Rgba { a: 0.14, ..theme::accent() }
}

fn outline() -> Rgba {
    Rgba { a: 0.35, ..theme::muted() }
}

impl FormView {
    /// Something that sets a field to a value when it is clicked.
    fn option(&self, id: &str, value: &str, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (id, value) = (id.to_owned(), value.to_owned());
        div().id(SharedString::from(format!("{id}-{value}"))).cursor_pointer().on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                window.focus(&this.focus, cx);
                this.input = None;
                this.set(&id, value.clone(), false, cx);
            },
        ))
    }

    fn render_cards(&self, id: &str, cards: &[Card], now: &str, cx: &mut Context<Self>) -> AnyElement {
        let cards = cards.iter().map(|card| {
            let is_on = card.value == now;
            let image = div().flex_none().w(theme::scaled(56.)).h(theme::scaled(32.));
            let hint = div().text_size(theme::scaled(SMALL)).text_color(theme::muted());
            let name = div().font_weight(FontWeight::MEDIUM).child(card.name.clone());
            let words = div().flex_1().min_w_0().child(name).child(hint.child(card.hint.clone()));
            self.option(id, &card.value, cx)
                .p_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(if is_on { theme::accent() } else { outline() })
                .when(is_on, |d| d.bg(chosen_back()))
                .when(!is_on, |d| d.hover(|d| d.bg(theme::hover_strong())))
                .child(image.child(picture(card.picture.clone())))
                .child(words)
        });
        // Without the explanations beside them, there is room for more in a row.
        let has_room = self.hides_details && self.width >= theme::scaled(super::NARROW);
        div().pt_1().grid().grid_cols(if has_room { 4 } else { 2 }).gap_2().children(cards).into_any_element()
    }

    /// Short choices are in one row. Those that need an explanation are below each other.
    fn render_choice(
        &self,
        id: &str,
        options: &[(String, String)],
        now: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if options.iter().any(|(_, name)| parts(name).1.is_some()) {
            let rows = options.iter().map(|(value, name)| {
                let is_on = value == now;
                let (name, why) = parts(name);
                let ring = div().flex_none().size(px(14.)).p(px(3.)).rounded_full().border_1();
                let ring = ring.border_color(if is_on { theme::accent() } else { theme::muted() });
                let dot = div().size_full().rounded_full().bg(theme::accent());
                let why = why.map(|why| div().text_color(theme::muted()).child(why.to_owned()));
                self.option(id, value, cx)
                    .px_2()
                    .py(px(2.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_md()
                    .when(is_on, |d| d.bg(chosen_back()))
                    .when(!is_on, |d| d.hover(|d| d.bg(theme::hover_strong())))
                    .child(ring.children(is_on.then_some(dot)))
                    .child(div().flex_none().child(name.to_owned()))
                    .children(why)
            });
            return div().flex().flex_col().children(rows).into_any_element();
        }
        let letters: usize = options.iter().map(|(_, name)| name.chars().count()).sum();
        let is_row = letters <= ONE_ROW;
        let last = options.len() - 1;
        let options = options.iter().enumerate().map(|(index, (value, name))| {
            let is_on = value == now;
            self.option(id, value, cx)
                .px_2()
                .py(px(2.))
                .when(is_row, |d| d.flex_auto().text_center())
                .when(is_row && index == 0, |d| d.rounded_l_md())
                .when(is_row && index == last, |d| d.rounded_r_md())
                .when(is_row && index > 0, |d| d.border_l_1().border_color(outline()))
                .when(!is_row, |d| d.rounded_md().border_1().border_color(outline()))
                .when(is_on, |d| d.bg(theme::button()).text_color(theme::button_text()))
                .when(!is_on, |d| d.hover(|d| d.bg(theme::hover_strong())))
                .child(name.clone())
        });
        let row = div().flex().children(options);
        match is_row {
            true => row.rounded_md().border_1().border_color(outline()).overflow_hidden(),
            false => row.flex_wrap().gap_1(),
        }
        .into_any_element()
    }

    fn render_switch(&self, id: &str, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let knob = div().size(px(12.)).rounded_full().bg(theme::button_text());
        let track = div().w(px(30.)).h(px(16.)).p(px(2.)).rounded_full().flex();
        let track = match on {
            true => track.bg(theme::button()).justify_end().child(knob),
            false => track.bg(theme::muted()).child(knob),
        };
        let id = id.to_owned();
        let switch = track.id(SharedString::from(format!("switch-{id}"))).cursor_pointer();
        let switch = switch.on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.start_typing(&id, window, cx);
        }));
        switch.into_any_element()
    }

    /// One step to the left or right, for those who want an exact value.
    fn render_step(&self, id: &str, by: isize, cx: &mut Context<Self>) -> AnyElement {
        let (name, sign) = if by < 0 { ("less", "‹") } else { ("more", "›") };
        let id = id.to_owned();
        let button = div().id(SharedString::from(format!("{name}-{id}"))).flex_none().px(px(6.)).rounded_sm();
        let button = button.cursor_pointer().text_color(theme::muted());
        let button = button.hover(|d| d.bg(theme::hover_strong()).text_color(theme::text())).child(sign);
        let button = button.on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            window.focus(&this.focus, cx);
            this.input = None;
            this.adjust(&id, by, cx);
        }));
        button.into_any_element()
    }

    fn render_slider(&self, field: &Field, range: &Range, cx: &mut Context<Self>) -> AnyElement {
        let held = self.held.as_ref().filter(|(id, _)| *id == field.id);
        let value = number(held.map_or(&field.value, |(_, value)| value));
        let good = range.good.map(|(low, high)| {
            let (low, high) = (place(range, low), place(range, high));
            let (left, right) = (low.min(high), low.max(high));
            let good = div().absolute().h_full().left(relative(left)).w(relative((right - left).max(0.02)));
            good.rounded_sm().bg(color(Ink::Good))
        });
        let knob = value.map(|value| {
            let knob = div().absolute().size(px(14.)).top(px(-4.)).left(px(-7.)).rounded_full();
            let knob = knob.bg(theme::text()).border_2().border_color(theme::accent());
            div().absolute().left(relative(place(range, value))).child(knob)
        });
        let (view, slider) = (cx.entity(), field.id.clone());
        let measure = canvas(
            move |bounds, _, cx| {
                view.update(cx, |view, _| {
                    view.sliders.retain(|(id, _)| *id != slider);
                    view.sliders.push((slider.clone(), bounds));
                });
            },
            |_, _, _, _| {},
        );
        let line = div().relative().w_full().h(px(6.)).rounded_sm().bg(outline());
        let line = line.children(good).child(measure.absolute().size_full()).children(knob);
        let id = field.id.clone();
        let slider = div()
            .id(SharedString::from(format!("slider-{id}")))
            .flex_1()
            .min_w_0()
            .h(theme::scaled(22.))
            .px(px(8.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(line)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.slide(&id, event.position.x, cx);
                }),
            );
        let (less, more) = (self.render_step(&field.id, -1, cx), self.render_step(&field.id, 1, cx));
        let slider = div().flex().items_center().child(less).child(slider).child(more);
        let ends = range.ends.clone().unwrap_or_else(|| (written(range.from), written(range.to)));
        let usual = usual(range).map(|usual| {
            let dot = div().flex_none().size(px(7.)).rounded_full().bg(color(Ink::Good));
            div().flex().items_center().gap_1().child(dot).child(format!("usual {usual}"))
        });
        let ends = div()
            .px(px(26.))
            .flex()
            .justify_between()
            .gap_2()
            .text_size(theme::scaled(SMALL))
            .text_color(theme::muted())
            .child(ends.0)
            .children(usual)
            .child(ends.1);
        div().w_full().child(slider).child(ends).into_any_element()
    }

    /// The value as a text that can be changed.
    fn render_typed(&self, field: &Field, unit: &str, value: &str, cx: &mut Context<Self>) -> AnyElement {
        if let Some((_, input)) = self.input.as_ref().filter(|(typed, _)| *typed == field.id) {
            let input = div().key_context("FormInput").child(picker::field(input).w(theme::scaled(150.)));
            return input.into_any_element();
        }
        let id = field.id.clone();
        let shown = if value.is_empty() { "…" } else { value };
        let unit = (!unit.is_empty()).then(|| div().text_color(theme::muted()).child(unit.to_owned()));
        div()
            .id(SharedString::from(format!("value-{id}")))
            .px_2()
            .flex()
            .gap_1()
            .rounded_sm()
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .cursor_text()
            .hover(|d| d.border_color(theme::accent()))
            .when(!field.is_set, |d| d.text_color(theme::muted()))
            .child(shown.to_owned())
            .children(unit)
            .on_click(cx.listener(move |this, _, window, cx| this.start_typing(&id, window, cx)))
            .into_any_element()
    }

    pub(super) fn render_field(&self, field: &Field, cx: &mut Context<Self>) -> AnyElement {
        let id = field.id.clone();
        let is_chosen = self.chosen == field.id;
        let held = self.held.as_ref().filter(|(held, _)| *held == field.id);
        let value = held.map_or(&field.value, |(_, value)| value);
        let (right, below) = match &field.control {
            Control::Switch => (Some(self.render_switch(&id, value == "on", cx)), None),
            Control::Number(range) => (
                Some(self.render_typed(field, &range.unit, value, cx)),
                Some(self.render_slider(field, range, cx)),
            ),
            Control::Words => (Some(self.render_typed(field, "", value, cx)), None),
            Control::Choice(options) => (None, Some(self.render_choice(&id, options, value, cx))),
            Control::Cards(cards) => (None, Some(self.render_cards(&id, cards, value, cx))),
        };
        let tag = (!field.tag.is_empty()).then(|| {
            let tag = div().flex_none().font(theme::code_font()).text_size(theme::scaled(SMALL));
            tag.text_color(theme::muted()).child(field.tag.clone())
        });
        let name = div().flex_none().font_weight(FontWeight::MEDIUM).child(field.name.clone());
        let row = div().flex().flex_wrap().items_center().gap_x_2().child(name).children(tag);
        let row = row.child(div().flex_1()).children(right);
        let hint = (!field.hint.is_empty()).then(|| {
            let hint = div().text_size(theme::scaled(SMALL)).text_color(theme::muted());
            hint.child(field.hint.clone())
        });
        let problem = (!field.problem.is_empty())
            .then(|| div().text_color(color(Ink::Careful)).child(format!("⚠ {}", field.problem)));
        div()
            .id(SharedString::from(format!("field-{id}")))
            .flex_none()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(if is_chosen { theme::accent() } else { gpui::transparent_black().into() })
            .when(is_chosen, |d| d.bg(theme::hover()))
            .when(!is_chosen, |d| d.hover(|d| d.bg(theme::hover())))
            .child(row)
            .children(hint)
            .children(below)
            .children(problem)
            .children(self.render_better(field, "better", cx).map(|better| div().flex().child(better)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.input.as_ref().is_none_or(|(typed, _)| *typed != id) {
                    this.input = None;
                    window.focus(&this.focus, cx);
                }
                this.choose(&id, cx);
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_brackets_explains_a_choice() {
        assert_eq!(parts("Gaussian (always safe)"), ("Gaussian", Some("always safe")));
        assert_eq!(parts("Normal"), ("Normal", None));
        assert_eq!(parts("d3 (own) file"), ("d3 (own) file", None));
    }
}
