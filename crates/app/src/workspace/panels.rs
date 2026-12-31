//! The terminals below the text.

use std::path::{Path, PathBuf};

use gpui::{
    AppContext, Context, CursorStyle, Entity, Focusable, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, StatefulInteractiveElement, Styled, Subscription,
    Window, div, prelude::FluentBuilder, px,
};

use crate::{
    commands::*,
    context_menus::Clicked,
    icons::{self, close_icon},
    terminal::{RunningShell, TerminalEvent, TerminalView},
    theme,
    workspace::{NoticeAction, Workspace},
};

pub(crate) struct Panels {
    pub terminals: Vec<(Entity<TerminalView>, Subscription)>,
    active: usize,
    pub terminal_visible: bool,
    terminal_height: Pixels,
    resizing: bool,
    /// The program to run instead of the user's shell.
    pub shell: Option<Vec<String>>,
}

impl Default for Panels {
    fn default() -> Self {
        Panels {
            terminals: vec![],
            active: 0,
            terminal_visible: false,
            terminal_height: px(240.),
            resizing: false,
            shell: None,
        }
    }
}

impl Workspace {
    /// The terminal in front, if the panel is open.
    pub fn terminal(&self) -> Option<&Entity<TerminalView>> {
        self.panels.terminals.get(self.panels.active).map(|t| &t.0).filter(|_| self.panels.terminal_visible)
    }

    pub fn terminal_count(&self) -> usize {
        self.panels.terminals.len()
    }

    pub fn set_shell(&mut self, shell: Option<Vec<String>>) {
        self.panels.shell = shell;
    }

