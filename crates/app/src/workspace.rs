//! The window: open files in tabs, and their status.

mod actions;
mod address;
pub(crate) mod assistant;
mod auto_save;
pub(crate) mod extensions;
pub(crate) mod find;
pub(crate) mod folder;
pub(crate) mod form_files;
pub(crate) mod frame;
pub(crate) mod panels;
pub(crate) mod remote;
pub(crate) mod split;
pub(crate) mod start;

mod closing;
mod copies;
mod data;
mod downloads;
mod git;
mod lists;
mod notices;
mod opening;
mod options;
mod path_bar;
mod previews;
mod recovery;
mod repository;
mod saving;
mod searching;
mod session;
mod shortcuts;
mod status_bar;
mod tabs;
mod tree_files;
mod zen;

pub use data::{data_folder, take_old_data};
use notices::Notice;
pub(crate) use notices::NoticeAction;

use std::path::{Path, PathBuf};

use futures::{channel::oneshot, future::Shared};
use gpui::{
    Action, App, Context, Entity, FocusHandle, Focusable, IntoElement, MouseButton, Render, Subscription,
    Window, div, prelude::*, px,
};
use text::{Buffer, Snapshot};

use crate::{
    editor_view::EditorView,
    file::FileOnDisk,
    menu::OpenMenu,
    picker::Picker,
    preferences::Preferences,
    settings::Settings,
    shortcuts::Command,
    ssh::RemoteFile,
    theme::{self, Theme},
    tree::{Entry, Root},
    unsaved::Unsaved,
    viewer::Viewer,
    workspace::address::Address,
    workspace::assistant::{Assistant, Chosen},
    workspace::extensions::{Extensions, Step, Viewed},
    workspace::find::FindBar,
    workspace::folder::Sidebar,
    workspace::form_files::NewIn,
    workspace::panels::Panels,
    workspace::remote::Remote,
    workspace::searching::Searching,
    workspace::split::{Expected, Layout, Side},
    workspace::tree_files::{Carried, Naming, Removal},
};

/// Tells the tab of a preview from the one with the text.
const PREVIEW: &str = " (preview)";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(usize);

impl TabId {
    #[cfg(test)]
    pub(crate) fn new(number: usize) -> Self {
        TabId(number)
    }

    pub(crate) fn number(self) -> usize {
        self.0
    }
}

/// Where a tab's text is saved.
pub(crate) enum Place {
    /// Nowhere yet.
    New,
    Local(FileOnDisk),
    Remote(RemoteFile),
    /// Shown by an extension, and never written.
    Viewed(Viewed),
    /// What differs from the last commit in the file with this path. Never written either.
    Changes(PathBuf),
}

/// The end of a save, for everyone who waits for it.
type Saving = Shared<oneshot::Receiver<bool>>;

struct Tab {
    id: TabId,
    file: Place,
    title: String,
    language: &'static str,
    /// With a viewer, this has the text of its pages and is not shown.
    editor: Entity<EditorView>,
    viewer: Option<Entity<Viewer>>,
    /// The extension that helps to change the text. The text is that of the file then.
    helper: Option<String>,
    /// The text that is on disk.
    saved: Snapshot,
    /// Whether a version of the text differs from what was saved.
    dirty: (u64, bool),
    /// The last try failed, so nothing is saved again without being asked to.
    cannot_save: bool,
    /// While the file is being written: whether that worked, once it is done.
    saving: Option<Saving>,
    /// The same for a save that waits for work on the text.
    waiting: Option<Saving>,
    _changes: Vec<Subscription>,
}

impl Tab {
    /// Only for files on this computer.
    fn path(&self) -> Option<&Path> {
        match &self.file {
            Place::Local(file) => Some(&file.path),
            Place::Viewed(Viewed { path, remote: None, is_folder: false, .. }) => Some(path),
            _ => None,
        }
    }

    fn set_language(&mut self, language: &'static str, cx: &mut App) {
        self.language = language;
        self.editor.update(cx, |e, cx| e.set_language(language, cx));
    }

    fn mark_saved(&mut self, text: Snapshot) {
        self.dirty = (text.version(), false);
        self.saved = text;
    }
}

