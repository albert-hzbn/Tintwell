//! Shows the form of an extension: its fields on the left, and what the chosen one does on the right.

pub(crate) mod drawing;
mod folding;
mod numbers;

use folding::Row;
pub use numbers::number;
use numbers::{next_value, value_at, written};

use std::{collections::HashMap, time::Duration};

use extension::form::{Control, Field, Fill, Form};
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton,
    MouseMoveEvent, Pixels, Render, ScrollHandle, Task, Window, actions, div, prelude::*, relative,
};

use crate::{editor_view::EditorView, theme};

actions!(form, [Next, Previous, More, Less, Type, Accept, Cancel]);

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
    /// The groups that the user has opened or folded, by their names.
    folds: HashMap<String, bool>,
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

impl FormView {
    pub fn new(focus: FocusHandle, _: &mut Context<Self>) -> FormView {
        FormView {
            form: Form::default(),
            focus,
            chosen: String::new(),
            folds: HashMap::new(),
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
        self.unfold(id);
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
        let row = self.rows().iter().position(|row| matches!(row, Row::Field(field) if field.id == id));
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
}

impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.clock.is_none() {
            self.wait_for_next_picture(cx);
        }
        let rows = self.rows().into_iter().map(|row| match row {
            Row::Checks => self.render_checks(cx),
            Row::Group(group) => self.render_group(group, cx),
            Row::Field(field) => self.render_field(field, cx),
        });
        let rows: Vec<_> = rows.collect();
        let about = div().flex_1().min_w_0().text_color(theme::muted()).child(self.form.about.clone());
        let about = div().px_2().flex().gap_2().child(about).children(self.render_fold_all(cx));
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
