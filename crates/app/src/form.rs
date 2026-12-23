//! Shows the form of an extension: its fields on the left, and what the chosen one does on the right.

use std::time::Duration;

use extension::form::{Align, Control, Drawing, Field, Fill, Form, Ink, Range, Shape};
use gpui::{
    AnyElement, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Render, Rgba, ScrollHandle,
    SharedString, Task, TextRun, Window, actions, canvas, div, point, prelude::*, px, relative,
};

use crate::{editor_view::EditorView, picker, theme};

actions!(form, [Next, Previous, More, Less, Type, Accept, Cancel]);

/// How wide a drawing is compared to its height, which are 100 and 56.
const SIZE: (f32, f32) = (100., 56.);

pub fn bind_keys(cx: &mut App) {
    for (keys, action) in [
        ("down", Box::new(Next) as Box<dyn gpui::Action>),
        ("up", Box::new(Previous)),
        ("tab", Box::new(Next)),
        ("shift-tab", Box::new(Previous)),
        ("right", Box::new(More)),
        ("left", Box::new(Less)),
        ("enter", Box::new(Type)),
        ("space", Box::new(Type)),
    ] {
        crate::bind(cx, keys, action, "Form");
    }
    crate::bind(cx, "enter", Box::new(Accept), "FormInput");
    crate::bind(cx, "escape", Box::new(Cancel), "FormInput");
}

/// Something was done. The texts of the files still have to be added.
pub struct FormEvent(pub Fill);

struct Wish {
    set: Option<(String, String)>,
    /// Whether the mouse still moves the slider.
    is_draft: bool,
}

pub struct FormView {
    form: Form,
    focus: FocusHandle,
    chosen: String,
    /// What the extension works on now, and what it should do after that.
    asked: Option<Wish>,
    wishes: Vec<Wish>,
    /// The field that is typed in.
    input: Option<(String, Entity<EditorView>)>,
    /// The field whose slider the mouse holds, and its last value.
    held: Option<(String, String)>,
    /// Where the slider of each field is.
    sliders: Vec<(String, Bounds<Pixels>)>,
    scroll: ScrollHandle,
    picture: usize,
    clock: Option<Task<()>>,
}

impl EventEmitter<FormEvent> for FormView {}

impl Focusable for FormView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A number as people write it.
fn written(value: f64) -> String {
    let size = value.abs();
    if value == 0. {
        "0".into()
    } else if size < 0.001 {
        // The same as `1E-06` in many inputs.
        let power = size.log10().floor() as i32;
        let first = value / 10f64.powi(power);
        format!("{}E-{:02}", (first * 100.).round() / 100., -power)
    } else {
        format!("{}", (value * 1e6).round() / 1e6)
    }
}

/// Where a value is on the slider, from 0 to 1.
fn place(range: &Range, value: f64) -> f32 {
    let at = |v: f64| if range.is_power { v.max(1e-300).log10() } else { v };
    (((at(value) - at(range.from)) / (at(range.to) - at(range.from))) as f32).clamp(0., 1.)
}

/// The value at a place on the slider, at one of its steps.
fn value_at(range: &Range, part: f32) -> f64 {
    let part = part.clamp(0., 1.) as f64;
    if range.is_power {
        let (from, to) = (range.from.log10(), range.to.log10());
        let at = from + (to - from) * part;
        10f64.powf((at / range.step).round() * range.step)
    } else {
        let at = range.from + (range.to - range.from) * part;
        let steps = ((at - range.from) / range.step).round();
        let (low, high) = (range.from.min(range.to), range.from.max(range.to));
        (range.from + steps * range.step).clamp(low, high)
    }
}

fn next_value(range: &Range, value: f64, by: f64) -> f64 {
    let by = by * (range.to - range.from).signum();
    let (low, high) = (range.from.min(range.to), range.from.max(range.to));
    let next = if range.is_power { value * 10f64.powf(range.step * by) } else { value + range.step * by };
    next.clamp(low, high)
}

pub fn number(text: &str) -> Option<f64> {
    text.trim().replace(['d', 'D'], "e").parse().ok().filter(|v: &f64| v.is_finite())
}

