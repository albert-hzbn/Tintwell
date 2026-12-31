//! Draws the menu bar and right-click menus, and runs what is chosen from them.

use gpui::{
    Action, AnyElement, App, Context, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, ScrollHandle, StatefulInteractiveElement, Styled, Window, actions,
    deferred, div, prelude::FluentBuilder, px,
};

use crate::{
    commands::{self, Entry, Menu, shortcut_text},
    context_menus::{self, Clicked},
    editor_view::Copy,
    icons,
    terminal::TerminalView,
    theme,
    workspace::Workspace,
};

actions!(menu, [OpenMenuBar, NextItem, PreviousItem, NextMenu, PreviousMenu, Run, CloseMenu]);

/// Opens the menu with this position in the bar.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = menu, no_json)]
struct OpenMenuAt(usize);

/// Opens the menu of a field with one line, at a place in the window.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = menu, no_json)]
pub(crate) struct ShowFieldMenu(pub Point<Pixels>);

const BAR_HEIGHT: f32 = 32.;
const WIDTH: f32 = 370.;
const ROW_HEIGHT: f32 = 28.;
/// A line between groups, with the space around it.
const LINE_HEIGHT: f32 = 9.;

pub fn bind_keys(cx: &mut App) {
    crate::bind(cx, "f10", Box::new(OpenMenuBar), "Workspace && !Terminal");
    for (i, menu) in commands::menus().iter().enumerate() {
        crate::bind(cx, menu.keys, Box::new(OpenMenuAt(i)), "Workspace && !Terminal && !Find");
    }
    crate::bind(cx, "down", Box::new(NextItem), "Menu");
    crate::bind(cx, "up", Box::new(PreviousItem), "Menu");
    crate::bind(cx, "right", Box::new(NextMenu), "Menu");
    crate::bind(cx, "left", Box::new(PreviousMenu), "Menu");
    crate::bind(cx, "enter", Box::new(Run), "Menu");
    crate::bind(cx, "space", Box::new(Run), "Menu");
    crate::bind(cx, "escape", Box::new(CloseMenu), "Menu");
}

