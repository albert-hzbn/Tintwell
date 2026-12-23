//! What an empty new file shows until something is typed.

use gpui::{Action, Context, IntoElement, div, prelude::*};

use crate::{
    commands::{self, *},
    icons, theme,
    workspace::Workspace,
};

impl Workspace {
    pub(crate) fn render_start(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let offers: [(&str, Box<dyn Action>); 5] = [
            ("Open a file", Box::new(OpenFile)),
            ("Open a folder", Box::new(OpenFolder)),
            ("Open something recent", Box::new(OpenRecent)),
            ("Connect to an SSH host", Box::new(ConnectToHost)),
            ("Settings", Box::new(ShowSettings)),
        ];
        let rows = offers.map(|(label, action)| {
            let keys = commands::shortcut_of(action.as_ref()).unwrap_or_default();
            div()
                .id(label)
                .px_3()
                .h(theme::scaled(30.))
                .flex()
                .items_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|row| row.bg(theme::hover()).text_color(theme::text()))
                .child(div().flex_1().child(label))
                .child(
                    div()
                        .px_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme::border())
                        .bg(theme::panel())
                        .child(keys),
                )
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.dispatch_action(action.boxed_clone(), cx);
                }))
        });
        // Clicks beside the rows go to the text below.
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .text_color(theme::muted())
            .child(icons::icon(icons::MARK, theme::scaled(64.), theme::accent()))
            .child(
                div()
                    .pt_3()
                    .pb_4()
                    .text_size(theme::scaled(24.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child("Tintwell"),
            )
            .child(div().w(theme::scaled(340.)).flex().flex_col().children(rows))
    }
}
