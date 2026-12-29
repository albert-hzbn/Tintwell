//! What an empty new file shows until something is typed.

use std::path::PathBuf;

use gpui::{Action, Context, Div, IntoElement, Window, div, prelude::*, px};

use crate::{
    commands::{self, *},
    icons, theme,
    workspace::{Workspace, name, short_folder},
};

/// How many files and folders are listed.
const RECENT: usize = 5;

impl Workspace {
    pub(crate) fn render_start(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
        // Small windows only have room for one of the lists.
        let room = window.viewport_size();
        let has_room = room.height > theme::scaled(700.) || room.width > theme::scaled(1080.);
        let recent = if has_room { self.render_recent(cx) } else { vec![] };
        // Clicks beside the rows go to the text below.
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(theme::background())
            .text_color(theme::muted())
            .child(icons::icon(icons::MARK, theme::scaled(56.), theme::accent()))
            .child(
                div()
                    .pt_2()
                    .pb_4()
                    .text_size(theme::scaled(24.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child("Tintwell"),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_6()
                    .child(column("Start").children(rows))
                    .children((!recent.is_empty()).then(|| column("Recent").children(recent))),
            )
    }

    /// What was open last, to go on with it.
    fn render_recent(&self, cx: &mut Context<Self>) -> Vec<impl IntoElement + use<>> {
        let row = |(i, path): (usize, &PathBuf)| {
            let clicked = path.clone();
            let (drawing, color) = icons::of_recent(path);
            div()
                .id(("recent", i))
                .px_3()
                .h(theme::scaled(30.))
                .flex()
                .items_center()
                .gap_2()
                .rounded_md()
                .cursor_pointer()
                .hover(|row| row.bg(theme::hover()))
                .child(icons::icon(drawing, theme::scaled(15.), color))
                .child(
                    div().flex_none().max_w(px(180.)).truncate().text_color(theme::text()).child(name(path)),
                )
                .child(div().flex_1().min_w_0().truncate().child(short_folder(path)))
                .on_click(cx.listener(move |this, _, window, cx| this.open_path(&clicked, window, cx)))
        };
        self.recent.iter().take(RECENT).enumerate().map(row).collect()
    }
}

/// A list with a heading.
fn column(title: &'static str) -> Div {
    div().w(theme::scaled(340.)).flex().flex_col().child(
        div()
            .px_3()
            .pb_1()
            .text_size(theme::scaled(12.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme::accent())
            .child(title),
    )
}
