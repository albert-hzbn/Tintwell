//! Several files at once: how the space for them is divided, and dragging tabs and files into it.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, DragMoveEvent, Entity, IntoElement, Pixels, Point, Render,
    Rgba, SharedString, Window, div, prelude::*, px, relative,
};

use crate::{
    commands::*,
    icons, theme,
    workspace::{TabId, Workspace},
};

/// How much of a pane counts as its edge when something is dropped there.
const EDGE: f32 = 0.28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    /// In place of what is there.
    Middle,
}

impl Side {
    /// Where something would go that is dropped here.
    fn at(position: Point<Pixels>, bounds: Bounds<Pixels>) -> Side {
        let x = (position.x - bounds.left()) / bounds.size.width;
        let y = (position.y - bounds.top()) / bounds.size.height;
        let sides = [(x, Side::Left), (1. - x, Side::Right), (y, Side::Top), (1. - y, Side::Bottom)];
        let (distance, side) = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).expect("four sides");
        if distance < EDGE { side } else { Side::Middle }
    }
}

/// Which tabs are on screen, and where.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Layout {
    Pane(TabId),
    Split {
        /// Beside each other instead of one above the other.
        beside: bool,
        /// How much the first one gets, from 0 to 1.
        share: f32,
        parts: Box<[Layout; 2]>,
    },
}

impl Layout {
    pub fn panes(&self) -> Vec<TabId> {
        match self {
            Layout::Pane(id) => vec![*id],
            Layout::Split { parts, .. } => parts.iter().flat_map(Layout::panes).collect(),
        }
    }

    pub fn has(&self, id: TabId) -> bool {
        self.panes().contains(&id)
    }

    fn pane_mut(&mut self, id: TabId) -> Option<&mut Layout> {
        match self {
            Layout::Pane(shown) if *shown == id => Some(self),
            Layout::Pane(_) => None,
            Layout::Split { parts, .. } => {
                let [first, second] = &mut **parts;
                first.pane_mut(id).or_else(|| second.pane_mut(id))
            }
        }
    }

    /// Shows another tab in a pane.
    pub fn replace(&mut self, old: TabId, new: TabId) {
        if let Some(pane) = self.pane_mut(old) {
            *pane = Layout::Pane(new);
        }
    }

    /// Divides a pane, with a new one on this side of it.
    fn split(&mut self, target: TabId, new: TabId, side: Side) {
        let Some(pane) = self.pane_mut(target) else { return };
        let (old, new) = (Layout::Pane(target), Layout::Pane(new));
        let parts = match side {
            Side::Middle => return *pane = new,
            Side::Left | Side::Top => [new, old],
            Side::Right | Side::Bottom => [old, new],
        };
        let beside = matches!(side, Side::Left | Side::Right);
        *pane = Layout::Split { beside, share: 0.5, parts: Box::new(parts) };
    }

    /// Removes a pane, and gives its space to its neighbor. The last one stays.
    pub fn remove(&mut self, id: TabId) {
        let Layout::Split { parts, .. } = self else { return };
        if let Some(gone) = parts.iter().position(|part| *part == Layout::Pane(id)) {
            *self = parts[1 - gone].clone();
        } else {
            parts.iter_mut().for_each(|part| part.remove(id));
        }
    }

    /// Finds a split by the way to it, where `true` leads to the second part.
    fn share_mut(&mut self, way: &[bool]) -> Option<&mut f32> {
        let Layout::Split { share, parts, .. } = self else { return None };
        match way {
            [] => Some(share),
            [next, rest @ ..] => parts[*next as usize].share_mut(rest),
        }
    }
}

/// A tab that is being dragged. It is drawn beside the pointer.
#[derive(Clone)]
pub(crate) struct DraggedTab {
    pub id: TabId,
    pub title: SharedString,
}

/// A file from the tree that is being dragged.
#[derive(Clone)]
pub(crate) struct DraggedFile {
    pub path: PathBuf,
    pub title: SharedString,
}

/// The line between two panes, by the way to their split.
#[derive(Clone)]
struct DraggedLine(Vec<bool>);

fn draw_dragged(title: &SharedString) -> impl IntoElement + use<> {
    div()
        .px_3()
        .py_1()
        .bg(theme::panel())
        .text_color(theme::text())
        .text_size(px(theme::window_font_size()))
        .border_1()
        .border_color(theme::accent())
        .rounded_md()
        .shadow_lg()
        .child(title.clone())
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        draw_dragged(&self.title)
    }
}

impl Render for DraggedFile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        draw_dragged(&self.title)
    }
}

impl Render for DraggedLine {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Starts to drag something that draws itself.
pub(crate) fn drawn<T: Render + Clone>(
    dragged: &T,
    _: Point<Pixels>,
    _: &mut Window,
    cx: &mut App,
) -> Entity<T> {
    cx.new(|_| dragged.clone())
}

/// A file that is on its way from a host, and the pane and side that it was dropped on.
pub(crate) type Expected = (String, TabId, Side);

impl Workspace {
    /// The titles of the files on screen, from left to right and top to bottom.
    pub fn panes(&self) -> Vec<String> {
        self.layout.panes().into_iter().filter_map(|id| self.title_of(id)).collect()
    }

