//! Opening a folder, on this computer or on the host, and the file tree that shows it.

use std::path::{Path, PathBuf};

use gpui::{
    AppContext, Context, CursorStyle, Entity, Focusable, InteractiveElement, IntoElement, MouseButton,
    ParentElement, PathPromptOptions, Pixels, Styled, Subscription, Window, div, prelude::FluentBuilder, px,
};

use crate::{
    commands::{BrowseHost, OpenFolder, ShowInTree, ToggleFileTree},
    context_menus::Clicked,
    problem::Severity,
    theme,
    tree::{FileTree, Root, TreeEvent},
    workspace::{NoticeAction, Place, Workspace},
};

pub(crate) struct Sidebar {
    pub tree: Entity<FileTree>,
    pub visible: bool,
    pub width: Pixels,
    pub resizing: bool,
    _subscriptions: [Subscription; 2],
}

impl Sidebar {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let tree = cx.new(FileTree::new);
        let events = cx.subscribe_in(&tree, window, |this, tree, event, window, cx| match event {
            TreeEvent::Open(path) if tree.read(cx).is_local() => this.open_path(path, window, cx),
            TreeEvent::Open(path) => this.open_remote(path.to_string_lossy().into_owned(), window, cx),
            TreeEvent::Failed(error) => this.remote_error("Cannot show the folder", error, cx),
            TreeEvent::Refreshed => this.refresh_git(cx),
            TreeEvent::ToggleHidden => this.toggle_hidden_files(cx),
            TreeEvent::Wanted(wish) => this.do_in_tree(*wish, window, cx),
            TreeEvent::MenuWanted(at) => this.show_context_menu(Clicked::Tree, *at, window, cx),
            TreeEvent::Left => window.focus(&this.focus_handle(cx), cx),
        });
        // Other programs may have changed something. Hosts are only asked when the user wants it.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && this.sidebar.visible {
                this.sidebar.tree.update(cx, |t, cx| {
                    if t.is_local() {
                        t.refresh(cx)
                    }
                });
            }
        });
        Sidebar {
            tree,
            visible: false,
            width: px(240.),
            resizing: false,
            _subscriptions: [events, activation],
        }
    }
}

impl Workspace {
    /// The file tree, while it is shown.
    pub fn file_tree(&self) -> Option<&Entity<FileTree>> {
        (self.sidebar.visible && !self.searching.visible).then_some(&self.sidebar.tree)
    }

    /// The folder on this computer that the window works in.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn ask_for_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        if self.connection().is_some() {
            return self.browse_host(&BrowseHost, window, cx);
        }
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Folder".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(paths))) => paths.iter().for_each(|path| this.open_folder(path, window, cx)),
                Ok(Err(error)) => {
                    let text = format!("Cannot show the file dialog: {error}");
                    this.notify(Severity::Error, text, NoticeAction::None, cx);
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Works in a folder from now on and shows its files. Open tabs stay.
    pub fn open_folder(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(error) => {
                let text = format!("Cannot open {}: {error}", path.display());
                return self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        };
        self.folder = path.clone();
        self.note_recent(path);
        self.note_session(cx);
        self.show_tree(window, cx);
        // Also if it is the same folder as before.
        self.refresh_git(cx);
    }

    pub(crate) fn show_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar.visible = true;
        self.searching.visible = false;
        self.update_tree(cx);
        window.focus(&self.sidebar.tree.focus_handle(cx), cx);
        cx.notify();
    }

    /// Makes the tree show the folder that the window works in, here or on the host.
    pub(crate) fn update_tree(&mut self, cx: &mut Context<Self>) {
        self.note_git(cx);
        if !self.sidebar.visible {
            return;
        }
        let root = self.remote_root().unwrap_or_else(|| Root::Local(self.folder.clone()));
        let current = self.current_path();
        self.sidebar.tree.update(cx, |t, cx| {
            t.set_current(current, cx);
            t.show(root, cx);
        });
    }

    /// Marks the file of the active tab in the tree.
    pub(crate) fn mark_in_tree(&mut self, cx: &mut Context<Self>) {
        let current = self.current_path();
        self.sidebar.tree.update(cx, |t, cx| t.set_current(current, cx));
    }

    pub(crate) fn saved_in_tree(&mut self, path: PathBuf, is_local: bool, cx: &mut Context<Self>) {
        self.sidebar.tree.update(cx, |t, cx| {
            if t.is_local() == is_local {
                t.note_saved(&path, cx);
            }
        });
        self.mark_in_tree(cx);
    }

    /// Shows the tree, moves the focus there, or closes it if the focus is there already.
    fn toggle_tree(&mut self, _: &ToggleFileTree, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_tree().is_some() && self.sidebar.tree.focus_handle(cx).is_focused(window) {
            self.sidebar.visible = false;
            window.focus(&self.focus_handle(cx), cx);
            cx.notify();
        } else {
            self.show_tree(window, cx);
        }
    }

    /// Whether the active file is on the computer that the window works on, inside the folder that is open.
    pub(crate) fn path_in_folder(&self) -> Option<PathBuf> {
        let is_remote = match self.active_place() {
            Place::Remote(_) => true,
            Place::Viewed(viewed) => viewed.remote.is_some(),
            Place::Local(_) | Place::New | Place::Changes(_) => false,
        };
        let root = match self.remote_root() {
            Some(root) if is_remote => root.path(),
            None if !is_remote => self.folder.clone(),
            _ => return None,
        };
        self.current_path()?.strip_prefix(root).ok().map(PathBuf::from)
    }

    fn show_in_tree(&mut self, _: &ShowInTree, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(_), Some(path)) = (self.path_in_folder(), self.current_path()) else { return };
        self.show_tree(window, cx);
        self.sidebar.tree.update(cx, |t, cx| t.reveal(path, cx));
    }

    pub(crate) fn is_tree_local(&self, cx: &gpui::App) -> bool {
        self.sidebar.tree.read(cx).is_local()
    }

    pub(crate) fn render_tree(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let shown = match self.search_panel() {
            Some(panel) => panel.clone().into_any_element(),
            None => self.file_tree()?.clone().into_any_element(),
        };
        let is_right = self.settings.tree_right;
        let edge = div()
            .w(px(5.))
            .flex_none()
            .bg(theme::panel())
            .map(|edge| if is_right { edge.border_l_1() } else { edge.border_r_1() })
            .border_color(theme::border())
            .hover(|edge| edge.bg(theme::accent()))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.sidebar.resizing = true));
        let files = div().flex_1().min_w_0().child(shown);
        let side = div().flex_none().w(self.sidebar.width).h_full().flex();
        Some(if is_right { side.child(edge).child(files) } else { side.child(files).child(edge) })
    }

    pub(crate) fn folder_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(Self::ask_for_folder))
            .on_action(cx.listener(Self::toggle_tree))
            .on_action(cx.listener(Self::show_in_tree))
    }
}
