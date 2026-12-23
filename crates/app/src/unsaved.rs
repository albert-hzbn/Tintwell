//! The question about unsaved changes, asked once for all files that are about to be closed.

use futures::channel::oneshot;
use gpui::{
    App, Context, FocusHandle, Focusable, IntoElement, Render, Rgba, SharedString, Window, actions, div,
    prelude::*, px, relative,
};

use crate::theme;

actions!(unsaved, [Next, Previous, Confirm, Discard, Dismiss]);

pub fn bind_keys(cx: &mut App) {
    for (keys, action) in [
        ("tab", Box::new(Next) as Box<dyn gpui::Action>),
        ("right", Box::new(Next)),
        ("shift-tab", Box::new(Previous)),
        ("left", Box::new(Previous)),
        ("enter", Box::new(Confirm)),
        ("space", Box::new(Confirm)),
        ("secondary-d", Box::new(Discard)),
        ("escape", Box::new(Dismiss)),
    ] {
        crate::bind(cx, keys, action, "Unsaved");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Save,
    Discard,
    Cancel,
    /// Go to one of the files instead.
    Show(usize),
}

pub struct UnsavedFile {
    pub name: SharedString,
    /// The folder, or what else tells files of the same name apart.
    pub place: SharedString,
}

/// From left to right.
const BUTTONS: [Answer; 3] = [Answer::Discard, Answer::Cancel, Answer::Save];

pub struct Unsaved {
    files: Vec<UnsavedFile>,
    quitting: bool,
    /// The button that Enter presses.
    selected: usize,
    focus: FocusHandle,
    answer: Option<oneshot::Sender<Answer>>,
}

impl Focusable for Unsaved {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Unsaved {
    /// `quitting` says that the window closes and not only some tabs.
    pub fn new(
        files: Vec<UnsavedFile>,
        quitting: bool,
        cx: &mut Context<Self>,
    ) -> (Self, oneshot::Receiver<Answer>) {
        let (answer, answered) = oneshot::channel();
        let focus = cx.focus_handle();
        (Unsaved { files, quitting, selected: 2, focus, answer: Some(answer) }, answered)
    }

    pub fn question(&self) -> String {
        match &self.files[..] {
            [file] => format!("Save changes to {}?", file.name),
            files => format!("Save changes to {} files?", files.len()),
        }
    }

    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|f| f.name.as_ref())
    }

    fn give(&mut self, answer: Answer) {
        // Nobody waits for a second answer.
        let _ = self.answer.take().map(|sender| sender.send(answer));
    }

    fn step(&mut self, by: usize, cx: &mut Context<Self>) {
        self.selected = (self.selected + by) % BUTTONS.len();
        cx.notify();
    }

    fn button(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let answer = BUTTONS[index];
        let many = self.files.len() > 1;
        let (label, keys) = match answer {
            Answer::Save => (if many { "Save All" } else { "Save" }, ""),
            Answer::Discard => ("Don't Save", if cfg!(target_os = "macos") { "⌘D" } else { "Ctrl+D" }),
            _ => ("Cancel", "Esc"),
        };
        let (color, hover): (Rgba, Rgba) = match answer {
            Answer::Save => (theme::button(), theme::button_hover()),
            Answer::Discard => (theme::border(), theme::danger()),
            _ => (theme::border(), theme::hover_strong()),
        };
        let selected = self.selected == index;
        div()
            .id(index)
            .flex()
            .items_center()
            .gap_2()
            .h(theme::scaled(30.))
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(if selected { theme::text() } else { color })
            .bg(color)
            .when(answer == Answer::Save, |b| b.text_color(theme::button_text()))
            .hover(move |b| {
                let on_color = matches!(answer, Answer::Save | Answer::Discard);
                b.bg(hover).text_color(if on_color { theme::button_text() } else { theme::text() })
            })
            .cursor_pointer()
            .child(label)
            .when(!keys.is_empty(), |b| {
                b.child(div().text_size(theme::scaled(12.)).text_color(theme::muted()).child(keys))
            })
            .on_click(cx.listener(move |this, _, _, _| this.give(answer)))
    }
}

impl Render for Unsaved {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let detail = if self.quitting {
            "The editor is closing. Unsaved changes will be lost."
        } else {
            "Unsaved changes will be lost."
        };
        let files = self.files.iter().enumerate().map(|(i, file)| {
            div()
                .id(("file", i))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .h(theme::scaled(26.))
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .hover(|row| row.bg(theme::hover()))
                .child(div().flex_none().size(px(7.)).rounded_full().bg(theme::accent()))
                .child(div().flex_none().max_w(relative(0.6)).truncate().child(file.name.clone()))
                .child(
                    div().flex_1().min_w_0().truncate().text_color(theme::muted()).child(file.place.clone()),
                )
                .on_click(cx.listener(move |this, _, _, _| this.give(Answer::Show(i))))
        });
        let files: Vec<_> = files.collect();
        div()
            .key_context("Unsaved")
            .track_focus(&self.focus)
            .occlude()
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(BUTTONS.len() - 1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, _| this.give(BUTTONS[this.selected])))
            .on_action(cx.listener(|this, _: &Discard, _, _| this.give(Answer::Discard)))
            .on_action(cx.listener(|this, _: &Dismiss, _, _| this.give(Answer::Cancel)))
            .w(px(460.))
            .max_w(relative(0.94))
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .rounded_lg()
            .shadow_lg()
            .child(
                div()
                    .text_size(theme::scaled(18.))
                    .line_height(theme::scaled(24.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.question()),
            )
            .child(div().text_color(theme::muted()).child(detail))
            .child(
                div()
                    .id("files")
                    .max_h(px(190.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .p_1()
                    .rounded_md()
                    .bg(theme::background())
                    .border_1()
                    .border_color(theme::border())
                    .children(files),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.button(0, cx))
                    .child(div().flex_1())
                    .child(self.button(1, cx))
                    .child(self.button(2, cx)),
            )
    }
}
