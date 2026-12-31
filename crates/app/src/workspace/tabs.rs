//! Tabs: adding, showing, moving, and what is in each of them.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use editor::Editor;
use gpui::{
    AnyElement, App, Context, Entity, Focusable, IntoElement, MouseButton, MouseDownEvent, Window, div,
    prelude::*, px,
};
use text::Buffer;

use super::{PREVIEW, Place, Tab, TabId, Workspace, git::CHANGES, name, split};
use crate::{
    context_menus::Clicked,
    editor_view::{AT_ONCE, EditorEvent, EditorView},
    file::{self},
    icons,
    theme::{self},
    viewer::{Far, Viewer},
    workspace::extensions::Viewed,
    workspace::split::DraggedTab,
};

impl Workspace {
    pub(super) fn add_tab(&mut self, file: Place, text: Buffer, window: &mut Window, cx: &mut Context<Self>) {
        let id = TabId(self.next_id);
        self.next_id += 1;
        let editor = cx.new(|cx| EditorView::new(Editor::new(text), cx));
        editor.update(cx, |e, cx| {
            self.settings.apply_to(e);
            e.set_zoom(self.zoom, cx);
        });
        let changes = cx.subscribe_in(&editor, window, move |this, _, event, window, cx| match event {
            EditorEvent::Changed => {
                let Some(index) = this.index(id) else { return };
                this.update_dirty(id, cx);
                this.text_changed(id, cx);
                this.save_soon(id, cx);
                this.note_unsaved(cx);
                if index == this.active {
                    this.refresh_matches(cx);
                }
                cx.notify();
            }
            EditorEvent::MenuWanted(at) => this.show_context_menu(Clicked::Text, *at, window, cx),
            EditorEvent::Reveal(_) => {}
        });
        let title = match &file {
            Place::Local(file) => name(&file.path),
            Place::Remote(file) => name(Path::new(&file.path)),
            Place::Viewed(viewed) if viewed.is_folder => {
                format!("{}: {}", viewed.extension_name, name(&viewed.path))
            }
            Place::Viewed(viewed) => {
                let path = viewed.remote.as_ref().map_or(&*viewed.path, |(_, path)| Path::new(path));
                format!("{}{}", name(path), if viewed.is_preview { PREVIEW } else { "" })
            }
            Place::Changes(path) => format!("{}{CHANGES}", name(path)),
            Place::New => {
                self.untitled += 1;
                format!("Untitled-{}", self.untitled)
            }
        };
        let saved = editor.read(cx).editor().snapshot();
        // It may be the only one of a large file.
        let first_line: String = saved.rope().line(0).chars().take(1000).collect();
        let language = match &file {
            Place::Local(file) => file::language_of(&file.path, &first_line),
            Place::Remote(file) => file::language_of(Path::new(&file.path), &first_line),
            Place::New | Place::Viewed(_) | Place::Changes(_) => "plaintext",
        };
        editor.update(cx, |e, cx| e.set_language(language, cx));
        let dirty = (saved.version(), false);
        let mut changes = vec![changes];
        let viewer = if let Place::Viewed(viewed) = &file {
            editor.update(cx, |e, _| e.read_only = true);
            let (name, path) = (viewed.extension_name.clone(), viewed.path.clone());
            let far = viewed.far.clone();
            let viewer = cx.new(|cx| Viewer::new(name, path, editor.clone(), window, cx));
            if let Some(far) = far {
                viewer.update(cx, |viewer, _| viewer.set_far(far));
            }
            changes.push(cx.subscribe_in(&viewer, window, move |this, _, event, window, cx| {
                this.viewer_event(id, event, window, cx)
            }));
            Some(viewer)
        } else {
            None
        };
        self.tabs.push(Tab {
            id,
            file,
            title,
            language,
            editor,
            viewer,
            helper: None,
            saved,
            dirty,
            cannot_save: false,
            saving: None,
            waiting: None,
            _changes: changes,
        });
        if let Some(path) = self.tabs[self.tabs.len() - 1].path().map(PathBuf::from) {
            self.note_recent(path);
        }
        self.activate(self.tabs.len() - 1, window, cx);
        self.start_viewer(id, window, cx);
        self.find_helper(id, true, window, cx);
    }