    /// Opens a shell on this computer, or on the host while connected to one.
    fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shell = self.remote_shell().or_else(|| self.panels.shell.clone());
        self.start_terminal(shell, window, cx);
    }

    /// Opens a shell in a folder of the computer that the tree shows.
    pub(crate) fn terminal_in(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match self.connection() {
            Some(connection) => {
                let shell = connection.shell(Some(&folder.to_string_lossy()));
                self.start_terminal(Some(shell), window, cx);
            }
            None => {
                let shell = self.panels.shell.clone();
                self.start_terminal_in(shell, folder.to_owned(), window, cx);
            }
        }
    }

    pub(crate) fn has_terminal(&self, terminal: &Entity<TerminalView>) -> bool {
        self.panels.terminals.iter().any(|t| t.0 == *terminal)
    }

    pub(crate) fn start_terminal(
        &mut self,
        shell: Option<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        self.start_terminal_in(shell, self.folder.clone(), window, cx)
    }

    fn start_terminal_in(
        &mut self,
        shell: Option<Vec<String>>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        let view = match RunningShell::start(shell, folder) {
            Ok(shell) => cx.new(|cx| TerminalView::new(shell, cx)),
            Err(error) => {
                let text = format!("Cannot start a terminal: {error}");
                self.notify(crate::problem::Severity::Error, text, NoticeAction::None, cx);
                return None;
            }
        };
        view.update(cx, |t, cx| t.set_zoom(self.zoom, cx));
        let events = cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
            TerminalEvent::TitleChanged => cx.notify(),
            TerminalEvent::Wrote => this.check_git(cx),
            TerminalEvent::Closed => this.remove_terminal(&view.clone(), window, cx),
            TerminalEvent::MenuWanted(at) => this.show_context_menu(Clicked::Terminal, *at, window, cx),
        });
        self.panels.terminals.push((view.clone(), events));
        self.show_terminal(self.panels.terminals.len() - 1, window, cx);
        Some(view)
    }

    fn show_terminal(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.panels.active = index;
        self.panels.terminal_visible = true;
        window.focus(&self.panels.terminals[index].0.focus_handle(cx), cx);
        cx.notify();
    }

    fn remove_terminal(&mut self, view: &Entity<TerminalView>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.panels.terminals.iter().position(|t| t.0 == *view) else { return };
        let had_focus = view.focus_handle(cx).is_focused(window);
        drop(self.panels.terminals.remove(index));
        if index < self.panels.active || self.panels.active == self.panels.terminals.len() {
            self.panels.active = self.panels.active.saturating_sub(1);
        }
        self.panels.terminal_visible &= !self.panels.terminals.is_empty();
        if had_focus {
            let next = self.terminal().map_or_else(|| self.focus_handle(cx), |t| t.focus_handle(cx));
            window.focus(&next, cx);
        }
        cx.notify();
    }

    /// Opens the panel, moves the focus there, or closes it if the focus is there already.
    fn toggle_terminal(&mut self, _: &ToggleTerminal, window: &mut Window, cx: &mut Context<Self>) {
        match self.terminal() {
            Some(terminal) if terminal.focus_handle(cx).is_focused(window) => {
                self.panels.terminal_visible = false;
                window.focus(&self.focus_handle(cx), cx);
                cx.notify();
            }
            _ if self.panels.terminals.is_empty() => self.new_terminal(window, cx),
            _ => self.show_terminal(self.panels.active, window, cx),
        }
    }

    /// Closes all terminals, or all but the one in front.
    fn close_terminals(&mut self, keeps_front: bool, window: &mut Window, cx: &mut Context<Self>) {
        let front = self.panels.active;
        let closed = self.panels.terminals.iter().enumerate().filter(|(i, _)| !keeps_front || *i != front);
        let closed: Vec<_> = closed.map(|(_, (view, _))| view.clone()).collect();
        closed.iter().for_each(|view| self.remove_terminal(view, window, cx));
    }

    fn next_terminal(&mut self, _: &NextTerminal, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.panels.terminals.len();
        if count > 0 {
            self.show_terminal((self.panels.active + 1) % count, window, cx);
        }
    }

    fn run_in_terminal(&mut self, _: &RunInTerminal, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.editor().read(cx).editor().copy();
        if self.panels.terminals.is_empty() {
            self.new_terminal(window, cx);
        }
        self.panels.terminal_visible = true;
        if let Some(terminal) = self.terminal().cloned() {
            terminal.update(cx, |t, cx| t.run(&text, cx));
        }
        // Stay in the text, so that one line after another can be run.
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    pub(crate) fn zoom_panels(&self, cx: &mut Context<Self>) {
        for (terminal, _) in &self.panels.terminals {
            terminal.update(cx, |t, cx| t.set_zoom(self.zoom, cx));
        }
    }

    pub(crate) fn render_terminals(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let active = self.terminal()?.clone();
        let titles: Vec<_> = self
            .panels
            .terminals
            .iter()
            .enumerate()
            .map(|(i, (view, _))| {
                let closed = view.clone();
                div()
                    .id(("terminal", i))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py(px(2.))
                    .rounded_md()
                    .when(i == self.panels.active, |t| t.bg(theme::hover()))
                    .cursor_pointer()
                    .when(i != self.panels.active, |t| t.text_color(theme::muted()))
                    .hover(|t| t.bg(theme::hover()))
                    .child(
                        div()
                            .max_w(px(200.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(view.read(cx).title.clone()),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if i < this.panels.terminals.len() {
                                this.show_terminal(i, window, cx);
                                this.show_context_menu(Clicked::TerminalTab, event.position, window, cx);
                            }
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if i < this.panels.terminals.len() {
                            this.show_terminal(i, window, cx);
                        }
                    }))
                    .child(
                        div()
                            .id("close")
                            .p(px(2.))
                            .rounded_sm()
                            .hover(|b| b.bg(theme::hover_strong()))
                            .child(close_icon())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.remove_terminal(&closed, window, cx);
                            })),
                    )
            })
            .collect();
        let add = div()
            .id("new-terminal")
            .px_2()
            .cursor_pointer()
            .child(icons::icon(icons::PLUS, theme::scaled(14.), theme::muted()))
            .hover(|t| t.bg(theme::hover()));
        let bar = div()
            .flex()
            .h(theme::scaled(28.))
            .px_1()
            .flex_none()
            .items_center()
            .bg(theme::panel())
            .children(titles)
            .child(add.on_click(cx.listener(|this, _, window, cx| this.new_terminal(window, cx))));
        let edge = div()
            .h(px(5.))
            .flex_none()
            .bg(theme::panel())
            .border_t_1()
            .border_color(theme::border())
            .hover(|edge| edge.bg(theme::accent()))
            .cursor(CursorStyle::ResizeUpDown)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.panels.resizing = true));
        Some(
            div()
                .flex_none()
                .h(self.panels.terminal_height)
                .flex()
                .flex_col()
                .child(edge)
                .child(bar)
                .child(div().flex_1().min_h_0().child(active)),
        )
    }

    fn drag_edge(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.panels.resizing = false;
            self.assistant.resizing = false;
            self.sidebar.resizing = false;
        }
        if self.panels.resizing {
            let height = window.viewport_size().height;
            let below = height - event.position.y - px(24.);
            self.panels.terminal_height = below.min(height - px(160.)).max(px(80.));
            cx.notify();
        }
        if self.sidebar.resizing {
            let width = window.viewport_size().width;
            let x = event.position.x;
            let new = if self.settings.tree_right { width - x } else { x };
            self.sidebar.width = new.min(width - px(200.)).max(px(120.));
            cx.notify();
        }
        if self.assistant.resizing {
            let width = window.viewport_size().width;
            let has_tree = self.sidebar.visible || self.searching.visible;
            let beside = if self.settings.tree_right && has_tree { self.sidebar.width } else { px(0.) };
            self.assistant.width = (width - event.position.x - beside).min(width - px(200.)).max(px(240.));
            cx.notify();
        }
    }

    pub(crate) fn panel_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(Self::toggle_terminal))
            .on_action(cx.listener(|this, _: &NewTerminal, window, cx| this.new_terminal(window, cx)))
            .on_action(cx.listener(Self::next_terminal))
            .on_action(cx.listener(Self::run_in_terminal))
            .on_action(cx.listener(|this, _: &ClearTerminal, _, cx| {
                if let Some(terminal) = this.terminal().cloned() {
                    terminal.update(cx, |t, cx| t.clear(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &CloseTerminal, window, cx| {
                if let Some(terminal) = this.terminal().cloned() {
                    this.remove_terminal(&terminal, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &CloseOtherTerminals, window, cx| {
                    this.close_terminals(true, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &CloseAllTerminals, window, cx| {
                    this.close_terminals(false, window, cx)
                }),
            )
            .on_mouse_move(cx.listener(Self::drag_edge))
    }
}
