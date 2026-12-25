//! How fields, pictures and explanations look.

use extension::form::{Align, Control, Drawing, Field, Ink, Range, Shape};
use gpui::{
    AnyElement, App, Bounds, Context, FontWeight, IntoElement, MouseButton, MouseDownEvent, PathBuilder,
    Pixels, Rgba, SharedString, TextRun, Window, canvas, div, point, prelude::*, px, relative,
};

use super::{
    FormView,
    numbers::{number, place},
};
use crate::{picker, theme};

/// How wide a drawing is compared to its height, which are 100 and 56.
const SIZE: (f32, f32) = (100., 56.);

pub(super) fn color(ink: Ink) -> Rgba {
    match ink {
        Ink::Text => theme::text(),
        Ink::Faint => theme::muted(),
        Ink::Accent => theme::accent(),
        Ink::Good => gpui::rgb(0x3fa564),
        Ink::Careful => gpui::rgb(0xd9952c),
        Ink::Bad => theme::danger(),
        Ink::Rgb([red, green, blue]) => gpui::rgb(u32::from_be_bytes([0, red, green, blue])),
    }
}

impl FormView {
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
        let track = Rgba { a: 0.35, ..theme::muted() };
        let line = div().relative().w_full().h(px(6.)).rounded_sm().bg(track);
        let line = line.children(good).child(measure.absolute().size_full()).children(knob);
        let id = field.id.clone();
        div()
            .id(SharedString::from(format!("slider-{id}")))
            .w_full()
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
            )
            .into_any_element()
    }

    pub(super) fn render_field(&self, field: &Field, cx: &mut Context<Self>) -> AnyElement {
        let id = field.id.clone();
        let is_chosen = self.chosen == field.id;
        let held = self.held.as_ref().filter(|(held, _)| *held == field.id);
        let value = held.map_or(&field.value, |(_, value)| value).clone();
        let input = self.input.as_ref().filter(|(typed, _)| *typed == field.id).map(|(_, input)| {
            div().key_context("FormInput").child(picker::field(input).w(theme::scaled(150.)))
        });
        let typed = |unit: &str| match input {
            Some(input) => input.into_any_element(),
            None => {
                let id = id.clone();
                let shown = if value.is_empty() { "…".to_owned() } else { value.clone() };
                let shown = if unit.is_empty() { shown } else { format!("{shown} {unit}") };
                div()
                    .id(SharedString::from(format!("value-{id}")))
                    .px_2()
                    .rounded_sm()
                    .bg(theme::input())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_text()
                    .when(!field.is_set, |d| d.text_color(theme::muted()))
                    .child(shown)
                    .on_click(cx.listener(move |this, _, window, cx| this.start_typing(&id, window, cx)))
                    .into_any_element()
            }
        };
        let (right, below) = match &field.control {
            Control::Switch => {
                let on = value == "on";
                let knob = div().size(px(12.)).rounded_full().bg(theme::button_text());
                let track = div().w(px(30.)).h(px(16.)).p(px(2.)).rounded_full().flex();
                let track = match on {
                    true => track.bg(theme::button()).justify_end().child(knob),
                    false => track.bg(theme::muted()).child(knob),
                };
                let id = id.clone();
                let switch = track.id(SharedString::from(format!("switch-{id}"))).cursor_pointer().on_click(
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_typing(&id, window, cx);
                    }),
                );
                (Some(switch.into_any_element()), None)
            }
            Control::Number(range) => (Some(typed(&range.unit)), Some(self.render_slider(field, range, cx))),
            Control::Words => (Some(typed("")), None),
            Control::Choice(options) => {
                let options = options.iter().map(|(option, label)| {
                    let (id, option) = (id.clone(), option.clone());
                    let is_on = option == value;
                    div()
                        .id(SharedString::from(format!("{id}-{option}")))
                        .px_2()
                        .py(px(2.))
                        .rounded_md()
                        .border_1()
                        .border_color(if is_on {
                            theme::button()
                        } else {
                            Rgba { a: 0.35, ..theme::muted() }
                        })
                        .cursor_pointer()
                        .when(is_on, |d| d.bg(theme::button()).text_color(theme::button_text()))
                        .when(!is_on, |d| d.hover(|d| d.bg(theme::hover_strong())))
                        .child(label.clone())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            window.focus(&this.focus, cx);
                            this.set(&id, option.clone(), false, cx);
                        }))
                });
                (None, Some(div().flex().flex_wrap().gap_1().children(options).into_any_element()))
            }
        };
        let tag = (!field.tag.is_empty()).then(|| {
            let tag = div().flex_none().font(theme::code_font()).text_color(theme::muted());
            tag.child(field.tag.clone())
        });
        let name = div().flex_none().font_weight(FontWeight::MEDIUM).child(field.name.clone());
        let row = div().flex().flex_wrap().items_center().gap_x_2().child(name).children(tag);
        let row = row.child(div().flex_1()).children(right);
        let hint = (!field.hint.is_empty())
            .then(|| div().text_color(theme::muted()).child(field.hint.clone()).into_any_element());
        let problem = (!field.problem.is_empty()).then(|| {
            div().text_color(color(Ink::Careful)).child(format!("⚠ {}", field.problem)).into_any_element()
        });
        div()
            .id(SharedString::from(format!("field-{id}")))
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

    pub(super) fn render_details(&self) -> impl IntoElement + use<> {
        let details = &self.form.details;
        let picture = details.pictures.get(self.picture).cloned().map(|drawing| {
            let (width, height) = SIZE;
            let picture =
                canvas(|_, _, _| {}, move |bounds, _, window, cx| paint(&drawing, bounds, window, cx));
            let frame = div().w_full().rounded_md().border_1().border_color(theme::border());
            let frame = frame.bg(theme::background()).aspect_ratio(width / height);
            frame.child(picture.size_full())
        });
        let caption = (!details.caption.is_empty())
            .then(|| div().text_color(theme::muted()).text_center().child(details.caption.clone()));
        let meters = details.meters.iter().map(|meter| {
            let full =
                div().h_full().rounded_sm().bg(color(meter.color)).w(relative(meter.part.clamp(0., 1.)));
            let line = div().w_full().h(px(8.)).rounded_sm().bg(theme::border()).child(full);
            let label = div().text_color(theme::muted()).child(meter.label.clone());
            let words = div().flex().flex_wrap().justify_between().gap_x_2();
            div().flex().flex_col().child(words.child(meter.name.clone()).child(label)).child(line)
        });
        // The problems are above the fields.
        let notes = self.form.notes.iter().filter(|note| !note.is_problem);
        let notes = notes.map(|note| div().text_color(theme::muted()).child(note.text.clone()));
        let title = div().text_size(theme::scaled(18.)).font_weight(FontWeight::BOLD);
        div()
            .id("details")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .border_l_1()
            .border_color(theme::border())
            .child(title.child(details.title.clone()))
            .children(picture)
            .children(caption)
            .child(div().flex().flex_col().gap_1().children(meters))
            .children(details.paragraphs.iter().map(|text| div().child(text.clone())))
            .children(notes)
    }
}