    /// Notices whether a text differs from what was saved, also when undo leads back to that.
    pub(super) fn update_dirty(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        let tab = &mut self.tabs[index];
        let text = tab.editor.read(cx).editor().snapshot();
        let version = text.version();
        if tab.dirty.0 == version {
            return;
        }
        let may_be_same = text.len() == tab.saved.len();
        if !may_be_same || text.len() <= AT_ONCE {
            tab.dirty = (version, !may_be_same || text.rope() != tab.saved.rope());
            return;
        }
        // Until a large text is compared, it counts as changed, which loses nothing.
        tab.dirty = (version, true);
        let saved = tab.saved.clone();
        let saved_version = saved.version();
        let comparing = cx.background_spawn(async move { text.rope() == saved.rope() });
        cx.spawn(async move |this, cx| {
            let is_same = comparing.await;
            let _ = this.update(cx, |this, cx| {
                let Some(index) = this.index(id) else { return };
                let tab = &mut this.tabs[index];
                if is_same && tab.dirty.0 == version && tab.saved.version() == saved_version {
                    tab.dirty.1 = false;
                    this.note_unsaved(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The tab of a text, by its file.
    pub(crate) fn find_text(&self, is_it: impl Fn(&Place) -> bool) -> Option<TabId> {
        self.tabs.iter().find(|tab| is_it(&tab.file)).map(|tab| tab.id)
    }

    pub(crate) fn text_of(&self, id: TabId, cx: &App) -> Option<String> {
        self.index(id).map(|index| self.tabs[index].editor.read(cx).text())
    }

    /// Changes a part of a text, given in bytes, as if the user had done it.
    pub(crate) fn replace_in(&mut self, id: TabId, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        if let Some(index) = self.index(id) {
            self.tabs[index].editor.update(cx, |view, cx| view.update(cx, |e| e.replace(range, new)));
        }
    }

    pub(crate) fn go_to_start(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(index) = self.index(id) {
            let start = vec![editor::Selection::cursor(0)];
            self.tabs[index].editor.update(cx, |view, cx| {
                view.update(cx, |e| {
                    e.select(start);
                    vec![]
                })
            });
        }
    }

    /// Opens a file in a tab that is not on screen, unless it is already.
    pub(crate) fn open_behind(
        &mut self,
        file: Place,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabId {
        let (active, mut before) = (self.tab_id(), self.layout.clone());
        self.show_opened_here(file, Buffer::new(text), window, cx);
        let new = self.tab_id();
        // An unused empty file goes away when another is opened.
        before.panes().into_iter().filter(|id| self.index(*id).is_none()).for_each(|id| before.remove(id));
        if let Some(index) = self.index(active) {
            self.layout = before;
            self.active = index;
        }
        new
    }

    /// The file and view of a tab that an extension shows.
    pub(crate) fn viewed(&self, id: TabId) -> Option<(&Viewed, &Entity<Viewer>)> {
        let tab = &self.tabs[self.index(id)?];
        if let Place::Viewed(viewed) = &tab.file { tab.viewer.as_ref().map(|v| (viewed, v)) } else { None }
    }

    /// The tabs that this extension shows files in, or any extension.
    pub(crate) fn viewed_tabs(&self, extension: Option<&str>) -> Vec<TabId> {
        let of = |tab: &Tab| match &tab.file {
            Place::Viewed(viewed) => extension.is_none_or(|id| viewed.extension == id),
            _ => tab.helper.as_deref().is_some_and(|helper| extension.is_some_and(|id| helper == id)),
        };
        self.tabs.iter().filter(|t| of(t)).map(|t| t.id).collect()
    }

    /// The extension and view of any tab that has one.
    pub(crate) fn shown_with(&self, id: TabId) -> Option<(String, Entity<Viewer>)> {
        let tab = &self.tabs[self.index(id)?];
        let extension = match &tab.file {
            Place::Viewed(viewed) => &viewed.extension,
            _ => tab.helper.as_ref()?,
        };
        Some((extension.clone(), tab.viewer.clone()?))
    }

    /// The path of a text on this computer, or its connection and path there.
    pub(crate) fn place_of(&self, id: TabId) -> Option<&Place> {
        self.index(id).map(|index| &self.tabs[index].file)
    }

    pub(crate) fn text_tabs(&self) -> Vec<TabId> {
        let is_text = |tab: &&Tab| matches!(tab.file, Place::Local(_) | Place::Remote(_));
        self.tabs.iter().filter(is_text).map(|tab| tab.id).collect()
    }

    /// Shows a text with the help of an extension, or as it is.
    pub(crate) fn set_helper(
        &mut self,
        id: TabId,
        helper: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index(id) else { return };
        let tab = &mut self.tabs[index];
        if let Some(viewer) = tab.viewer.take() {
            viewer.update(cx, |viewer, cx| viewer.close(cx));
        }
        tab.helper = None;
        if let Some((extension, name)) = helper {
            let path = match &tab.file {
                Place::Local(file) => file.path.clone(),
                // It only counts what it is called.
                Place::Remote(file) => PathBuf::from(&file.path),
                Place::New | Place::Viewed(_) | Place::Changes(_) => return,
            };
            let is_remote = matches!(tab.file, Place::Remote(_));
            let editor = tab.editor.clone();
            let viewer = cx.new(|cx| Viewer::new(name, path, editor, window, cx));
            if is_remote {
                let fetch = std::sync::Arc::new(|_: &str| Err("it is on a host".to_owned()));
                viewer.update(cx, |viewer, _| viewer.set_far(Far { names: vec![], fetch, top: None }));
            }
            tab._changes.push(cx.subscribe_in(&viewer, window, move |this, _, event, window, cx| {
                this.viewer_event(id, event, window, cx)
            }));
            tab.viewer = Some(viewer);
            tab.helper = Some(extension);
            self.start_viewer(id, window, cx);
        }
        if self.tab_id() == id {
            window.focus(&self.editor().focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// Which text commands change: that of the cell that is typed in, or that of the tab. None if no cell is.
    pub(super) fn text_to_change(&self, window: &Window, cx: &App) -> Option<Entity<EditorView>> {
        match self.active_viewer().and_then(|viewer| viewer.read(cx).notebook()) {
            Some(notebook) => notebook.read(cx).typed_in(window, cx),
            None => Some(self.editor().clone()),
        }
    }

    pub(crate) fn active_viewer(&self) -> Option<&Entity<Viewer>> {
        self.tab().viewer.as_ref()
    }

    pub(crate) fn title_of(&self, id: TabId) -> Option<String> {
        self.index(id).map(|index| self.tabs[index].title.clone())
    }

    /// What shows a tab, which is an extension's view or the text.
    pub(crate) fn view_of(&self, id: TabId) -> Option<AnyElement> {
        let tab = &self.tabs[self.index(id)?];
        Some(match &tab.viewer {
            Some(viewer) => viewer.clone().into_any_element(),
            None => tab.editor.clone().into_any_element(),
        })
    }

    /// The next tab after the active one that is not on screen.
    pub(crate) fn next_hidden(&self) -> Option<TabId> {
        let after = self.tabs.iter().cycle().skip(self.active + 1).take(self.tabs.len());
        after.map(|tab| tab.id).find(|id| !self.layout.has(*id))
    }

    pub(crate) fn activate_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.index(id) {
            self.activate(index, window, cx);
        }
    }

    /// Moves a tab in the row to where another one is.
    fn move_tab(&mut self, id: TabId, to: TabId, cx: &mut Context<Self>) {
        let active = self.tab_id();
        if let (Some(from), Some(to)) = (self.index(id), self.index(to)) {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to, tab);
            self.active = self.index(active).unwrap_or(0);
            cx.notify();
        }
    }

    /// Goes to a tab. If it is not on screen, it replaces the active one there.
    pub(super) fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.tabs[index].id;
        if !self.layout.has(id) {
            // The active one before may be gone from the screen already.
            let before = self.tabs.get(self.active).map(|tab| tab.id).filter(|id| self.layout.has(*id));
            let before = before.unwrap_or_else(|| self.layout.panes()[0]);
            self.layout.replace(before, id);
        }
        self.active = index;
        for tab in &self.tabs {
            if let Some(viewer) = tab.viewer.as_ref().filter(|_| !self.layout.has(tab.id)) {
                viewer.update(cx, |v, cx| v.rest(window, cx));
            }
        }
        window.focus(&self.editor().focus_handle(cx), cx);
        self.refresh_matches(cx);
        self.mark_in_tree(cx);
        self.note_session(cx);
        self.note_git(cx);
        // The text of a preview may have been saved meanwhile.
        self.refresh_viewers(window, cx);
        let all: Vec<_> = self.tabs.iter().map(|tab| tab.id).collect();
        if let Some(written) = self.when_written(&all, cx) {
            cx.spawn_in(window, async move |this, cx| {
                written.await;
                let _ = this.update_in(cx, |this, window, cx| this.refresh_viewers(window, cx));
            })
            .detach();
        }
    }

    pub(crate) fn active_place(&self) -> &Place {
        &self.tab().file
    }

    pub(super) fn step_tab(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.active as isize + by).rem_euclid(self.tabs.len() as isize);
        self.activate(next as usize, window, cx);
    }

    pub(super) fn set_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        tab.set_language(language, cx);
        cx.notify();
    }

    pub(super) fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tabs = self.tabs.iter().enumerate().map(|(i, tab)| {
            let id = tab.id;
            let (drawing, color) =
                icons::of_file(Path::new(tab.title.trim_end_matches(PREVIEW).trim_end_matches(CHANGES)));
            // A dot stands for unsaved changes, until the mouse comes to close the tab.
            let is_dirty = tab.dirty.1;
            let dot = div().absolute().inset_0().flex().items_center().justify_center();
            let dot = dot.child(div().size(px(8.)).rounded_full().bg(theme::accent()));
            let is_quiet = is_dirty || i != self.active;
            let cross = div().when(is_quiet, |cross| cross.invisible());
            let close = div()
                .id(("close", id.0))
                .relative()
                .p(px(2.))
                .rounded_sm()
                .hover(|b| b.bg(theme::hover_strong()))
                .when(is_dirty, |close| close.child(dot.group_hover("tab", |dot| dot.invisible())))
                .child(cross.group_hover("tab", |cross| cross.visible()).child(icons::close_icon()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_tabs(vec![id], window, cx);
                }));
            div()
                .id(("tab", id.0))
                .group("tab")
                .flex_none()
                .flex()
                .items_center()
                .relative()
                .gap_2()
                .pl_3()
                .pr_2()
                .h_full()
                .cursor_pointer()
                .border_r_1()
                .border_color(theme::border())
                // The active one is open to the text below.
                .when(i == self.active, |t| {
                    let line = div().absolute().top_0().left_0().right_0().h(px(2.)).bg(theme::accent());
                    t.bg(theme::background()).child(line)
                })
                .when(i != self.active, |t| {
                    t.border_b_1().text_color(theme::muted()).hover(|t| t.bg(theme::hover()))
                })
                .child(icons::icon(drawing, theme::scaled(15.), color))
                .child(tab.title.clone())
                .child(close)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(index) = this.index(id) {
                        this.activate(index, window, cx);
                    }
                }))
                .on_drag(DraggedTab { id, title: tab.title.clone().into() }, split::drawn)
                .drag_over::<DraggedTab>(|tab, _, _, _| tab.bg(theme::selection()))
                .on_drop(
                    cx.listener(move |this, dragged: &DraggedTab, _, cx| this.move_tab(dragged.id, id, cx)),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| this.close_tabs(vec![id], window, cx)),
                )
                // The commands in the menu are about the active tab, so this one becomes it.
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.activate_tab(id, window, cx);
                        this.show_context_menu(Clicked::Tab, event.position, window, cx);
                    }),
                )
        });
        let tabs: Vec<_> = tabs.collect();
        div()
            .id("tabs")
            .flex_none()
            .h(theme::scaled(36.))
            .flex()
            .overflow_x_scroll()
            .bg(theme::panel())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.show_context_menu(Clicked::TabRow, event.position, window, cx)
                }),
            )
            .children(tabs)
            .child(div().flex_1().h_full().border_b_1().border_color(theme::border()))
    }
}