    /// Gives a form more room than its text.
    pub(crate) fn widen_first(&mut self) {
        self.layout.share_mut(&[]).into_iter().for_each(|share| *share = 0.62);
    }

    pub(crate) fn pane_count(&self) -> usize {
        self.layout.panes().len()
    }

    pub(crate) fn is_on_screen(&self, id: TabId) -> bool {
        self.layout.has(id)
    }

    /// Shows a tab on one side of a pane.
    pub(super) fn place(
        &mut self,
        id: TabId,
        target: TabId,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if id != target && self.layout.has(target) {
            self.layout.remove(id);
            self.layout.split(target, id, side);
        }
        self.activate_tab(id, window, cx);
    }

    pub(crate) fn drop_tab(
        &mut self,
        id: TabId,
        target: TabId,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if id == target && side != Side::Middle {
            // Its own pane: another file takes its place.
            return self.split_pane(side, window, cx);
        }
        self.place(id, target, side, window, cx);
    }

    pub(crate) fn drop_file(
        &mut self,
        path: PathBuf,
        target: TabId,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = path.to_string_lossy().into_owned();
        self.expected = Some((name.clone(), target, side));
        if self.is_tree_local(cx) {
            // Then it is open, or could not be opened.
            let then = move |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                this.expected.take_if(|(wanted, ..)| *wanted == name);
            };
            self.open_path_then(&path, then, window, cx);
        } else {
            self.open_remote(name, window, cx);
        }
    }

    /// Puts a file that was just opened where it was dropped. `before` is the layout without it.
    pub(crate) fn place_expected(
        &mut self,
        (_, target, side): Expected,
        mut before: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.tab_id();
        // An unused empty file goes away when another is opened.
        let gone = before.panes().into_iter().filter(|pane| self.title_of(*pane).is_none());
        gone.collect::<Vec<_>>().into_iter().for_each(|pane| before.remove(pane));
        if before.has(target) && self.title_of(target).is_some() {
            self.layout = before;
            self.place(id, target, side, window, cx);
        }
    }

    /// Shows the next file that is not on screen beside the active one, or a new one.
    pub(crate) fn split_pane(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.tab_id();
        let before = self.layout.clone();
        match self.next_hidden() {
            Some(next) => self.place(next, active, side, window, cx),
            None => {
                self.new_file(&NewFile, window, cx);
                self.layout = before;
                self.place(self.tab_id(), active, side, window, cx);
            }
        }
    }

    /// Takes a file off the screen. Its tab stays.
    fn close_pane(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.remove(id);
        let next = if self.layout.has(self.tab_id()) { self.tab_id() } else { self.layout.panes()[0] };
        self.activate_tab(next, window, cx);
    }

