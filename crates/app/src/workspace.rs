//! The window: open files in tabs, and their status.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

use editor::Editor;
use futures::channel::oneshot;
use gpui::{
    Action, AnyElement, App, ClipboardItem, Context, Entity, FocusHandle, Focusable, IntoElement,
    MouseButton, PathPromptOptions, Render, SharedString, Subscription, Task, Window, div, prelude::*, px,
};
use text::{Author, Buffer, Edit, Snapshot, StepId};

use crate::{
    assistant::{Assistant, Chosen},
    commands::*,
    editor_view::{EditorEvent, EditorView, Redo, Undo},
    extensions::{Extensions, Step, Then, Viewed},
    file::{self, FileError, FileOnDisk, LANGUAGES},
    find::FindBar,
    folder::Sidebar,
    form_files::NewIn,
    icons,
    menu::OpenMenu,
    panels::Panels,
    picker::{Picker, PickerEvent, PickerItem},
    preferences::{self, Preferences, PreferencesEvent},
    problem::Severity,
    remote::Remote,
    settings::{self, Settings},
    split::{self, DraggedTab, Expected, Layout, Side},
    ssh::{Connection, Opened, RemoteFile, SshError},
    theme::{self, Theme},
    unsaved::{Answer, Unsaved, UnsavedFile},
    viewer::Viewer,
};

const ZOOM_STEP: f32 = 1.1;
/// Tells the tab of a preview from the one with the text.
const PREVIEW: &str = " (preview)";
const RECENT_LIMIT: usize = 50;
/// Enough for large projects, while a home folder does not take forever.
const FILE_LIMIT: usize = 50_000;

struct Notice {
    id: usize,
    severity: Severity,
    text: SharedString,
    action: NoticeAction,
}

pub(crate) enum NoticeAction {
    /// Offers to add an extension by its id.
    AddExtension(String, Then),
    /// Offers to save a tab over a file that another program changed.
    Overwrite(TabId),
    /// Goes away by itself after logging in.
    Login,
    /// Offers to log in again.
    Reconnect(String),
    /// Offers to remember a host.
    SaveHost(String),
    /// Offers to undo an edit by a model although the user worked on the same text.
    UndoAnyway(TabId, StepId),
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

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
    _changes: Vec<Subscription>,
}

impl Tab {
    /// Only for files on this computer.
    fn path(&self) -> Option<&Path> {
        match &self.file {
            Place::Local(file) => Some(&file.path),
            Place::Viewed(Viewed { path, remote: None, .. }) => Some(path),
            _ => None,
        }
    }

    fn set_language(&mut self, language: &'static str, cx: &mut App) {
        self.language = language;
        self.editor.update(cx, |e, cx| e.set_language(language, cx));
    }

    fn update_dirty(&mut self, cx: &App) {
        let text = self.editor.read(cx).editor().snapshot();
        if self.dirty.0 != text.version() {
            // Comparing the text notices when undo leads back to what was saved.
            let same = text.len() == self.saved.len() && text.rope() == self.saved.rope();
            self.dirty = (text.version(), !same);
        }
    }

    fn mark_saved(&mut self, text: Snapshot) {
        self.dirty = (text.version(), false);
        self.saved = text;
    }
}