fn paint(drawing: &Drawing, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let unit = (f32::from(bounds.size.width) / SIZE.0).min(f32::from(bounds.size.height) / SIZE.1);
    let left = (bounds.size.width - px(SIZE.0 * unit)) / 2.;
    let at = |[x, y]: [f32; 2]| bounds.origin + point(left + px(x * unit), px(y * unit));
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        for shape in &drawing.0 {
            match shape {
                Shape::Line { points, color: ink, width, dashed } if points.len() > 1 => {
                    let mut path = PathBuilder::stroke(px((width * unit).max(1.)));
                    if *dashed {
                        path = path.dash_array(&[px(1.5 * unit), px(1.2 * unit)]);
                    }
                    path.move_to(at(points[0]));
                    points[1..].iter().for_each(|p| path.line_to(at(*p)));
                    path.build().into_iter().for_each(|path| window.paint_path(path, color(*ink)));
                }
                Shape::Area { points, color: ink, opacity } if points.len() > 2 => {
                    let mut path = PathBuilder::fill();
                    path.move_to(at(points[0]));
                    points[1..].iter().for_each(|p| path.line_to(at(*p)));
                    path.close();
                    let color = Rgba { a: opacity.clamp(0., 1.), ..color(*ink) };
                    path.build().into_iter().for_each(|path| window.paint_path(path, color));
                }
                Shape::Dot { at: middle, radius, color: ink } => {
                    let radius = px((radius * unit).max(0.5));
                    let corner = at(*middle) - point(radius, radius);
                    let dot = Bounds::new(corner, gpui::size(radius * 2., radius * 2.));
                    window.paint_quad(gpui::fill(dot, color(*ink)).corner_radii(radius));
                }
                Shape::Words { at: place, text, color: ink, size, align } if !text.is_empty() => {
                    let run = TextRun {
                        len: text.len(),
                        font: window.text_style().font(),
                        color: color(*ink).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let size = px((size * unit).max(9.));
                    let line = window.text_system().shape_line(text.clone().into(), size, &[run], None);
                    let back = match align {
                        Align::Left => px(0.),
                        Align::Middle => line.width / 2.,
                        Align::Right => line.width,
                    };
                    let corner = at(*place) - point(back, size * 0.6);
                    let _ = line.paint(corner, size * 1.2, gpui::TextAlign::Left, None, window, cx);
                }
                _ => {}
            }
        }
    });
}