fn color(ink: Ink) -> Rgba {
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
    pub fn new(focus: FocusHandle, _: &mut Context<Self>) -> FormView {
        FormView {
            form: Form::default(),
            focus,
            chosen: String::new(),
            asked: None,
            wishes: vec![],
            input: None,
            held: None,
            sliders: vec![],
            scroll: ScrollHandle::new(),
            picture: 0,
            clock: None,
        }
    }

    /// What is on screen.
    pub fn form(&self) -> &Form {
        &self.form
    }

    /// The left end, the right end and the middle height of a slider in the window.
    pub fn slider(&self, id: &str) -> Option<(f32, f32, f32)> {
        let (_, bounds) = self.sliders.iter().find(|(slider, _)| slider == id)?;
        Some((bounds.left().into(), bounds.right().into(), bounds.center().y.into()))
    }

    /// Whether the extension has answered everything.
    pub fn is_ready(&self) -> bool {
        self.asked.is_none() && !self.form.groups.is_empty()
    }

    fn field(&self, id: &str) -> Option<&Field> {
        self.form.groups.iter().flat_map(|group| &group.fields).find(|field| field.id == id)
    }

    /// Asks for the form as it is now, after a text was changed or the extension was started.
    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        self.wish(Wish { set: None, is_draft: false }, cx);
    }

    /// Asks again although the answer to the last question will never come.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.asked = None;
        self.wishes.clear();
        self.ask_again(cx);
    }

    fn wish(&mut self, wish: Wish, cx: &mut Context<Self>) {
        let name = |wish: &Wish| wish.set.as_ref().map(|(field, _)| field.clone());
        // Only the last place of a slider matters, and one look at the texts is enough.
        self.wishes.retain(|old| name(old) != name(&wish) || !(old.is_draft || old.set.is_none()));
        self.wishes.push(wish);
        self.go_on(cx);
    }

    /// Asks the next question, if the one before was answered.
    pub fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.asked.is_none() && !self.wishes.is_empty() {
            let wish = self.wishes.remove(0);
            cx.emit(FormEvent(Fill { texts: vec![], chosen: self.chosen.clone(), set: wish.set.clone() }));
            self.asked = Some(wish);
        }
    }

    /// Shows what the extension answered. Returns whether the files should change now.
    pub fn show(&mut self, form: Form, cx: &mut Context<Self>) -> bool {
        let is_draft = self.asked.take().is_some_and(|wish| wish.is_draft);
        self.chosen = form.chosen.clone();
        self.form = form;
        self.picture %= self.form.details.pictures.len().max(1);
        self.wait_for_next_picture(cx);
        cx.notify();
        !is_draft
    }

    fn wait_for_next_picture(&mut self, cx: &mut Context<Self>) {
        let details = &self.form.details;
        if details.pictures.len() < 2 {
            self.clock = None;
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(details.stays.max(30) as u64));
        self.clock = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                this.picture = (this.picture + 1) % this.form.details.pictures.len().max(1);
                this.clock = None;
                // The next one only comes if this one gets drawn.
                cx.notify();
            });
        }));
    }

    pub fn choose(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.chosen != id {
            self.chosen = id.to_owned();
            self.picture = 0;
            self.ask_again(cx);
            cx.notify();
        }
    }

    pub fn set(&mut self, id: &str, value: impl Into<String>, is_draft: bool, cx: &mut Context<Self>) {
        self.chosen = id.to_owned();
        self.wish(Wish { set: Some((id.to_owned(), value.into())), is_draft }, cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let ids: Vec<_> =
            self.form.groups.iter().flat_map(|g| &g.fields).map(|field| field.id.clone()).collect();
        let at = ids.iter().position(|id| *id == self.chosen).unwrap_or(0);
        if let Some(id) = ids.get(at.saturating_add_signed(by)) {
            let id = id.clone();
            self.choose(&id, cx);
            self.show_field(&id);
        }
    }

    /// Scrolls to a field.
    pub fn show_field(&self, id: &str) {
        // Each group has its name and then its fields.
        let rows = self.form.groups.iter().flat_map(|group| {
            std::iter::once(None).chain(group.fields.iter().map(|field| Some(field.id.as_str())))
        });
        let row = rows.into_iter().position(|row| row == Some(id));
        row.into_iter().for_each(|row| self.scroll.scroll_to_item(row));
    }

    /// The next or previous value of the chosen field.
    fn adjust(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(field) = self.field(&self.chosen).cloned() else { return };
        let value = match &field.control {
            Control::Switch => if by > 0 { "on" } else { "off" }.to_owned(),
            Control::Choice(options) => {
                let at = options.iter().position(|(value, _)| *value == field.value).unwrap_or(0);
                options[at.saturating_add_signed(by).min(options.len() - 1)].0.clone()
            }
            Control::Number(range) => {
                written(next_value(range, number(&field.value).unwrap_or(range.from), by as f64))
            }
            Control::Words => return,
        };
        if value != field.value {
            self.set(&field.id, value, false, cx);
        }
    }

    fn start_typing(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.field(id).cloned() else { return };
        match field.control {
            Control::Switch => {
                self.set(id, if field.value == "on" { "off" } else { "on" }, false, cx);
            }
            Control::Choice(_) => {}
            Control::Number(_) | Control::Words => {
                let input = cx.new(|cx| EditorView::single_line("", cx));
                input.update(cx, |input, cx| input.set_text(&field.value, cx));
                window.focus(&input.focus_handle(cx), cx);
                self.input = Some((id.to_owned(), input));
                self.choose(id, cx);
                cx.notify();
            }
        }
    }

    fn accept(&mut self, _: &Accept, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, input)) = self.input.take() {
            let text = input.read(cx).text().trim().to_owned();
            window.focus(&self.focus, cx);
            self.set(&id, text, false, cx);
        }
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.input = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn slide(&mut self, id: &str, x: Pixels, cx: &mut Context<Self>) {
        let Some(Field { control: Control::Number(range), .. }) = self.field(id) else { return };
        let Some((_, bounds)) = self.sliders.iter().find(|(slider, _)| slider == id) else { return };
        let part = f32::from(x - bounds.left()) / f32::from(bounds.size.width).max(1.);
        let value = written(value_at(range, part));
        let held = Some((id.to_owned(), value.clone()));
        if self.held != held {
            self.held = held;
            self.set(id, value, true, cx);
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Some((id, value)) = self.held.take() {
            self.set(&id, value, false, cx);
        }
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

    fn render_field(&self, field: &Field, cx: &mut Context<Self>) -> AnyElement {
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
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.input.as_ref().is_none_or(|(typed, _)| *typed != id) {
                    this.input = None;
                    window.focus(&this.focus, cx);
                }
                this.choose(&id, cx);
            }))
            .into_any_element()
    }

    fn render_details(&self) -> impl IntoElement + use<> {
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
        let notes = self.form.notes.iter().map(|note| {
            let color = if note.is_problem { color(Ink::Careful) } else { theme::muted() };
            let mark = if note.is_problem { "⚠ " } else { "" };
            div().text_color(color).child(format!("{mark}{}", note.text))
        });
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

impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.clock.is_none() {
            self.wait_for_next_picture(cx);
        }
        let mut rows = vec![];
        for group in &self.form.groups {
            let name = div().px_2().pt_2().text_color(theme::accent()).font_weight(FontWeight::BOLD);
            rows.push(name.child(group.name.clone()).into_any_element());
            rows.extend(group.fields.iter().map(|field| self.render_field(field, cx)));
        }
        let about = div().px_2().text_color(theme::muted()).child(self.form.about.clone());
        let list = div()
            .id("fields")
            .w(relative(0.5))
            .max_w(theme::scaled(520.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .children(rows);
        let row = div().flex_1().min_h_0().flex().child(list).child(self.render_details());
        div()
            .key_context("Form")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .cursor_default()
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &More, _, cx| this.adjust(1, cx)))
            .on_action(cx.listener(|this, _: &Less, _, cx| this.adjust(-1, cx)))
            .on_action(cx.listener(|this, _: &Type, window, cx| {
                let chosen = this.chosen.clone();
                this.start_typing(&chosen, window, cx);
            }))
            .on_action(cx.listener(Self::accept))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some((id, _)) = this.held.clone() else { return };
                match event.pressed_button {
                    Some(MouseButton::Left) => this.slide(&id, event.position.x, cx),
                    _ => this.let_go(cx),
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.let_go(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.let_go(cx)))
            .child(div().flex_none().py_1().border_b_1().border_color(theme::border()).child(about))
            .child(row)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_have_steps() {
        let energy = Range { from: 200., to: 800., step: 10., ..Default::default() };
        assert_eq!(
            (value_at(&energy, 0.5), value_at(&energy, 0.503), value_at(&energy, 2.)),
            (500., 500., 800.)
        );
        assert!((place(&energy, 500.) - 0.5).abs() < 1e-6 && place(&energy, 1e9) == 1.);
        assert_eq!((next_value(&energy, 500., 1.), next_value(&energy, 200., -1.)), (510., 200.));
        // The more careful end is on the right.
        let limit = Range { from: 1e-2, to: 1e-8, step: 1., is_power: true, ..Default::default() };
        assert_eq!(["1E-05", "0.01"], [0.5, 0.].map(|part| written(value_at(&limit, part))));
        assert_eq!(written(next_value(&limit, 1e-5, 1.)), "1E-06");
        assert!((place(&limit, 1e-5) - 0.5).abs() < 1e-6);
        let force = Range { from: -0.1, to: -0.001, step: 0.001, ..Default::default() };
        assert_eq!(written(value_at(&force, 1.)), "-0.001");
        assert_eq!(["0.2", "2.5E-05", "520"], [0.2, 2.5e-5, 520.].map(written));
    }
}