/// The menus for macOS, which has its own menu bar.
pub fn native_menus() -> Vec<gpui::Menu> {
    let item = |entry| match entry {
        Entry::Separator => gpui::MenuItem::Separator,
        Entry::Command { name, action, .. } => gpui::MenuItem::Action {
            name: name.into(),
            action,
            os_action: None,
            checked: false,
            disabled: false,
        },
    };
    let menu = |m: Menu| gpui::Menu::new(m.name).items(m.entries.into_iter().map(item).collect::<Vec<_>>());
    commands::menus().into_iter().map(menu).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Which {
    Bar(usize),
    /// A right-click menu at a place in the window.
    Context(Clicked, Point<Pixels>),
}

pub(crate) struct OpenMenu {
    which: Which,
    selected: Option<usize>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// Gets the focus back, and receives the command.
    before: Option<FocusHandle>,
}

fn entries(which: Which) -> Vec<Entry> {
    match which {
        Which::Bar(index) => commands::menus().swap_remove(index).entries,
        Which::Context(clicked, _) => context_menus::entries(clicked),
    }
}

impl Workspace {
    /// The name of the open menu, if any, and of the item that is selected in it.
    pub fn open_menu(&self) -> Option<(&'static str, Option<&'static str>)> {
        let menu = self.menu.as_ref()?;
        let name = match menu.which {
            Which::Bar(index) => commands::menus()[index].name,
            Which::Context(..) => "Context",
        };
        let selected = menu.selected.and_then(|i| match entries(menu.which).get(i) {
            Some(Entry::Command { name, .. }) => Some(*name),
            _ => None,
        });
        Some((name, selected))
    }

    fn show_menu(&mut self, which: Which, keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (focus, before) = match self.menu.take() {
            Some(menu) => (menu.focus, menu.before),
            None => (cx.focus_handle(), window.focused(cx)),
        };
        window.focus(&focus, cx);
        self.menu = Some(OpenMenu { which, selected: None, focus, scroll: ScrollHandle::new(), before });
        if keyboard {
            self.step_item(1, cx);
        }
        cx.notify();
    }

    pub(crate) fn show_context_menu(
        &mut self,
        clicked: Clicked,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_menu(Which::Context(clicked, at), false, window, cx);
    }

    /// Whether an entry of the open menu would do anything now.
    fn can_choose(&self, action: &dyn Action, cx: &App) -> bool {
        match self.menu.as_ref().map(|menu| menu.which) {
            // A field takes text whatever is in the tab behind it.
            Some(Which::Context(Clicked::Field, _)) => true,
            Some(Which::Context(Clicked::Tree, _)) => self.sidebar.tree.read(cx).can_do(action),
            Some(Which::Context(Clicked::Terminal, _)) if action.name().starts_with("editor::") => {
                let has_selection = |t: &gpui::Entity<_>| TerminalView::selected_text(t.read(cx)).is_some();
                !action.as_any().is::<Copy>() || self.terminal().is_some_and(has_selection)
            }
            _ => self.is_enabled(action, cx),
        }
    }

    fn open_menu_bar(&mut self, _: &OpenMenuBar, window: &mut Window, cx: &mut Context<Self>) {
        self.show_menu(Which::Bar(0), true, window, cx);
    }

    fn open_menu_at(&mut self, open: &OpenMenuAt, window: &mut Window, cx: &mut Context<Self>) {
        self.show_menu(Which::Bar(open.0), true, window, cx);
    }

    pub(crate) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.menu.take().and_then(|m| m.before) {
            window.focus(&before, cx);
        }
        cx.notify();
    }

    fn step_item(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(menu) = &self.menu else { return };
        let entries = entries(menu.which);
        let count = entries.len() as isize;
        let mut at = menu.selected.map_or(if by > 0 { -1 } else { count }, |i| i as isize);
        for _ in 0..count {
            at = (at + by).rem_euclid(count);
            if let Entry::Command { action, .. } = &entries[at as usize]
                && self.can_choose(action.as_ref(), cx)
            {
                break;
            }
        }
        if let Some(menu) = &mut self.menu {
            menu.selected = Some(at as usize);
            menu.scroll.scroll_to_item(at as usize);
        }
        cx.notify();
    }

    fn step_menu(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(OpenMenu { which: Which::Bar(index), .. }) = self.menu {
            let count = commands::menus().len() as isize;
            let next = (index as isize + by).rem_euclid(count) as usize;
            self.show_menu(Which::Bar(next), true, window, cx);
        }
    }

    fn run_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.menu else { return };
        let Entry::Command { action, .. } = entries(menu.which).swap_remove(index) else { return };
        if self.can_choose(action.as_ref(), cx) {
            self.close_menu(window, cx);
            self.run(action, window, cx);
        }
    }

    pub(crate) fn render_menu_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let open = self.menu.as_ref().map(|m| m.which);
        let titles: Vec<_> = commands::menus()
            .iter()
            .enumerate()
            .map(|(i, menu)| {
                let is_open = open == Some(Which::Bar(i));
                div()
                    .id(menu.name)
                    .relative()
                    .h(theme::scaled(24.))
                    .px_2()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .rounded_md()
                    .hover(|title| title.bg(theme::hover()))
                    .when(is_open, |title| title.bg(theme::hover()))
                    .child(menu.name)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if is_open {
                                this.close_menu(window, cx);
                            } else {
                                this.show_menu(Which::Bar(i), false, window, cx);
                            }
                        }),
                    )
                    // With one menu open, pointing at another opens that one.
                    .on_mouse_move(cx.listener(move |this, _, window, cx| {
                        let other = this.menu.as_ref().is_some_and(|m| match m.which {
                            Which::Bar(open) => open != i,
                            Which::Context(..) => false,
                        });
                        if other {
                            this.show_menu(Which::Bar(i), false, window, cx);
                        }
                    }))
                    .when(is_open, |title| {
                        title.child(
                            deferred(
                                div()
                                    .absolute()
                                    .top(theme::scaled(BAR_HEIGHT - 4.))
                                    .left_0()
                                    .children(self.render_items(window, cx)),
                            )
                            .priority(2),
                        )
                    })
            })
            .collect();
        Some(
            div()
                .flex_none()
                .h(theme::scaled(BAR_HEIGHT))
                .px_1()
                .flex()
                .items_center()
                .bg(theme::panel())
                .border_b_1()
                .border_color(theme::border())
                .child(div().px_2().child(icons::icon(icons::MARK, theme::scaled(17.), theme::accent())))
                .children(titles)
                .children(self.render_window_controls(window, cx)),
        )
    }

    /// Catches clicks next to an open menu, and draws right-click menus.
    pub(crate) fn render_menu_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let top = if matches!(menu.which, Which::Bar(_)) { theme::scaled(BAR_HEIGHT) } else { px(0.) };
        let close =
            |this: &mut Self, _: &gpui::MouseDownEvent, window: &mut Window, cx: &mut Context<Self>| {
                this.close_menu(window, cx);
            };
        let layer = div()
            .absolute()
            .top(top)
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(close))
            .on_mouse_down(MouseButton::Right, cx.listener(close));
        let layer = match menu.which {
            Which::Bar(_) => layer,
            Which::Context(_, at) => {
                // Keep all of it inside the window.
                let size = window.viewport_size();
                let height = |entry: &Entry| match entry {
                    Entry::Separator => LINE_HEIGHT,
                    Entry::Command { .. } => ROW_HEIGHT,
                };
                let height = theme::scaled(entries(menu.which).iter().map(height).sum::<f32>() + 10.);
                let x = at.x.min(size.width - theme::scaled(WIDTH)).max(px(0.));
                let y = at.y.min(size.height - height).max(px(0.));
                layer.child(div().absolute().left(x).top(y).children(self.render_items(window, cx)))
            }
        };
        Some(deferred(layer).priority(1).into_any_element())
    }

    fn render_items(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let menu = self.menu.as_ref()?;
        let row = |(i, entry): (usize, Entry)| match entry {
            Entry::Separator => div().my_1().h(px(1.)).bg(theme::border()).into_any_element(),
            Entry::Command { name, keys, action, .. } => {
                let enabled = self.can_choose(action.as_ref(), cx);
                let check = if self.is_checked(action.as_ref(), cx) { "✓" } else { "" };
                let is_selected = enabled && menu.selected == Some(i);
                div()
                    .id(i)
                    .h(theme::scaled(ROW_HEIGHT))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .when(!enabled, |row| row.text_color(theme::muted()).opacity(0.6))
                    .when(enabled, |row| row.cursor_pointer())
                    .when(is_selected, |row| row.bg(theme::button()).text_color(theme::button_text()))
                    .child(div().w(px(16.)).flex_none().child(check))
                    .child(div().flex_1().whitespace_nowrap().child(name))
                    .child(
                        div()
                            .flex_none()
                            .when(!is_selected, |keys| keys.text_color(theme::muted()))
                            .child(shortcut_text(&keys)),
                    )
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = this.menu.as_mut().filter(|m| m.selected != Some(i)) {
                            menu.selected = Some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.run_item(i, window, cx)))
                    .into_any_element()
            }
        };
        let rows: Vec<_> = entries(menu.which).into_iter().enumerate().map(row).collect();
        Some(
            div()
                .id("menu-items")
                // Long menus scroll in small windows.
                .max_h(window.viewport_size().height - theme::scaled(BAR_HEIGHT + 8.))
                .overflow_y_scroll()
                .track_scroll(&menu.scroll)
                .key_context("Menu")
                .track_focus(&menu.focus)
                .occlude()
                // The title below would take the click as its own.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .w(theme::scaled(WIDTH))
                .p_1()
                .bg(theme::panel())
                .border_1()
                .border_color(theme::border())
                .rounded_lg()
                .shadow_lg()
                .children(rows),
        )
    }

    /// Adds the handlers for everything above to the window's outermost element.
    pub(crate) fn menu_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(Self::open_menu_bar))
            .on_action(cx.listener(Self::open_menu_at))
            .on_action(cx.listener(|this, show: &ShowFieldMenu, window, cx| {
                this.show_context_menu(Clicked::Field, show.0, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextItem, _, cx| this.step_item(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousItem, _, cx| this.step_item(-1, cx)))
            .on_action(cx.listener(|this, _: &NextMenu, window, cx| this.step_menu(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousMenu, window, cx| this.step_menu(-1, window, cx)))
            .on_action(cx.listener(|this, _: &CloseMenu, window, cx| this.close_menu(window, cx)))
            .on_action(cx.listener(|this, _: &Run, window, cx| {
                if let Some(index) = this.menu.as_ref().and_then(|m| m.selected) {
                    this.run_item(index, window, cx);
                }
            }))
    }
}
