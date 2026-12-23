//! The title bar buttons and edges of the window, on systems that leave them to the program, such as
//! GNOME on Wayland.

use gpui::{
    AnyElement, Context, CursorStyle, Decorations, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, ResizeEdge, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};

use crate::{
    commands::{MaximizeWindow, MinimizeWindow, Quit},
    theme,
    workspace::Workspace,
};

/// How far from its edge the window can be grabbed for resizing.
const EDGE: f32 = 5.;
const CORNER: f32 = 14.;

impl Workspace {
    /// The empty part of the menu bar, for moving the window, and the buttons.
    pub(crate) fn render_window_controls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.has_own_frame(window) {
            return None;
        }
        let supported = window.window_controls();
        let button = |id: &'static str, hover: gpui::Rgba| {
            let base = div().id(id).w(px(40.)).h_full().flex_none().flex().items_center().justify_center();
            // Without this, pressing a button would start moving the window.
            base.occlude().hover(move |b| b.bg(hover))
        };
        let line = || div().w(px(10.)).h(px(1.)).bg(theme::text());
        let square = |size: f32| div().size(px(size)).border_1().border_color(theme::text());
        let maximize = if window.is_maximized() {
            // Two windows behind each other, as elsewhere for restoring the size.
            div()
                .relative()
                .size(px(11.))
                .child(square(8.).absolute().top_0().right_0())
                .child(square(8.).absolute().bottom_0().left_0().bg(theme::panel()))
        } else {
            square(10.)
        };
        let title = div()
            .id("title")
            .flex_1()
            .h_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(theme::muted())
            .child(self.title().to_owned())
            .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, _| match event.click_count {
                2 => window.zoom_window(),
                _ => window.start_window_move(),
            })
            .on_mouse_down(MouseButton::Right, |event: &MouseDownEvent, window, _| {
                window.show_window_menu(event.position)
            });
        Some(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .child(title)
                .when(supported.minimize, |bar| {
                    bar.child(
                        button("minimize", theme::hover())
                            .child(line())
                            .on_click(|_, window, _| window.minimize_window()),
                    )
                })
                .when(supported.maximize, |bar| {
                    bar.child(
                        button("maximize", theme::hover())
                            .child(maximize)
                            .on_click(|_, window, _| window.zoom_window()),
                    )
                })
                .child(
                    button("close-window", gpui::rgb(0xc42b1c))
                        .text_size(px(18.))
                        .child("×")
                        .on_click(cx.listener(|this, _, window, cx| this.quit(&Quit, window, cx))),
                )
                .into_any_element(),
        )
    }

    /// Invisible strips along the edges that resize the window.
    pub(crate) fn render_window_edges(&self, window: &Window) -> Vec<AnyElement> {
        let Decorations::Client { tiling } = window.window_decorations() else { return vec![] };
        if window.is_maximized() || window.is_fullscreen() {
            return vec![];
        }
        let strip = |edge: ResizeEdge, cursor: CursorStyle| {
            div().absolute().occlude().cursor(cursor).on_mouse_down(
                MouseButton::Left,
                move |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(edge);
                },
            )
        };
        let (edge, corner) = (px(EDGE), px(CORNER));
        let mut strips = vec![];
        let mut add = |free: bool, element: gpui::Div| {
            if free {
                strips.push(element.into_any_element());
            }
        };
        let (top, bottom, left, right) = (!tiling.top, !tiling.bottom, !tiling.left, !tiling.right);
        use CursorStyle::*;
        add(top, strip(ResizeEdge::Top, ResizeUpDown).top_0().left_0().right_0().h(edge));
        add(bottom, strip(ResizeEdge::Bottom, ResizeUpDown).bottom_0().left_0().right_0().h(edge));
        add(left, strip(ResizeEdge::Left, ResizeLeftRight).left_0().top_0().bottom_0().w(edge));
        add(right, strip(ResizeEdge::Right, ResizeLeftRight).right_0().top_0().bottom_0().w(edge));
        // Last, so that they lie over the ends of the edges. The top right one stays small, to leave
        // room for the close button.
        add(top && left, strip(ResizeEdge::TopLeft, ResizeUpLeftDownRight).top_0().left_0().size(px(8.)));
        add(top && right, strip(ResizeEdge::TopRight, ResizeUpRightDownLeft).top_0().right_0().size(px(8.)));
        add(
            bottom && left,
            strip(ResizeEdge::BottomLeft, ResizeUpRightDownLeft).bottom_0().left_0().size(corner),
        );
        add(
            bottom && right,
            strip(ResizeEdge::BottomRight, ResizeUpLeftDownRight).bottom_0().right_0().size(corner),
        );
        strips
    }

    pub(crate) fn has_own_frame(&self, window: &Window) -> bool {
        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        (client || self.always_own_frame) && !window.is_fullscreen()
    }

    /// Draws the buttons even where the system does, to look at them in tests.
    pub fn always_draw_frame(&mut self) {
        self.always_own_frame = true;
    }

    pub(crate) fn frame_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(|_, _: &MinimizeWindow, window, _| window.minimize_window()))
            .on_action(cx.listener(|_, _: &MaximizeWindow, window, _| window.zoom_window()))
    }
}
