//! Shows the form of an extension: its fields, and what the chosen one does beside or below them.

mod controls;
pub(crate) mod drawing;
mod folding;
mod head;
mod numbers;

use folding::Row;
pub use numbers::number;
use numbers::{next_value, value_at, written};

use std::{collections::HashMap, time::Duration};

use extension::form::{Control, Field, Fill, Form, Group};
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton,
    MouseMoveEvent, Pixels, Render, ScrollHandle, Subscription, Task, Window, actions, canvas, div,
    prelude::*, px, relative,
};

use crate::{
    editor_view::{EditorEvent, EditorView},
    theme,
};

actions!(form, [Next, Previous, More, Less, Type, Accept, Cancel, Find]);

/// The solutions that were tried: the field and the value.
type Tried = Vec<(String, String)>;

/// Below this width, the explanation is below the fields.
const NARROW: f32 = 760.;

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
        ("/", Box::new(Find)),
        ("secondary-f", Box::new(Find)),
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
    /// What is typed to find a setting, and its words in small letters.
    search: Entity<EditorView>,
    sought: String,
    _changes: Subscription,
    /// Whether the list of problems is closed.
    hides_checks: bool,
    /// Whether only the settings are shown, without what they do.
    hides_details: bool,
    /// While all problems are solved one after the other.
    mending: Option<Tried>,
    /// How wide the form was when it was drawn last.
    width: Pixels,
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
    pub fn new(focus: FocusHandle, cx: &mut Context<Self>) -> FormView {
        let search = cx.new(|cx| EditorView::single_line("Find a setting", cx));
        let changes = cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, EditorEvent::Changed) {
                this.seek(cx);
            }
        });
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
            search,
            sought: String::new(),
            _changes: changes,
            hides_checks: false,
            hides_details: false,
            mending: None,
            width: px(0.),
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
        self.mending = None;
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
        self.mend_next();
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
        let is_shown = |group: &Group, field: &Field| self.is_sought(field, &group.name);
        let ids = self.form.groups.iter().flat_map(|group| {
            group.fields.iter().filter(move |field| is_shown(group, field)).map(|field| field.id.clone())
        });
        let ids: Vec<_> = ids.collect();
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

    /// The next or previous value of a field.
    fn adjust(&mut self, id: &str, by: isize, cx: &mut Context<Self>) {
        let Some(field) = self.field(id).cloned() else { return };
        let value = match &field.control {
            Control::Switch => if by > 0 { "on" } else { "off" }.to_owned(),
            Control::Choice(options) => {
                let at = options.iter().position(|(value, _)| *value == field.value).unwrap_or(0);
                options[at.saturating_add_signed(by).min(options.len() - 1)].0.clone()
            }
            Control::Cards(cards) => {
                let at = cards.iter().position(|card| card.value == field.value).unwrap_or(0);
                cards[at.saturating_add_signed(by).min(cards.len() - 1)].value.clone()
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
            Control::Choice(_) | Control::Cards(_) => {}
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
        } else if !self.sought.is_empty() {
            // The first that was found.
            let found = self.rows().into_iter().find_map(|row| match row {
                Row::Field(field) => Some(field.id.clone()),
                _ => None,
            });
            window.focus(&self.focus, cx);
            found.into_iter().for_each(|id| self.choose(&id, cx));
        }
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.take().is_none() {
            self.end_search(cx);
        }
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.clock.is_none() {
            self.wait_for_next_picture(cx);
        }
        let rows = self.rows().into_iter().map(|row| match row {
            Row::Checks => self.render_checks(cx),
            Row::Group(group) => self.render_group(group, cx),
            Row::Field(field) => self.render_field(field, cx),
            Row::More => self.render_more(cx),
            Row::Nothing => self.render_nothing(),
        });
        let rows: Vec<_> = rows.collect();
        let list = div()
            .id("fields")
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .children(rows);
        let is_narrow = self.width < theme::scaled(NARROW);
        let body = div().relative().flex_1().min_h_0().flex();
        let body = match is_narrow {
            true => body.flex_col().child(list.flex_1()),
            false if self.hides_details => body.child(list.flex_1().h_full()),
            false => body.child(list.w(relative(0.55)).max_w(theme::scaled(640.)).flex_none().h_full()),
        };
        let view = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = bounds.size.width;
                if view.read(cx).width != width {
                    // Not while it is being drawn.
                    cx.defer(move |cx| {
                        view.update(cx, |view, cx| {
                            view.width = width;
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        );
        let details = (!self.hides_details).then(|| self.render_details(is_narrow));
        let body = body.children(details).child(measure.absolute().size_full());
        // The keys for the fields are letters while something is typed.
        let is_typing = self.input.is_some() || self.search.focus_handle(cx).is_focused(window);
        div()
            .key_context(if is_typing { "FormTyping" } else { "Form" })
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .cursor_default()
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &More, _, cx| this.adjust(&this.chosen.clone(), 1, cx)))
            .on_action(cx.listener(|this, _: &Less, _, cx| this.adjust(&this.chosen.clone(), -1, cx)))
            .on_action(cx.listener(|this, _: &Type, window, cx| {
                let chosen = this.chosen.clone();
                this.start_typing(&chosen, window, cx);
            }))
            .on_action(cx.listener(Self::accept))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::find))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some((id, _)) = this.held.clone() else { return };
                match event.pressed_button {
                    Some(MouseButton::Left) => this.slide(&id, event.position.x, cx),
                    _ => this.let_go(cx),
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.let_go(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.let_go(cx)))
            .children(self.render_head(cx))
            .child(body)
    }
}