    fn next_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panes = self.layout.panes();
        let at = panes.iter().position(|id| *id == self.tab_id()).unwrap_or(0);
        self.activate_tab(panes[(at + 1) % panes.len()], window, cx);
    }

    pub(crate) fn split_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(
            cx.listener(|this, _: &SplitRight, window, cx| this.split_pane(Side::Right, window, cx)),
        )
        .on_action(cx.listener(|this, _: &SplitDown, window, cx| this.split_pane(Side::Bottom, window, cx)))
        .on_action(cx.listener(|this, _: &NextPane, window, cx| this.next_pane(window, cx)))
        .on_action(cx.listener(|this, _: &ClosePane, window, cx| this.close_pane(this.tab_id(), window, cx)))
    }

    pub(crate) fn render_panes(&self, cx: &mut Context<Self>) -> AnyElement {
        self.render_layout(&self.layout, vec![], cx)
    }

    fn render_layout(&self, layout: &Layout, way: Vec<bool>, cx: &mut Context<Self>) -> AnyElement {
        let (beside, share, parts) = match layout {
            Layout::Pane(id) => return self.render_pane(*id, cx),
            Layout::Split { beside, share, parts } => (*beside, *share, parts),
        };
        let part = |index: usize, share: f32, cx: &mut Context<Self>| {
            let mut way = way.clone();
            way.push(index == 1);
            let part = div().flex_grow(share).flex_shrink(1.).flex_basis(px(0.)).min_w_0().min_h_0();
            part.overflow_hidden().child(self.render_layout(&parts[index], way, cx))
        };
        let id = SharedString::from(format!("line-{way:?}"));
        let line = div().id(id).flex_none().bg(theme::border()).hover(|line| line.bg(theme::accent()));
        let line = match beside {
            true => line.w(px(4.)).h_full().cursor(CursorStyle::ResizeLeftRight),
            false => line.h(px(4.)).w_full().cursor(CursorStyle::ResizeUpDown),
        };
        let line = line.on_drag(DraggedLine(way.clone()), drawn);
        let mine = way.clone();
        div()
            .size_full()
            .flex()
            .when(!beside, |split| split.flex_col())
            .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<DraggedLine>, _, cx| {
                if event.drag(cx).0 != mine {
                    return;
                }
                let (at, bounds) = (event.event.position, event.bounds);
                let share = match beside {
                    true => (at.x - bounds.left()) / bounds.size.width,
                    false => (at.y - bounds.top()) / bounds.size.height,
                };
                if let Some(old) = this.layout.share_mut(&mine) {
                    *old = share.clamp(0.1, 0.9);
                    cx.notify();
                }
            }))
            .child(part(0, share, cx))
            .child(line)
            .child(part(1, 1. - share, cx))
            .into_any_element()
    }

    fn render_pane(&self, id: TabId, cx: &mut Context<Self>) -> AnyElement {
        let Some((title, shown)) = self.title_of(id).zip(self.view_of(id)) else {
            return div().into_any_element();
        };
        let is_active = id == self.tab_id();
        let is_split = self.layout != Layout::Pane(id);
        let head = is_split.then(|| {
            let dragged = DraggedTab { id, title: title.clone().into() };
            div()
                .id(("pane", id.number()))
                .flex_none()
                .h(theme::scaled(26.))
                .pl_3()
                .pr_2()
                .flex()
                .items_center()
                .gap_2()
                .bg(theme::background())
                .border_b_1()
                .border_color(if is_active { theme::accent() } else { theme::border() })
                .text_color(if is_active { theme::text() } else { theme::muted() })
                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                .child(
                    div()
                        .id(("close-pane", id.number()))
                        .p(px(2.))
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|b| b.bg(theme::hover_strong()))
                        .child(icons::close_icon())
                        .on_click(cx.listener(move |this, _, window, cx| this.close_pane(id, window, cx))),
                )
                .on_drag(dragged, drawn)
        });
        let path_bar = if is_split { None } else { self.render_path_bar(cx) };
        let highlight = self.drop_at.filter(|(pane, _)| *pane == id && cx.has_active_drag());
        let highlight = highlight.map(|(_, side)| {
            let (half, whole) = (relative(0.5), relative(1.));
            // The text below stays readable.
            let color = Rgba { a: 0.2, ..theme::accent() };
            let area = div().absolute().bg(color).border_2().border_color(theme::accent());
            match side {
                Side::Left => area.left_0().top_0().w(half).h(whole),
                Side::Right => area.right_0().top_0().w(half).h(whole),
                Side::Top => area.left_0().top_0().w(whole).h(half),
                Side::Bottom => area.left_0().bottom_0().w(whole).h(half),
                Side::Middle => area.inset_0(),
            }
        });
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            // Before the click reaches the text, so that everything else follows it.
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                if this.tab_id() != id {
                    this.activate_tab(id, window, cx);
                }
            }))
            .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<DraggedTab>, _, cx| {
                this.drag_over(id, event.event.position, event.bounds, cx)
            }))
            .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<DraggedFile>, _, cx| {
                this.drag_over(id, event.event.position, event.bounds, cx)
            }))
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                if let Some((target, side)) = this.drop_at.take() {
                    this.drop_tab(dragged.id, target, side, window, cx);
                }
            }))
            .on_drop(cx.listener(move |this, dragged: &DraggedFile, window, cx| {
                if let Some((target, side)) = this.drop_at.take() {
                    this.drop_file(dragged.path.clone(), target, side, window, cx);
                }
            }))
            .children(head)
            .children(path_bar)
            .child(div().relative().flex_1().min_h_0().child(shown))
            .children(highlight)
            .into_any_element()
    }

    fn drag_over(&mut self, id: TabId, at: Point<Pixels>, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let new = if bounds.contains(&at) {
            Some((id, Side::at(at, bounds)))
        } else {
            // Another pane may have it now.
            self.drop_at.filter(|(pane, _)| *pane != id)
        };
        if self.drop_at != new {
            self.drop_at = new;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn panes_come_and_go() {
        let [a, b, c, d] = [0, 1, 2, 3].map(TabId::new);
        let mut layout = Layout::Pane(a);
        layout.split(a, b, Side::Right);
        layout.split(b, c, Side::Top);
        assert_eq!(layout.panes(), [a, c, b]);
        layout.replace(c, d);
        assert_eq!(layout.panes(), [a, d, b]);
        *layout.share_mut(&[true]).unwrap() = 0.3;
        assert!(layout.share_mut(&[false]).is_none());
        layout.remove(a);
        assert!(matches!(&layout, Layout::Split { beside: false, share: 0.3, .. }), "{layout:?}");
        layout.remove(d);
        layout.remove(b);
        assert_eq!(layout, Layout::Pane(b), "the last one stays");
    }

    #[test]
    fn edges_snap() {
        let bounds = Bounds::new(point(px(100.), px(100.)), size(px(400.), px(200.)));
        let side = |x: f32, y: f32| Side::at(point(px(x), px(y)), bounds);
        assert_eq!([side(110., 200.), side(490., 200.)], [Side::Left, Side::Right]);
        assert_eq!([side(300., 110.), side(300., 290.)], [Side::Top, Side::Bottom]);
        assert_eq!(side(300., 200.), Side::Middle);
    }
}