/// What the list in the middle of the window is choosing.
pub(crate) enum Picking {
    Command(Vec<Box<dyn Action>>),
    /// The command that gets another shortcut, and then its new keys.
    CommandToChange(Vec<Command>),
    Keys(Command),
    File(Vec<PathBuf>),
    /// Files that differ from the last commit.
    Changed(Vec<(PathBuf, crate::git::Kind)>),
    Language,
    /// Ways to indent: how many spaces, and whether they are tabs.
    Indentation(Vec<(usize, bool)>),
    /// The theme from before, since the selected one shows at once.
    Theme(&'static Theme),
    Line,
    /// Models, and why some are not available.
    Model(Vec<Result<Chosen, String>>),
    /// Extensions by id. The item after them adds one from a folder.
    Extension(Vec<String>),
    ExtensionStep(String, Vec<Step>),
    /// A folder, and the extensions that can start files there: the id, and which of its files.
    NewFile(NewIn, Vec<(String, usize)>),
    /// What a model should do with the selection.
    Instruction,
    /// Saved hosts. The items after them add one, and open the file that they are in.
    Host(Vec<String>),
    /// A folder on the host and the paths of files in it.
    RemoteFile(String, Vec<String>),
    /// Something on the host by its address.
    Address(Box<Address>),
    /// The name of something in the tree.
    TreeName(Naming),
    /// Whether something in the tree should really go, and in which ways it can.
    TreeDelete(Root, Entry, Vec<Removal>),
}

struct OpenPicker {
    view: Entity<Picker>,
    picking: Picking,
    before: Option<FocusHandle>,
    _events: Subscription,
}

pub struct Workspace {
    /// Never empty.
    tabs: Vec<Tab>,
    active: usize,
    /// The tabs on screen, which the active one always is among.
    pub(crate) layout: Layout,
    /// The pane and its side that something is dragged over.
    pub(crate) drop_at: Option<(TabId, Side)>,
    pub(crate) expected: Option<Expected>,
    next_id: usize,
    untitled: usize,
    closed: Vec<PathBuf>,
    recent: Vec<PathBuf>,
    recent_file: Option<PathBuf>,
    settings_file: Option<PathBuf>,
    shortcuts_file: Option<PathBuf>,
    /// The Python for notebooks, by host.
    pub(crate) pythons: serde_json::Map<String, serde_json::Value>,
    settings: Settings,
    /// Waits for a pause in typing.
    saving_soon: Option<gpui::Task<()>>,
    /// The settings dialog, and what had the focus before.
    preferences: Option<(Entity<Preferences>, Option<FocusHandle>, Subscription)>,
    pub(crate) folder: PathBuf,
    pub(crate) find: FindBar,
    pub(crate) menu: Option<OpenMenu>,
    picker: Option<OpenPicker>,
    pub(crate) panels: Panels,
    pub(crate) sidebar: Sidebar,
    pub(crate) searching: Searching,
    pub(crate) git: git::Git,
    session: Option<session::Session>,
    recovery: recovery::Recovery,
    zen: Option<zen::Zen>,
    /// Files that were copied or cut in the tree.
    carried: Option<Carried>,
    pub(crate) assistant: Assistant,
    pub(crate) remote: Remote,
    pub(crate) zoom: f32,
    pub(crate) always_own_frame: bool,
    /// Questions about unsaved changes are being asked.
    closing: bool,
    /// The question on screen, and what had the focus before.
    question: Option<(Entity<Unsaved>, Option<FocusHandle>)>,
    pub(crate) extensions: Extensions,
    _activation: Subscription,
    notices: Vec<Notice>,
    next_notice: usize,
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor().focus_handle(cx)
    }
}

