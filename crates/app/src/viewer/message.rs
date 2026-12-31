//! What is in the place of a file that cannot be shown: the reason, and a button that may help.

use gpui::{Context, IntoElement, div, prelude::*, px};

use super::{EnterPassword, State, Viewer, ViewerEvent};
use crate::{picker::field, theme};

impl Viewer {
    pub(super) fn render_message(&self, text: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = |label: &'static str| {
            div()
                .id("retry")
                .flex_none()
                .px_3()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .bg(theme::button())
                .text_color(theme::button_text())
                .child(label)
        };
        let help = match &self.state {
            State::Password { .. } => div()
                .key_context("Password")
                .on_action(cx.listener(|_, _: &EnterPassword, _, cx| cx.emit(ViewerEvent::Retry)))
                .flex()
                .gap_2()
                .child(field(&self.password).w(px(240.)))
                .child(button("Open").on_click(cx.listener(|_, _, _, cx| cx.emit(ViewerEvent::Retry)))),
            state => {
                let label = if matches!(state, State::Closed) { "Add the Extension" } else { "Try Again" };
                div().child(button(label).on_click(cx.listener(|_, _, _, cx| cx.emit(ViewerEvent::Retry))))
            }
        };
        div()
            .size_full()
            .p_4()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().max_w(px(560.)).child(text))
            .child(help)
    }
}