/// What the list in the middle of the window is choosing.
pub(crate) enum Picking {
    Command(Vec<Box<dyn Action>>),
    File(Vec<PathBuf>),
    Language,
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
    /// A folder on the host and names or paths in it.
    RemoteFolder(String, Vec<String>),
    /// Where to save a text on the host.
    RemotePlace(oneshot::Sender<String>),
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
    /// The Python for notebooks, by host.
    pub(crate) pythons: serde_json::Map<String, serde_json::Value>,
    settings: Settings,
    /// The settings dialog, and what had the focus before.
    preferences: Option<(Entity<Preferences>, Option<FocusHandle>, Subscription)>,
    pub(crate) folder: PathBuf,
    pub(crate) find: FindBar,
    pub(crate) menu: Option<OpenMenu>,
    picker: Option<OpenPicker>,
    pub(crate) panels: Panels,
    pub(crate) sidebar: Sidebar,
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
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_viewers(window, cx);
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
            pythons: Default::default(),
            settings: Settings::default(),
            preferences: None,
            folder,
            find,
            menu: None,
            picker: None,
            panels: Panels::default(),
            sidebar,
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
        workspace.add_tab(file, &text, window, cx);
        workspace
    }

    /// Remembers opened files in this file, for the next time.
    pub fn remember_recent_in(&mut self, path: PathBuf) {
        let read = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        self.recent = read.unwrap_or_default();
        self.recent_file = Some(path);
        if let Some(path) = self.tab().path().map(Into::into) {
            self.note_recent(path);
        }
    }

    pub(crate) fn note_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT_LIMIT);
        if let Some(file) = &self.recent_file {
            // Losing this list is no reason to bother anyone.
            let _ = file.parent().map(std::fs::create_dir_all);
            let _ = serde_json::to_vec(&self.recent).map(|json| std::fs::write(file, json));
        }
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

    /// Changes what an open list chooses, unless another one was opened in the meantime.
    pub(crate) fn set_picking(&mut self, view: &Entity<Picker>, picking: Picking) -> bool {
        let open = self.picker.as_mut().filter(|p| p.view == *view);
        open.map(|open| open.picking = picking).is_some()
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

    pub fn picker(&self) -> Option<&Entity<Picker>> {
        self.picker.as_ref().map(|p| &p.view)
    }

    /// What the notices on screen say.
    pub fn notices(&self) -> impl Iterator<Item = &str> {
        self.notices.iter().map(|n| n.text.as_ref())
    }

    pub fn is_dirty(&self) -> bool {
        self.tab().dirty.1
    }

    fn add_tab(&mut self, file: Place, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = TabId(self.next_id);
        self.next_id += 1;
        let editor = cx.new(|cx| EditorView::new(Editor::new(Buffer::new(text)), cx));
        editor.update(cx, |e, cx| {
            e.line_numbers = self.settings.line_numbers;
            e.set_tab_size(self.settings.tab_size);
            e.set_zoom(self.zoom, cx);
        });
        let changes = cx.subscribe_in(&editor, window, move |this, _, event, window, cx| match event {
            EditorEvent::Changed(..) => {
                let Some(index) = this.index(id) else { return };
                this.tabs[index].update_dirty(cx);
                this.text_changed(id, cx);
                if index == this.active {
                    this.refresh_matches(cx);
                }
                cx.notify();
            }
            EditorEvent::MenuWanted(at) => this.show_context_menu(*at, window, cx),
            EditorEvent::Reveal(_) => {}
        });
        let title = match &file {
            Place::Local(file) => name(&file.path),
            Place::Remote(file) => name(Path::new(&file.path)),
            Place::Viewed(viewed) => {
                let path = viewed.remote.as_ref().map_or(&*viewed.path, |(_, path)| Path::new(path));
                format!("{}{}", name(path), if viewed.is_preview { PREVIEW } else { "" })
            }
            Place::New => {
                self.untitled += 1;
                format!("Untitled-{}", self.untitled)
            }
        };
        let saved = editor.read(cx).editor().snapshot();
        let language = match &file {
            Place::Local(file) => file::language_of(&file.path, text),
            Place::Remote(file) => file::language_of(Path::new(&file.path), text),
            Place::New | Place::Viewed(_) => "plaintext",
        };
        editor.update(cx, |e, cx| e.set_language(language, cx));
        let dirty = (saved.version(), false);
        let mut changes = vec![changes];
        let viewer = if let Place::Viewed(viewed) = &file {
            editor.update(cx, |e, _| e.read_only = true);
            let (name, path) = (viewed.extension_name.clone(), viewed.path.clone());
            let beside = viewed.beside.clone();
            let viewer = cx.new(|cx| Viewer::new(name, path, editor.clone(), window, cx));
            if let Some((names, fetch)) = beside {
                viewer.update(cx, |viewer, _| viewer.set_beside(names, fetch));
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
            _changes: changes,
        });
        if let Some(path) = self.tabs[self.tabs.len() - 1].path().map(PathBuf::from) {
            self.note_recent(path);
        }
        self.activate(self.tabs.len() - 1, window, cx);
        self.start_viewer(id, window, cx);
        self.find_helper(id, true, window, cx);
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
        self.show_opened_here(file, text, window, cx);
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
                Place::New | Place::Viewed(_) => return,
            };
            let is_remote = matches!(tab.file, Place::Remote(_));
            let editor = tab.editor.clone();
            let viewer = cx.new(|cx| Viewer::new(name, path, editor, window, cx));
            if is_remote {
                let fetch = std::sync::Arc::new(|_: &str| Err("it is on a host".to_owned()));
                viewer.update(cx, |viewer, _| viewer.set_beside(vec![], fetch));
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
    fn text_to_change(&self, window: &Window, cx: &App) -> Option<Entity<EditorView>> {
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
    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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
        // The text of a preview may have been saved meanwhile.
        self.refresh_viewers(window, cx);
    }

    pub(crate) fn active_place(&self) -> &Place {
        &self.tab().file
    }

    /// Opens a file in a new tab, or goes to the tab that has it. Opens folders too.
    pub fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if path.is_dir() {
            return self.open_folder(path, window, cx);
        }
        if let Some(known) = self.extension_for(path).filter(|_| path.exists()) {
            return self.view_file(&known, path, window, cx);
        }
        let (file, text) = match FileOnDisk::open(path) {
            Ok(opened) => opened,
            Err(error) => {
                let text = format!("Cannot open {}: {error}", path.display());
                return self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        };
        self.show_opened(Place::Local(file), &text, window, cx);
    }

    /// Shows an opened file in a new tab, or goes to the tab that has it.
    pub(crate) fn show_opened(
        &mut self,
        file: Place,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match &file {
            Place::Local(file) => Some(file.path.to_string_lossy().into_owned()),
            Place::Remote(file) => Some(file.path.clone()),
            Place::Viewed(Viewed { remote: Some((_, path)), .. }) => Some(path.clone()),
            Place::Viewed(viewed) => Some(viewed.path.to_string_lossy().into_owned()),
            Place::New => None,
        };
        let expected = self.expected.take_if(|(wanted, ..)| {
            let real = Path::new(wanted).canonicalize().ok();
            path.is_some_and(|path| path == *wanted || real.is_some_and(|real| real == Path::new(&path)))
        });
        let before = self.layout.clone();
        self.show_opened_here(file, text, window, cx);
        if let Some(expected) = expected {
            self.place_expected(expected, before, window, cx);
        }
    }

    fn show_opened_here(&mut self, file: Place, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = |tab: &Tab| match (&tab.file, &file) {
            (Place::Local(a), Place::Local(b)) => a.path == b.path,
            (Place::Remote(a), Place::Remote(b)) => a == b,
            (Place::Viewed(a), Place::Viewed(b)) => a == b,
            _ => false,
        };
        if let Some(index) = self.tabs.iter().position(same) {
            // A new copy from the host may differ from the one before.
            if let (Place::Viewed(new), Some(viewer)) = (&file, &self.tabs[index].viewer)
                && new.remote.is_some()
            {
                let path = new.path.clone();
                viewer.update(cx, |v, _| v.set_path(path));
                self.tabs[index].file = file;
                self.start_viewer(self.tabs[index].id, window, cx);
            }
            return self.activate(index, window, cx);
        }
        // An untouched empty tab only stood in for a file.
        let tab = self.tab();
        let unused = matches!(tab.file, Place::New) && !tab.dirty.1 && tab.saved.is_empty();
        let unused = unused.then_some(self.active);
        self.add_tab(file, text, window, cx);
        if let Some(index) = unused {
            self.tabs.remove(index);
            self.active = self.tabs.len() - 1;
            cx.notify();
        }
    }

    pub(crate) fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        self.add_tab(Place::New, "", window, cx);
    }

    fn new_window(&mut self, _: &NewWindow, _: &mut Window, cx: &mut Context<Self>) {
        let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
        match started {
            // Waiting lets the system forget the process when it ends.
            Ok(mut child) => drop(thread::spawn(move || child.wait())),
            Err(error) => {
                self.notify(
                    Severity::Error,
                    format!("Cannot open a window: {error}"),
                    NoticeAction::None,
                    cx,
                );
            }
        }
    }

    fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        if self.connection().is_some() {
            return self.browse_host(&BrowseHost, window, cx);
        }
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(paths))) => paths.iter().for_each(|path| this.open_path(path, window, cx)),
                Ok(Err(error)) => {
                    let text = format!("Cannot show the file dialog: {error}");
                    this.notify(Severity::Error, text, NoticeAction::None, cx);
                }
                _ => {}
            });
        })
        .detach();
    }

    pub(crate) fn login_over(&mut self) {
        self.notices.retain(|n| !matches!(n.action, NoticeAction::Login | NoticeAction::Reconnect(_)));
    }

    pub(crate) fn notify(
        &mut self,
        severity: Severity,
        text: impl Into<SharedString>,
        action: NoticeAction,
        cx: &mut Context<Self>,
    ) {
        self.notices.push(Notice { id: self.next_notice, severity, text: text.into(), action });
        self.next_notice += 1;
        cx.notify();
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        // What a form writes is in the tabs of its files.
        let tabs = self.texts_of_form(self.tab().id, cx).into_iter();
        let tabs = tabs.filter(|id| self.index(*id).is_some_and(|i| self.tabs[i].dirty.1));
        let tabs: Vec<_> = tabs.collect();
        if !tabs.is_empty() {
            tabs.into_iter().for_each(|id| self.save_tab(id, window, cx).detach());
            return;
        }
        self.save_tab(self.tab().id, window, cx).detach();
    }

    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_where_to_save(self.tab().id, window, cx).detach();
    }

    fn save_all(&mut self, _: &SaveAll, window: &mut Window, cx: &mut Context<Self>) {
        let dirty: Vec<_> = self.tabs.iter().filter(|t| t.dirty.1).map(|t| t.id).collect();
        cx.spawn_in(window, async move |this, cx| {
            for id in dirty {
                let Ok(saved) = this.update_in(cx, |this, window, cx| this.save_tab(id, window, cx)) else {
                    return;
                };
                if !saved.await {
                    return;
                }
            }
        })
        .detach();
    }

    /// Saves a tab, asking for a place if it has none. The result tells whether it was saved.
    fn save_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let viewer = self.index(id).and_then(|index| self.tabs[index].viewer.clone());
        if let Some(settled) = viewer.and_then(|viewer| viewer.update(cx, |viewer, cx| viewer.settle(cx))) {
            // The last letters are still on their way into the text.
            return cx.spawn_in(window, async move |this, cx| {
                let _ = settled.await;
                match this.update_in(cx, |this, window, cx| this.save_tab(id, window, cx)) {
                    Ok(saved) => saved.await,
                    Err(_) => false,
                }
            });
        }
        match self.index(id) {
            None => Task::ready(false),
            Some(index) => match self.tabs[index].file {
                Place::Local(_) => Task::ready(self.write(id, false, cx)),
                Place::Remote(_) => self.write_remote(id, false, cx),
                Place::New => self.ask_where_to_save(id, window, cx),
                Place::Viewed(_) => Task::ready(false),
            },
        }
    }

    fn ask_where_to_save(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let Some(index) = self.index(id) else { return Task::ready(false) };
        let tab = &self.tabs[index];
        let connection = match &tab.file {
            Place::Remote(file) => Some(file.connection.clone()),
            Place::New => self.connection(),
            Place::Local(_) => None,
            // Its text is not what is in the file.
            Place::Viewed(_) => return Task::ready(false),
        };
        if let Some(connection) = connection {
            return self.save_on_host(id, connection, window, cx);
        }
        let folder = tab.path().and_then(Path::parent).unwrap_or(&self.folder);
        let chosen = cx.prompt_for_new_path(folder, Some(&tab.title));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let saved = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(path))) => this.save_to(id, &path, cx),
                Ok(Err(error)) => {
                    let text = format!("Cannot show the file dialog: {error}");
                    this.notify(Severity::Error, text, NoticeAction::None, cx);
                    false
                }
                _ => false,
            });
            saved.unwrap_or(false)
        })
    }

    /// Saves a tab in a new place, where it stays from then on.
    fn save_to(&mut self, id: TabId, path: &Path, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.index(id) else { return false };
        let file = match FileOnDisk::at(path) {
            Ok(file) => file,
            Err(error) => {
                self.notify(Severity::Error, format!("Not saved: {error}"), NoticeAction::None, cx);
                return false;
            }
        };
        if self.tabs.iter().any(|t| t.id != id && t.path() == Some(&file.path)) {
            let text = format!("Not saved: {} is open in another tab", name(&file.path));
            self.notify(Severity::Error, text, NoticeAction::None, cx);
            return false;
        }
        let new_path = file.path.clone();
        let old = std::mem::replace(&mut self.tabs[index].file, Place::Local(file));
        // The dialog has already asked about replacing an existing file.
        if !self.write(id, true, cx) {
            self.tabs[index].file = old;
            return false;
        }
        let tab = &mut self.tabs[index];
        tab.title = name(&new_path);
        tab.set_language(file::language(&new_path), cx);
        self.note_recent(new_path.clone());
        self.saved_in_tree(new_path, true, cx);
        cx.notify();
        true
    }

    /// Returns whether the file was saved. Failures are shown.
    fn write(&mut self, id: TabId, overwrite: bool, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.index(id) else { return false };
        let tab = &mut self.tabs[index];
        let Place::Local(file) = &mut tab.file else { return false };
        tab.editor.update(cx, |e, _| e.seal());
        let snapshot = tab.editor.read(cx).editor().snapshot();
        let result = file.save(&snapshot, overwrite);
        let path = file.path.clone();
        self.notices.retain(|n| !matches!(n.action, NoticeAction::Overwrite(tab) if tab == id));
        match result {
            Ok(()) => {
                self.tabs[index].mark_saved(snapshot);
                let settings = self.settings_file.clone();
                if let Some(file) = settings.filter(|f| f.canonicalize().is_ok_and(|f| f == path)) {
                    self.use_settings(file, cx);
                }
                cx.notify();
                true
            }
            Err(error) => {
                let changed = matches!(error, FileError::ChangedOnDisk);
                let action = if changed { NoticeAction::Overwrite(id) } else { NoticeAction::None };
                self.notify(Severity::Error, format!("{} not saved: {error}", name(&path)), action, cx);
                false
            }
        }
    }

    /// What a save on a host needs. Later edits do not disturb it.
    pub(crate) fn start_remote_save(
        &mut self,
        id: TabId,
        cx: &mut Context<Self>,
    ) -> Option<(RemoteFile, Snapshot)> {
        let tab = &self.tabs[self.index(id)?];
        let Place::Remote(file) = &tab.file else { return None };
        tab.editor.update(cx, |e, _| e.seal());
        Some((file.clone(), tab.editor.read(cx).editor().snapshot()))
    }

    pub(crate) fn finish_remote_save(
        &mut self,
        id: TabId,
        saved: Snapshot,
        result: Result<(), SshError>,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let Some(index) = self.index(id) else { return };
        self.notices.retain(|n| !matches!(n.action, NoticeAction::Overwrite(tab) if tab == id));
        let tab = &mut self.tabs[index];
        match result {
            Ok(()) => {
                tab.mark_saved(saved);
                // The user may have typed on in the meantime.
                tab.update_dirty(cx);
                if let Place::Remote(file) = &tab.file {
                    let path = file.path.clone().into();
                    self.saved_in_tree(path, false, cx);
                }
            }
            Err(error) => {
                let action = match (&error, &tab.file) {
                    (SshError::Changed | SshError::Exists, _) => NoticeAction::Overwrite(id),
                    (SshError::NeedsLogin, Place::Remote(file)) => {
                        NoticeAction::Reconnect(file.connection.host.clone())
                    }
                    _ => NoticeAction::None,
                };
                let text = format!("{} not saved: {error}", tab.title);
                self.notify(Severity::Error, text, action, cx);
            }
        }
    }

    /// A text of a host that is in a tab.
    pub(crate) fn open_file_on(&self, host: &str, path: &str) -> Option<RemoteFile> {
        self.tabs.iter().find_map(|tab| match &tab.file {
            Place::Remote(file) if file.connection.host == host && file.path == path => Some(file.clone()),
            _ => None,
        })
    }

    /// Lets open files of a host use a new login. Returns whether there were any.
    pub(crate) fn use_connection(&mut self, connection: &Arc<Connection>) -> bool {
        let mut any = false;
        for tab in &mut self.tabs {
            if let Place::Remote(file) = &mut tab.file
                && file.connection.host == connection.host
            {
                file.connection = connection.clone();
                any = true;
            }
        }
        any
    }

    /// Gives a tab a new place on a host, unless another tab has it.
    pub(crate) fn move_to_remote(&mut self, id: TabId, file: RemoteFile, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.index(id) else { return false };
        let taken = |t: &Tab| t.id != id && matches!(&t.file, Place::Remote(f) if *f == file);
        if self.tabs.iter().any(taken) {
            let text = format!("Not saved: {} is open in another tab", file.path);
            self.notify(Severity::Error, text, NoticeAction::None, cx);
            return false;
        }
        let tab = &mut self.tabs[index];
        tab.title = name(Path::new(&file.path));
        tab.set_language(file::language(Path::new(&file.path)), cx);
        tab.file = Place::Remote(file);
        true
    }

    /// Reads the file again. This can be undone.
    pub(crate) fn revert(&mut self, _: &Revert, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.tab().id;
        if let Place::Viewed(viewed) = &self.tab().file {
            return match viewed.remote.clone() {
                Some((_, path)) => self.open_remote(path, window, cx),
                None => self.start_viewer(id, window, cx),
            };
        }
        if let Place::Remote(file) = &self.tab().file {
            let (connection, path) = (file.connection.clone(), file.path.clone());
            let opening = cx.background_spawn(async move { connection.open(&path) });
            cx.spawn(async move |this, cx| {
                let opened = opening.await;
                let _ = this.update(cx, |this, cx| match opened {
                    Ok(Opened::File(file, text)) => this.replace_text(id, Place::Remote(file), &text, cx),
                    Ok(Opened::Folder(_)) => {}
                    Err(error) => {
                        let text = format!("Cannot revert: {error}");
                        this.notify(Severity::Error, text, NoticeAction::None, cx);
                    }
                });
            })
            .detach();
            return;
        }
        let Some(path) = self.tab().path() else { return };
        let (file, new) = match FileOnDisk::open(path) {
            Ok(opened) => opened,
            Err(error) => {
                return self.notify(
                    Severity::Error,
                    format!("Cannot revert: {error}"),
                    NoticeAction::None,
                    cx,
                );
            }
        };
        self.replace_text(id, Place::Local(file), &new, cx);
    }

    fn replace_text(&mut self, id: TabId, file: Place, new: &str, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        let editor = self.tabs[index].editor.clone();
        let old = editor.read(cx).text();
        // Replacing only what differs keeps the cursor and scroll position.
        let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
            start -= 1;
        }
        let rest = old[start..].bytes().rev().zip(new[start..].bytes().rev());
        let mut end = rest.take_while(|(a, b)| a == b).count();
        while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
            end -= 1;
        }
        let edit = Edit::new(start..old.len() - end, &new[start..new.len() - end]);
        let applied = editor.update(cx, |e, cx| {
            e.seal();
            e.apply(Author::User, vec![edit], cx)
        });
        if applied.is_ok() {
            let text = editor.read(cx).editor().snapshot();
            let tab = &mut self.tabs[index];
            tab.file = file;
            tab.mark_saved(text);
        }
        cx.notify();
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(vec![self.tab().id], window, cx);
    }

    fn close_all_tabs(&mut self, _: &CloseAllTabs, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(self.tabs.iter().map(|t| t.id).collect(), window, cx);
    }

    fn close_tabs(&mut self, ids: Vec<TabId>, window: &mut Window, cx: &mut Context<Self>) {
        let allowed = self.confirm_losing(ids.clone(), false, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if allowed.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    ids.into_iter().for_each(|id| this.remove_tab(id, window, cx));
                });
            }
        })
        .detach();
    }

    fn remove_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        if self.tabs.len() == 1 {
            self.add_tab(Place::New, "", window, cx);
        }
        let before = self.tab_id();
        // In a split view, the neighbor gets the space.
        self.layout.remove(id);
        let tab = self.tabs.remove(index);
        if let Some(viewer) = &tab.viewer {
            viewer.update(cx, |v, cx| {
                v.close(cx);
                v.rest(window, cx);
            });
        }
        self.closed.extend(tab.path().map(PathBuf::from));
        let next = self.index(before).or_else(|| self.layout.panes().iter().find_map(|id| self.index(*id)));
        self.active = index.min(self.tabs.len() - 1);
        self.activate(next.unwrap_or(self.active), window, cx);
    }

    fn reopen_closed_tab(&mut self, _: &ReopenClosedTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.closed.pop() {
            self.open_path(&path, window, cx);
        }
    }

    pub(crate) fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_quit(window, cx) {
            window.remove_window();
        }
    }

    /// Allows closing the window at once if nothing would be lost. Otherwise asks what to do with
    /// the changes, and closes the window afterwards unless something should stay open.
    fn may_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tabs.iter().all(|t| !t.dirty.1) {
            return true;
        }
        let allowed = self.confirm_losing(self.tabs.iter().map(|t| t.id).collect(), true, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if allowed.await {
                let _ = this.update_in(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
        false
    }

    /// Asks what to do with unsaved changes in these tabs. The result is `false` if anything
    /// should stay open.
    fn confirm_losing(
        &mut self,
        ids: Vec<TabId>,
        quitting: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let is_dirty = |id: &TabId| self.index(*id).is_some_and(|i| self.tabs[i].dirty.1);
        let dirty: Vec<_> = ids.into_iter().filter(is_dirty).collect();
        if dirty.is_empty() {
            return Task::ready(true);
        }
        if std::mem::replace(&mut self.closing, true) {
            return Task::ready(false);
        }
        let answer = self.ask_about_unsaved(&dirty, quitting, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.unwrap_or(Answer::Cancel);
            let _ = this.update_in(cx, |this, window, cx| this.close_question(window, cx));
            let mut allowed = matches!(answer, Answer::Save | Answer::Discard);
            for id in dirty.iter().filter(|_| answer == Answer::Save) {
                let saved = this.update_in(cx, |this, window, cx| {
                    // Shows what the question about a place to save is about.
                    if let Some(index) = this.index(*id)
                        && matches!(this.tabs[index].file, Place::New)
                    {
                        this.activate(index, window, cx);
                    }
                    this.save_tab(*id, window, cx)
                });
                allowed = match saved {
                    Ok(saved) => saved.await,
                    Err(_) => false,
                };
                if !allowed {
                    break;
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.closing = false;
                if let Answer::Show(at) = answer
                    && let Some(index) = this.index(dirty[at])
                {
                    this.activate(index, window, cx);
                    cx.notify();
                }
            });
            allowed
        })
    }

    fn ask_about_unsaved(
        &mut self,
        ids: &[TabId],
        quitting: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Answer> {
        let files = ids.iter().filter_map(|id| self.index(*id)).map(|index| {
            let tab = &self.tabs[index];
            let folder = |path: &Path| path.parent().map(|p| p.display().to_string()).unwrap_or_default();
            let place = match &tab.file {
                Place::New => "Not saved anywhere yet".to_owned(),
                Place::Local(file) => short_folder(&file.path),
                Place::Remote(file) => format!("{} on a remote host", folder(Path::new(&file.path))),
                Place::Viewed(viewed) => short_folder(&viewed.path),
            };
            UnsavedFile { name: tab.title.clone().into(), place: place.into() }
        });
        let files = files.collect();
        let mut answered = None;
        let view = cx.new(|cx| {
            let (view, answer) = Unsaved::new(files, quitting, cx);
            answered = Some(answer);
            view
        });
        // Lists and menus would be in the way.
        self.menu = None;
        let before = match self.take_picker(cx) {
            Some(open) => open.before,
            None => window.focused(cx),
        };
        window.focus(&view.focus_handle(cx), cx);
        // The window may be behind others when the desktop asks it to close.
        window.activate_window();
        self.question = Some((view, before));
        cx.notify();
        answered.expect("set while creating the view")
    }

    fn close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, before)) = self.question.take() {
            window.focus(&before.unwrap_or_else(|| self.editor().focus_handle(cx)), cx);
            cx.notify();
        }
    }

    /// The question about unsaved changes, while it is asked.
    pub fn question(&self) -> Option<&Entity<Unsaved>> {
        self.question.as_ref().map(|(view, _)| view)
    }

    fn copy_path(&mut self, _: &CopyPath, _: &mut Window, cx: &mut Context<Self>) {
        let path = match &self.tab().file {
            Place::Local(file) => file.path.to_string_lossy().into_owned(),
            Place::Remote(file) => file.path.clone(),
            Place::Viewed(Viewed { remote: Some((_, path)), .. }) => path.clone(),
            Place::Viewed(viewed) => viewed.path.to_string_lossy().into_owned(),
            Place::New => return,
        };
        cx.write_to_clipboard(ClipboardItem::new_string(path));
    }

    fn reveal_file(&mut self, _: &RevealFile, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.tab().path() {
            cx.reveal_path(path);
        }
    }

    fn step_tab(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.active as isize + by).rem_euclid(self.tabs.len() as isize);
        self.activate(next as usize, window, cx);
    }

    fn step_problem(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.editor().update(cx, |e, cx| {
            if let Some(range) = e.next_problem(forward) {
                e.show(range.start..range.start, cx);
            }
        });
        window.focus(&self.editor().focus_handle(cx), cx);
    }

    fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        match self.active_viewer() {
            Some(viewer) => viewer.clone().update(cx, |v, cx| v.zoom_by(factor as f64, cx)),
            None => self.set_zoom(self.zoom * factor, cx),
        }
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.4, 5.);
        for tab in &self.tabs {
            tab.editor.update(cx, |e, cx| e.set_zoom(self.zoom, cx));
        }
        self.zoom_panels(cx);
        cx.notify();
    }

    fn toggle_line_numbers(&mut self, _: &ToggleLineNumbers, _: &mut Window, cx: &mut Context<Self>) {
        let line_numbers = !self.settings.line_numbers;
        self.change_settings(Settings { line_numbers, ..self.settings.clone() }, cx);
    }

    pub(crate) fn toggle_hidden_files(&mut self, cx: &mut Context<Self>) {
        let hidden_files = !self.settings.hidden_files;
        self.change_settings(Settings { hidden_files, ..self.settings.clone() }, cx);
    }

    pub(crate) fn shows_hidden_files(&self) -> bool {
        self.settings.hidden_files
    }

    /// Uses other settings from now on, and remembers them.
    fn change_settings(&mut self, new: Settings, cx: &mut Context<Self>) {
        let changes = new.changes(&self.settings);
        self.apply_settings(new, cx);
        if !changes.is_empty() {
            self.remember(changes, cx);
        }
    }

    fn apply_settings(&mut self, new: Settings, cx: &mut Context<Self>) {
        theme::set_fonts(new.fonts.clone());
        for tab in &self.tabs {
            tab.editor.update(cx, |e, _| {
                e.line_numbers = new.line_numbers;
                e.set_tab_size(new.tab_size);
            });
        }
        self.sidebar.tree.update(cx, |tree, cx| tree.set_hidden(new.hidden_files, cx));
        self.settings = new;
        cx.refresh_windows();
    }

    pub(crate) fn remember(&mut self, changes: Vec<(&str, serde_json::Value)>, cx: &mut Context<Self>) {
        let Some(file) = &self.settings_file else { return };
        if let Err(error) = settings::write(file, changes) {
            let text = format!("The settings will not be remembered: {error}");
            self.notify(Severity::Warning, text, NoticeAction::None, cx);
        }
    }

    /// The settings dialog, while it is on screen.
    pub fn preferences(&self) -> Option<&Entity<Preferences>> {
        self.preferences.as_ref().map(|(view, ..)| view)
    }

    fn show_settings(&mut self, _: &ShowSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.is_some() {
            return;
        }
        // A list that is still open is only trying something out.
        if let Some(before) = self.take_picker(cx).and_then(|p| p.before) {
            window.focus(&before, cx);
        }
        let (settings, extensions) = (self.settings.clone(), self.listed_extensions());
        let view = cx.new(|cx| Preferences::new(settings, extensions, cx));
        let before = window.focused(cx);
        window.focus(&view.focus_handle(cx), cx);
        let events = cx.subscribe_in(&view, window, |this, _, event: &PreferencesEvent, window, cx| {
            this.preferences_event(event.clone(), window, cx)
        });
        self.preferences = Some((view, before, events));
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, before, _)) = self.preferences.take() {
            window.focus(&before.unwrap_or_else(|| self.editor().focus_handle(cx)), cx);
            cx.notify();
        }
    }

    fn preferences_event(&mut self, event: PreferencesEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PreferencesEvent::Changed(settings) => self.change_settings(settings, cx),
            PreferencesEvent::ThemeChosen(theme) => self.choose_theme(Some(theme), cx),
            PreferencesEvent::Add(id) => self.add_extension(id, Then::Nothing, window, cx),
            PreferencesEvent::AddFromFolder => self.ask_for_extension(window, cx),
            PreferencesEvent::Remove(id) => self.picked_step(id, Step::Remove, window, cx),
            PreferencesEvent::Close => self.close_settings(window, cx),
            PreferencesEvent::Show(place) => {
                self.close_settings(window, cx);
                match place {
                    preferences::Place::Hosts => self.edit_hosts(None, window, cx),
                    preferences::Place::Ai => self.open_ai_settings(&OpenAiSettings, window, cx),
                    preferences::Place::Shortcuts => {
                        self.pick_command("Search commands and shortcuts", window, cx)
                    }
                    preferences::Place::SettingsFile => self.open_settings_file(window, cx),
                }
            }
        }
    }

    fn open_settings_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.settings_file.clone() else { return };
        if !file.exists() {
            self.remember(vec![], cx);
        }
        self.open_path(&file, window, cx);
        // A tab from before may not have what was changed since.
        if self.tab().path().is_some_and(|path| Some(path) == file.canonicalize().ok().as_deref())
            && !self.is_dirty()
        {
            self.revert(&Revert, window, cx);
        }
    }

    fn about(&mut self, _: &About, _: &mut Window, cx: &mut Context<Self>) {
        let text = concat!("Tintwell ", env!("CARGO_PKG_VERSION"));
        self.notify(Severity::Info, text, NoticeAction::None, cx);
    }

    fn toggle_comment(&mut self, block: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.text_to_change(window, cx) else { return };
        let is_file = text == *self.editor();
        let comments = file::comments(if is_file { self.tab().language } else { text.read(cx).language() });
        text.update(cx, |e, cx| {
            e.update(cx, |e| {
                if block { e.toggle_block_comment(comments) } else { e.toggle_line_comment(comments) }
            })
        });
    }

    pub(crate) fn pick(
        &mut self,
        view: Entity<Picker>,
        picking: Picking,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = match self.take_picker(cx) {
            Some(open) => open.before,
            None => window.focused(cx),
        };
        window.focus(&view.focus_handle(cx), cx);
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| {
            if let PickerEvent::Selected(index) = event {
                if let Some(OpenPicker { picking: Picking::Theme(_), .. }) = this.picker {
                    this.show_theme(theme::all().nth(*index), cx);
                }
                return;
            }
            let Some(open) = this.take_picker(cx) else { return };
            if let Some(before) = open.before {
                window.focus(&before, cx);
            }
            cx.notify();
            if let PickerEvent::Confirmed(index, text) = event {
                this.picked(open.picking, *index, text, window, cx);
            } else if let (PickerEvent::Edited(index), Picking::Host(hosts)) = (event, open.picking) {
                this.edit_hosts(hosts.get(*index).map(String::as_str), window, cx);
            }
        });
        self.picker = Some(OpenPicker { view, picking, before, _events: events });
        cx.notify();
    }

    fn picked(
        &mut self,
        picking: Picking,
        index: Option<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (picking, index) {
            (Picking::Command(mut actions), Some(index)) => self.run(actions.swap_remove(index), window, cx),
            (Picking::File(paths), Some(index)) => self.open_path(&paths[index], window, cx),
            (Picking::Language, Some(index)) => self.set_language(LANGUAGES[index], cx),
            (Picking::Theme(_), Some(index)) => self.choose_theme(theme::all().nth(index), cx),
            (Picking::NewFile(folder, ids), Some(index)) => {
                self.picked_new_file(folder, &ids[index], window, cx)
            }
            (Picking::Extension(ids), Some(index)) => self.picked_extension(ids, index, window, cx),
            (Picking::ExtensionStep(id, steps), Some(index)) => {
                self.picked_step(id, steps[index], window, cx)
            }
            (Picking::Model(mut models), Some(index)) => self.picked_model(models.swap_remove(index), cx),
            (Picking::Host(hosts), Some(index)) => match hosts.get(index) {
                Some(host) => self.connect(host, window, cx),
                None if index == hosts.len() => self.add_host(&AddHost, window, cx),
                None => self.edit_hosts(None, window, cx),
            },
            (Picking::Host(_), None) => self.connect(text, window, cx),
            (Picking::RemoteFolder(folder, mut names), index) => {
                let name = index.map(|i| names.swap_remove(i));
                self.picked_in_folder(folder, name, text, window, cx);
            }
            (Picking::RemotePlace(sender), _) => {
                if !text.trim().is_empty() {
                    let _ = sender.send(text.to_owned());
                }
            }
            (Picking::Instruction, _) => self.edit_with_ai(text.to_owned(), window, cx),
            (Picking::Line, _) => {
                let mut parts = text.split(':').map(|n| n.trim().parse::<usize>().unwrap_or(0));
                let line = parts.next().unwrap_or(0);
                let column = parts.next().unwrap_or(0);
                if let Some(viewer) = self.active_viewer() {
                    viewer.clone().update(cx, |v, cx| v.go_to_page(line.saturating_sub(1), cx));
                } else if line > 0 {
                    let (line, column) = (line - 1, column.saturating_sub(1));
                    self.editor().update(cx, |e, cx| {
                        e.update(cx, |e| {
                            e.go_to_line(line, column);
                            vec![]
                        })
                    });
                }
                window.focus(&self.editor().focus_handle(cx), cx);
            }
            (_, None) => {}
        }
    }

    /// Closes the list. A theme that was only tried out goes away with it.
    fn take_picker(&mut self, cx: &mut Context<Self>) -> Option<OpenPicker> {
        let open = self.picker.take()?;
        if let Picking::Theme(before) = open.picking {
            self.show_theme(Some(before), cx);
        }
        Some(open)
    }

    fn show_theme(&self, theme: Option<&'static Theme>, cx: &mut Context<Self>) {
        if let Some(theme) = theme {
            theme::set_current(theme);
            cx.refresh_windows();
        }
    }

    fn choose_theme(&mut self, theme: Option<&'static Theme>, cx: &mut Context<Self>) {
        let Some(theme) = theme else { return };
        self.show_theme(Some(theme), cx);
        self.remember(vec![(settings::THEME, theme.id.into())], cx);
    }

    /// Reads settings from this file, and keeps them there.
    pub fn use_settings(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        match settings::read(&file) {
            Ok(settings) => {
                let id = settings.get(settings::THEME).and_then(|v| v.as_str());
                self.show_theme(id.and_then(theme::find), cx);
                self.apply_settings(Settings::from_json(&settings), cx);
                let pythons = settings.get(settings::PYTHONS).and_then(|all| all.as_object());
                self.pythons = pythons.cloned().unwrap_or_default();
            }
            Err(error) => {
                let text = format!("Cannot read {}: {error}", file.display());
                self.notify(Severity::Warning, text, NoticeAction::None, cx);
            }
        }
        self.settings_file = Some(file);
    }

    fn pick_theme(&mut self, _: &ChooseTheme, window: &mut Window, cx: &mut Context<Self>) {
        // A list of themes that is still open is only trying one out.
        if let Some(before) = self.take_picker(cx).and_then(|p| p.before) {
            window.focus(&before, cx);
        }
        let current = theme::current();
        let kind = |t: &Theme| match (t.high, t.light) {
            (true, _) => "high contrast",
            (_, true) => "light",
            _ => "dark",
        };
        let items = theme::all().map(|t| PickerItem::new(t.label, kind(t))).collect();
        let index = theme::all().position(|t| t.id == current.id).unwrap_or(0);
        let view = cx.new(|cx| Picker::new("Choose a color theme", "No such theme", items, cx));
        view.update(cx, |view, _| view.select(index));
        self.pick(view, Picking::Theme(current), window, cx);
    }

    fn set_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        tab.set_language(language, cx);
        cx.notify();
    }

    /// Runs a command as if its shortcut was pressed, where the focus is or else in the text.
    pub(crate) fn run(&mut self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_action_available(action.as_ref(), cx) {
            window.focus(&self.editor().focus_handle(cx), cx);
        }
        window.dispatch_action(action, cx);
    }

    fn pick_command(&mut self, placeholder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = vec![];
        let mut actions = vec![];
        for menu in menus() {
            for entry in menu.entries {
                if let Entry::Command { name, keys, action, .. } = entry
                    && self.is_enabled(action.as_ref(), cx)
                {
                    let label = format!("{}: {}", menu.name, name.trim_end_matches('…'));
                    items.push(PickerItem::new(label, shortcut_text(keys)));
                    actions.push(action);
                }
            }
        }
        let view = cx.new(|cx| Picker::new(placeholder, "No such command", items, cx));
        self.pick(view, Picking::Command(actions), window, cx);
    }

    fn pick_file(
        &mut self,
        placeholder: &str,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.file_items(&paths);
        let view = cx.new(|cx| Picker::new(placeholder, "No such file", items, cx));
        self.pick(view, Picking::File(paths), window, cx);
    }

    fn file_items(&self, paths: &[PathBuf]) -> Vec<PickerItem> {
        let label = |path: &PathBuf| {
            let short = path.strip_prefix(&self.folder).ok().filter(|p| !p.as_os_str().is_empty());
            let short = short.unwrap_or(path);
            PickerItem::new(short.to_string_lossy().into_owned(), "")
        };
        paths.iter().map(label).collect()
    }

    fn open_recent(&mut self, _: &OpenRecent, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.tab().path();
        let paths = self.recent.iter().filter(|p| Some(p.as_path()) != current).cloned().collect();
        self.pick_file("Open a recent file or folder", paths, window, cx);
    }

    fn go_to_file(&mut self, _: &GoToFile, window: &mut Window, cx: &mut Context<Self>) {
        if self.connection().is_some() {
            return self.go_to_remote_file(window, cx);
        }
        let placeholder = format!("Open a file in {}", self.folder.display());
        let view = cx.new(|cx| Picker::new(&placeholder, "Looking for files…", vec![], cx));
        self.pick(view.clone(), Picking::File(vec![]), window, cx);
        let folder = self.folder.clone();
        let found = cx.background_spawn(async move {
            let entries = ignore::WalkBuilder::new(&folder).build().flatten();
            let files = entries.filter(|e| e.file_type().is_some_and(|t| t.is_file()));
            let mut paths: Vec<_> = files.map(|e| e.into_path()).take(FILE_LIMIT).collect();
            paths.sort();
            paths
        });
        cx.spawn(async move |this, cx| {
            let paths = found.await;
            let _ = this.update(cx, |this, cx| {
                let items = this.file_items(&paths);
                if this.set_picking(&view, Picking::File(paths)) {
                    view.update(cx, |v, cx| v.set_items(items, "No such file", cx));
                }
            });
        })
        .detach();
    }

    fn go_to_line(&mut self, _: &GoToLine, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_enabled(&GoToLine, cx) {
            return;
        }
        let count = self.editor().read(cx).editor().snapshot().rope().len_lines();
        let hint = match self.active_viewer() {
            Some(viewer) => format!("Page from 1 to {}", viewer.read(cx).page_count().max(1)),
            None => format!("Line from 1 to {count}, and optionally a column, such as 10:5"),
        };
        let view = cx.new(|cx| Picker::new(&hint, "", vec![], cx));
        self.pick(view, Picking::Line, window, cx);
    }

    fn change_language(&mut self, _: &ChangeLanguage, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_viewer().is_some() {
            return;
        }
        let current = self.tab().language;
        let detail = |l: &str| if l == current { "current" } else { "" };
        let items = LANGUAGES.iter().map(|l| PickerItem::new(*l, detail(l))).collect();
        let view = cx.new(|cx| Picker::new("Choose a language", "No such language", items, cx));
        self.pick(view, Picking::Language, window, cx);
    }

    /// Whether a command would do anything now.
    pub fn is_enabled(&self, action: &dyn Action, cx: &App) -> bool {
        if action.as_any().is::<Save>() && self.active_viewer().is_some_and(|v| v.read(cx).form().is_some()) {
            return true;
        }
        let is_notebook = self.active_viewer().is_some_and(|v| v.read(cx).notebook().is_some());
        if is_notebook {
            let any = action.as_any();
            let not_here = [Find.name(), FindNext.name(), FindPrevious.name(), GoToLine.name()];
            if not_here.contains(&action.name()) || any.is::<Replace>() || any.is::<ChangeLanguage>() {
                return false;
            }
            // Which cell it is about is only known when it happens.
            if any.is::<Undo>() || any.is::<Redo>() || action.name().starts_with("document::") {
                return true;
            }
        }
        if let Some(viewer) = self.active_viewer().filter(|_| !is_notebook)
            && !works_in_viewer(action, viewer.read(cx).is_shown() && !viewer.read(cx).is_picture())
        {
            return false;
        }
        let action = action.as_any();
        let tab = self.tab();
        let editor = tab.editor.read(cx);
        let comments = file::comments(tab.language);
        if action.is::<Undo>() {
            editor.editor().buffer().can_undo()
        } else if action.is::<Redo>() {
            editor.editor().buffer().can_redo()
        } else if action.is::<Revert>() || action.is::<CopyPath>() {
            !matches!(tab.file, Place::New)
        } else if action.is::<OpenPreview>() {
            matches!(tab.file, Place::Local(_) | Place::Remote(_))
        } else if action.is::<RevealFile>() {
            tab.path().is_some()
        } else if action.is::<BrowseHost>() {
            self.connection().is_some()
        } else if action.is::<Disconnect>() {
            self.connection().is_some() || self.is_connecting()
        } else if action.is::<ReopenClosedTab>() {
            !self.closed.is_empty()
        } else if action.is::<NextProblem>() || action.is::<PreviousProblem>() {
            editor.has_problems()
        } else if action.is::<ToggleLineComment>() {
            comments.line.is_some() || comments.block.is_some()
        } else if action.is::<ToggleBlockComment>() {
            comments.block.is_some()
        } else if action.is::<NextTab>() || action.is::<PreviousTab>() {
            self.tabs.len() > 1
        } else if action.is::<ShrinkSelection>() {
            editor.editor().can_shrink()
        } else if action.is::<NextTerminal>() {
            self.panels.terminals.len() > 1
        } else if action.is::<ClearTerminal>() || action.is::<CloseTerminal>() {
            !self.panels.terminals.is_empty()
        } else if action.is::<KeepAiEdit>() || action.is::<UndoAiEdit>() {
            self.is_reviewing()
        } else if action.is::<StopAnswer>() {
            self.is_ai_busy()
        } else if action.is::<FixProblem>() {
            editor.has_problems()
        } else {
            true
        }
    }

    /// Whether a setting in a menu is on.
    pub(crate) fn is_checked(&self, action: &dyn Action, _: &App) -> bool {
        let action = action.as_any();
        action.is::<ToggleLineNumbers>() && self.settings.line_numbers
            || action.is::<ToggleStatusBar>() && self.settings.status_bar
            || action.is::<ToggleHiddenFiles>() && self.settings.hidden_files
            || action.is::<ToggleFileTree>() && self.sidebar.visible
            || action.is::<ToggleTerminal>() && self.panels.terminal_visible
            || action.is::<ToggleAssistant>() && self.assistant.visible
    }

    fn overwrite(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        match self.tabs[index].file {
            Place::Remote(_) => self.write_remote(id, true, cx).detach(),
            _ => drop(self.write(id, true, cx)),
        }
    }

    fn take_notice(&mut self, id: usize) -> Option<Notice> {
        let index = self.notices.iter().position(|n| n.id == id)?;
        Some(self.notices.remove(index))
    }

    fn notice(&self, notice: &Notice, cx: &mut Context<Self>) -> AnyElement {
        let notice_id = notice.id;
        let buttons: Vec<SharedString> = match &notice.action {
            NoticeAction::AddExtension(..) => vec!["Add It".into()],
            NoticeAction::Overwrite(_) => vec!["Overwrite".into()],
            NoticeAction::Reconnect(_) => vec!["Connect Again".into()],
            NoticeAction::SaveHost(_) => vec!["Save It".into()],
            NoticeAction::UndoAnyway(..) => vec!["Undo Anyway".into()],
            NoticeAction::Login | NoticeAction::None => vec![],
        };
        let button = |id: usize, label: SharedString| {
            let id = SharedString::from(format!("notice-{notice_id}-{id}"));
            div().id(id).flex_none().px_2().py(px(2.)).rounded_md().cursor_pointer().child(label)
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .p_3()
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .rounded_lg()
            .shadow_lg()
            .child(div().flex_none().size(px(8.)).rounded_full().bg(theme::severity(notice.severity)))
            // Clicks must not reach the text behind.
            .occlude()
            .child(div().flex_1().min_w_0().child(notice.text.clone()))
            .children(buttons.into_iter().enumerate().map(|(i, label)| {
                button(i, label).bg(theme::button()).text_color(theme::button_text()).on_click(cx.listener(
                    move |this, _, window, cx| {
                        match this.take_notice(notice_id).map(|n| n.action) {
                            Some(NoticeAction::AddExtension(id, then)) => {
                                this.add_extension(id, then, window, cx)
                            }
                            Some(NoticeAction::Overwrite(tab)) => this.overwrite(tab, cx),
                            Some(NoticeAction::SaveHost(host)) => this.save_host(&host, cx),
                            Some(NoticeAction::Reconnect(host)) => this.connect(&host, window, cx),
                            Some(NoticeAction::UndoAnyway(tab, step)) => {
                                this.undo_ai_step(tab, step, true, cx)
                            }
                            Some(NoticeAction::Login | NoticeAction::None) | None => {}
                        }
                        cx.notify();
                    },
                ))
            }))
            .child(button(usize::MAX, "×".into()).on_click(cx.listener(move |this, _, _, cx| {
                this.take_notice(notice_id);
                cx.notify();
            })))
            .into_any_element()
    }

    fn status(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (position, errors, warnings, message) = self.editor().update(cx, |e, _| {
            (
                e.editor().position(),
                e.count(Severity::Error),
                e.count(Severity::Warning),
                e.message_at_cursor(),
            )
        });
        let (kind, place) = match (&self.tab().file, self.active_viewer()) {
            (Place::Viewed(viewed), Some(viewer)) => {
                let viewer = viewer.read(cx);
                let place = if viewer.is_shown() { viewer.place() } else { String::new() };
                (viewed.extension_name.clone(), place)
            }
            (_, Some(viewer)) if viewer.read(cx).notebook().is_some() => {
                (self.helper_name().unwrap_or_default(), viewer.read(cx).place())
            }
            _ => {
                let place = format!("Ln {}, Col {}", position.line + 1, position.column + 1);
                (self.tab().language.to_owned(), place)
            }
        };
        let extensions = match self.extensions.count {
            0 => "Extensions".to_owned(),
            count => format!("Extensions: {count}"),
        };
        let counts = |n, severity| div().text_color(theme::severity(severity)).child(format!("● {n}"));
        div()
            .flex()
            .flex_none()
            .h(theme::scaled(26.))
            .px_3()
            .gap_4()
            .items_center()
            .bg(theme::panel())
            .border_t_1()
            .border_color(theme::border())
            .text_color(theme::muted())
            .children((errors > 0).then(|| counts(errors, Severity::Error)))
            .children((warnings > 0).then(|| counts(warnings, Severity::Warning)))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().children(
                message.map(|(severity, text)| div().text_color(theme::severity(severity)).child(text)),
            ))
            .children(self.remote_status().map(|status| {
                div().id("remote").cursor_pointer().text_color(theme::accent()).child(status).on_click(
                    cx.listener(|this, _, window, cx| {
                        if this.connection().is_some() {
                            this.browse_host(&BrowseHost, window, cx);
                        } else {
                            this.choose_host(&ConnectToHost, window, cx);
                        }
                    }),
                )
            }))
            .children(self.preview_label().map(|preview| {
                let label = div().id("preview").cursor_pointer().text_color(theme::accent()).child(preview);
                label.on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPreview), cx))
            }))
            .child(div().id("extensions").cursor_pointer().child(extensions).on_click(
                cx.listener(|this, _, window, cx| this.show_extensions(&ShowExtensions, window, cx)),
            ))
            .child(div().id("language").cursor_pointer().child(kind).on_click(
                cx.listener(|this, _, window, cx| this.change_language(&ChangeLanguage, window, cx)),
            ))
            .child(place)
            .children(self.render_zoom(cx))
    }

    /// Buttons that make what an extension shows smaller and larger.
    fn render_zoom(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let viewer = self.active_viewer().filter(|viewer| viewer.read(cx).is_shown())?;
        let percent = viewer.read(cx).percent();
        let button = |id: &'static str, label: String, change: fn(&mut Viewer, &mut Context<Viewer>)| {
            let viewer = viewer.clone();
            let button = div().id(id).px_1().rounded_sm().cursor_pointer().hover(|d| d.bg(theme::hover()));
            button.child(label).on_click(move |_, _, cx| viewer.update(cx, change))
        };
        Some(
            div()
                .flex()
                .flex_none()
                .child(button("smaller", "−".into(), |v, cx| v.zoom_by(1. / ZOOM_STEP as f64, cx)))
                .child(
                    button("fit", format!("{percent}%"), |v, cx| v.reset_zoom(cx)).w(px(48.)).text_center(),
                )
                .child(button("larger", "+".into(), |v, cx| v.zoom_by(ZOOM_STEP as f64, cx))),
        )
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tabs = self.tabs.iter().enumerate().map(|(i, tab)| {
            let id = tab.id;
            let close = div()
                .id(("close", id.0))
                .p(px(2.))
                .rounded_sm()
                .hover(|b| b.bg(theme::hover_strong()))
                .child(icons::close_icon())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_tabs(vec![id], window, cx);
                }));
            div()
                .id(("tab", id.0))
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
                .child(icons::icon(
                    icons::FILE,
                    theme::scaled(15.),
                    icons::file_color(Path::new(tab.title.trim_end_matches(PREVIEW))),
                ))
                .child(tab.title.clone())
                .child(div().size(px(7.)).rounded_full().when(tab.dirty.1, |dot| dot.bg(theme::accent())))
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
        });
        let tabs: Vec<_> = tabs.collect();
        div()
            .id("tabs")
            .flex_none()
            .h(theme::scaled(36.))
            .flex()
            .overflow_x_scroll()
            .bg(theme::panel())
            .children(tabs)
            .child(div().flex_1().h_full().border_b_1().border_color(theme::border()))
    }

    fn actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let mut root = root
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::new_window))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::open_recent))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::save_all))
            .on_action(cx.listener(Self::revert))
            .on_action(cx.listener(Self::copy_path))
            .on_action(cx.listener(Self::reveal_file))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::close_all_tabs))
            .on_action(cx.listener(Self::reopen_closed_tab))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::go_to_file))
            .on_action(cx.listener(Self::go_to_line))
            .on_action(cx.listener(Self::change_language))
            .on_action(cx.listener(Self::pick_theme))
            .on_action(cx.listener(Self::toggle_line_numbers))
            .on_action(cx.listener(Self::show_settings))
            .on_action(cx.listener(Self::about))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.pick_command("Type a command", window, cx)
            }))
            .on_action(cx.listener(|this, _: &KeyboardShortcuts, window, cx| {
                this.pick_command("Look up a shortcut", window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextProblem, window, cx| this.step_problem(true, window, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousProblem, window, cx| this.step_problem(false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.step_tab(-1, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(1. / ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| match this.active_viewer() {
                Some(viewer) => viewer.clone().update(cx, |v, cx| v.reset_zoom(cx)),
                None => this.set_zoom(1., cx),
            }))
            .on_action(cx.listener(|_, _: &ToggleFullScreen, window, _| window.toggle_fullscreen()))
            .on_action(cx.listener(|this, _: &ToggleHiddenFiles, _, cx| this.toggle_hidden_files(cx)))
            .on_action(cx.listener(|this, _: &ToggleStatusBar, _, cx| {
                let status_bar = !this.settings.status_bar;
                this.change_settings(Settings { status_bar, ..this.settings.clone() }, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ToggleLineComment, window, cx| this.toggle_comment(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleBlockComment, window, cx| this.toggle_comment(true, window, cx)),
            );
        macro_rules! handle {
            ($action:ident) => {
                root = root.on_action(cx.listener(|this, _: &$action, window, cx| {
                    if let Some(text) = this.text_to_change(window, cx) {
                        text.update(cx, |e, cx| e.update(cx, <$action as DocumentAction>::COMMAND));
                    }
                }));
            };
        }
        for_each_document_command!(handle);
        let root = Self::split_actions(root, cx);
        let root = Self::folder_actions(Self::remote_actions(root, cx), cx);
        let root = Self::extension_actions(Self::frame_actions(root, cx), cx);
        Self::menu_actions(Self::assistant_actions(Self::panel_actions(root, cx), cx), cx)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.render_panes(cx);
        let is_unused = self.layout.panes().len() == 1
            && matches!(self.tab().file, Place::New)
            && self.active_viewer().is_none();
        let is_unused = is_unused && self.editor().read(cx).editor().buffer().is_empty();
        let start = is_unused.then(|| self.render_start(cx));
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
            .text_size(px(theme::window_font_size()))
            .when(self.has_own_frame(window) && !window.is_maximized(), |root| {
                root.border_1().border_color(theme::border())
            })
            .children(self.render_menu_bar(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(self.render_tree(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(self.render_tabs(cx))
                            .children(self.render_find(cx))
                            .child(div().relative().flex_1().min_h_0().child(shown).children(start))
                            .children(self.render_edit_bar(cx))
                            .children(self.render_terminals(cx)),
                    )
                    .children(self.render_assistant(cx)),
            )
            .when(self.settings.status_bar, |root| root.child(self.status(cx)))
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

/// Whether a command makes sense for pages that an extension shows.
fn works_in_viewer(action: &dyn Action, has_pages: bool) -> bool {
    let name = action.name();
    let any = action.as_any();
    let changes_text = name.starts_with("document::")
        || any.is::<Save>()
        || any.is::<SaveAs>()
        || any.is::<Replace>()
        || any.is::<ChangeLanguage>()
        || any.is::<ToggleLineNumbers>()
        || any.is::<EditWithAi>()
        || any.is::<FixProblem>()
        || any.is::<OpenPreview>()
        || any.is::<RunInTerminal>();
    let on_pages = [Find.name(), FindNext.name(), FindPrevious.name(), GoToLine.name()];
    match name.strip_prefix("editor::") {
        Some(name) => has_pages && matches!(name, "Copy" | "SelectAll"),
        None => !changes_text && (has_pages || !on_pages.contains(&name)),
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

pub fn data_folder() -> PathBuf {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let base = if cfg!(windows) {
        variable("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        variable("XDG_DATA_HOME").or_else(|| variable("HOME").map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("tintwell")
}

/// Takes over settings, hosts and extensions from when the editor was called Text Editor.
pub fn take_old_data() {
    move_old_data(&data_folder());
}

fn move_old_data(new: &Path) {
    let old = new.with_file_name("texteditor");
    if !new.exists() && old.is_dir() {
        // If this fails, the editor starts afresh, and nothing is lost.
        let _ = std::fs::rename(old, new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_data_is_taken_over_once() {
        let folder = std::env::temp_dir().join(format!("tintwell-data-{}", std::process::id()));
        let (old, new) = (folder.join("texteditor"), folder.join("tintwell"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("ssh.json"), "1").unwrap();
        move_old_data(&new);
        assert!(!old.exists() && new.join("ssh.json").exists());
        // What is there already stays.
        std::fs::create_dir_all(&old).unwrap();
        move_old_data(&new);
        assert!(old.exists() && new.join("ssh.json").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