impl Workspace {
    /// Without a file, starts with an empty text. `folder` is where files are looked for.
    pub fn new(
        opened: Option<(FileOnDisk, String)>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_quit(window, cx)).unwrap_or(true)
        });
        let find = FindBar::new(cx);
        let assistant = Assistant::new(cx);
        let sidebar = Sidebar::new(window, cx);
        let searching = Searching::new(window, cx);
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_viewers(window, cx);
                this.refresh_git(cx);
            } else {
                this.save_when_leaving(cx);
            }
        });
        let mut workspace = Workspace {
            tabs: vec![],
            active: 0,
            layout: Layout::Pane(TabId(0)),
            drop_at: None,
            expected: None,
            next_id: 0,
            untitled: 0,
            closed: vec![],
            recent: vec![],
            recent_file: None,
            settings_file: None,
            shortcuts_file: None,
            pythons: Default::default(),
            settings: Settings::default(),
            saving_soon: None,
            preferences: None,
            folder,
            find,
            menu: None,
            picker: None,
            panels: Panels::default(),
            sidebar,
            searching,
            git: Default::default(),
            session: None,
            recovery: Default::default(),
            zen: None,
            carried: None,
            assistant,
            remote: Remote::default(),
            zoom: 1.,
            always_own_frame: false,
            closing: false,
            question: None,
            extensions: Extensions::default(),
            _activation: activation,
            notices: vec![],
            next_notice: 0,
        };
        let (file, text) =
            opened.map_or((Place::New, String::new()), |(file, text)| (Place::Local(file), text));
        workspace.add_tab(file, Buffer::new(&text), window, cx);
        workspace
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub(crate) fn tab_id(&self) -> TabId {
        self.tab().id
    }

    pub(crate) fn title(&self) -> &str {
        &self.tab().title
    }

    pub(crate) fn tabs_editor(&self, id: TabId) -> Option<Entity<EditorView>> {
        self.index(id).map(|i| self.tabs[i].editor.clone())
    }

    fn index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub fn editor(&self) -> &Entity<EditorView> {
        &self.tab().editor
    }

    pub fn active_path(&self) -> Option<&Path> {
        self.tab().path()
    }

    /// Where the active file is, here or on the host.
    pub(crate) fn current_path(&self) -> Option<PathBuf> {
        match &self.tab().file {
            Place::Local(file) => Some(file.path.clone()),
            Place::Remote(file) => Some(file.path.clone().into()),
            Place::Viewed(Viewed { remote: Some((_, path)), .. }) => Some(path.into()),
            Place::Viewed(viewed) => Some(viewed.path.clone()),
            Place::Changes(path) => Some(path.clone()),
            Place::New => None,
        }
    }

    pub fn language(&self) -> &'static str {
        self.tab().language
    }

    /// The titles of all tabs, with a dot on those that have unsaved changes.
    pub fn titles(&self) -> Vec<String> {
        self.tabs.iter().map(|t| format!("{}{}", t.title, if t.dirty.1 { " •" } else { "" })).collect()
    }

    /// The text of the first tab with this title.
    pub fn text_titled(&self, title: &str, cx: &App) -> Option<String> {
        self.tabs.iter().find(|tab| tab.title == title).and_then(|tab| self.text_of(tab.id, cx))
    }

    pub fn is_dirty(&self) -> bool {
        self.tab().dirty.1
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.render_panes(cx);
        let is_unused = self.layout.panes().len() == 1
            && matches!(self.tab().file, Place::New)
            && self.active_viewer().is_none();
        let is_unused = is_unused && self.editor().read(cx).editor().buffer().is_empty();
        let start = is_unused.then(|| self.render_start(window, cx));
        let mark = if self.is_dirty() { "• " } else { "" };
        window.set_window_title(&format!("{mark}{} – Tintwell", self.tab().title));
        let notices: Vec<_> = self.notices.iter().map(|n| self.notice(n, cx)).collect();
        let picker = self.picker.as_ref().map(|open| {
            // Clicking elsewhere closes the list.
            let dismiss = cx.listener(|this: &mut Self, _: &gpui::MouseDownEvent, window, cx| {
                if let Some(before) = this.take_picker(cx).and_then(|p| p.before) {
                    window.focus(&before, cx);
                }
                cx.notify();
            });
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(60.))
                .occlude()
                .on_mouse_down(MouseButton::Left, dismiss)
                .child(open.view.clone())
        });
        let question = self.question().map(|view| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .bg(theme::shade())
                .occlude()
                .child(view.clone())
        });
        let preferences = self.preferences().map(|view| {
            let close =
                cx.listener(|this, _: &gpui::MouseDownEvent, window, cx| this.close_settings(window, cx));
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .bg(theme::shade())
                .occlude()
                .child(div().absolute().inset_0().on_mouse_down(MouseButton::Left, close))
                .child(view.clone())
        });
        // Commands must wait until the question is answered or the settings are closed.
        let is_zen = self.is_zen();
        let tree = self.render_tree(cx).map(IntoElement::into_any_element);
        let (left, right) = if self.settings.tree_right { (None, tree) } else { (tree, None) };
        let root = match question.is_some() || preferences.is_some() {
            true => div(),
            false => Self::actions(div().key_context("Workspace"), cx),
        };
        root.relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::background())
            .text_color(theme::text())
            .font(theme::window_font())
            .text_size(px(theme::window_font_size()))
            .when(self.has_own_frame(window) && !window.is_maximized(), |root| {
                root.border_1().border_color(theme::border())
            })
            .when(!is_zen, |root| root.children(self.render_menu_bar(window, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(is_zen, |middle| middle.justify_center())
                    .children(left)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(is_zen, |text| text.max_w(theme::scaled(zen::WIDTH)).pt_4())
                            .flex()
                            .flex_col()
                            .when(!is_zen, |text| text.child(self.render_tabs(cx)))
                            .children(self.render_find(cx))
                            .child(div().relative().flex_1().min_h_0().child(shown).children(start))
                            .children(self.render_edit_bar(cx))
                            .children(self.render_terminals(cx)),
                    )
                    .children(self.render_assistant(cx))
                    .children(right),
            )
            .when(self.settings.status_bar && !is_zen, |root| root.child(self.status(cx)))
            .child(
                div()
                    .absolute()
                    .right_4()
                    .bottom(theme::scaled(36.))
                    .w(px(420.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(notices),
            )
            .children(picker)
            .children(self.render_menu_layer(window, cx))
            .children(preferences)
            .children(question)
            .children(self.render_window_edges(window))
    }
}

/// The folder of a file, starting with `~` if it is in the user's own.
fn short_folder(path: &Path) -> String {
    let folder = path.parent().unwrap_or(path);
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    match home.as_deref().and_then(|home| folder.strip_prefix(home).ok()) {
        Some(inside) => Path::new("~").join(inside).display().to_string(),
        None => folder.display().to_string(),
    }
}

pub(crate) fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
