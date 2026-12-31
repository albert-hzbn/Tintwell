//! The files of the opened folder, beside the text. Folders are read when they are opened, so the
//! size of a project does not matter.

pub(crate) mod root;

pub use root::Root;
pub(crate) use root::{Entry, move_to_trash};

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{
    Action, AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton,
    MouseDownEvent, Pixels, Point, Render, Rgba, ScrollStrategy, SharedString, Task, UniformListScrollHandle,
    Window, actions, div, prelude::*, px, uniform_list,
};

use crate::{
    context_menus,
    editor_view::{Copy, Cut, Paste},
    git::{Kind, Repository},
    icons,
    ssh::SshError,
    theme,
    workspace::split::{self, DraggedFile},
};

actions!(tree, [Next, Previous, First, Last, Expand, Collapse, Confirm, Leave]);
// Those that its menu has too.
actions!(
    tree,
    [
        NewFileHere,
        NewFolderHere,
        OpenBeside,
        ShowEntryChanges,
        OpenInTerminal,
        RevealEntry,
        DownloadEntry,
        CopyEntryPath,
        CopyEntryRelativePath,
        Rename,
        DeleteEntry,
        CollapseAll,
        Refresh,
    ]
);

const CONTEXT: &str = "FileTree";
/// The width of the arrow before a folder.
const ARROW: f32 = 12.;

pub fn bind_keys(cx: &mut App) {
    crate::bind(cx, "down", Box::new(Next), CONTEXT);
    crate::bind(cx, "up", Box::new(Previous), CONTEXT);
    crate::bind(cx, "home", Box::new(First), CONTEXT);
    crate::bind(cx, "end", Box::new(Last), CONTEXT);
    crate::bind(cx, "right", Box::new(Expand), CONTEXT);
    crate::bind(cx, "left", Box::new(Collapse), CONTEXT);
    crate::bind(cx, "enter", Box::new(Confirm), CONTEXT);
    crate::bind(cx, "escape", Box::new(Leave), CONTEXT);
    context_menus::bind_tree_keys(cx);
}

/// By the custom of Unix, which many programs follow on other systems too.
pub(crate) fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

struct Row {
    entry: Entry,
    depth: usize,
}

/// What the user wants with a file or folder, which the window does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    NewFile,
    NewFolder,
    OpenBeside,
    ShowChanges,
    OpenInTerminal,
    Reveal,
    /// Copy it from the host to a folder of this computer.
    Download,
    Cut,
    Copy,
    Paste,
    CopyPath,
    CopyRelativePath,
    Rename,
    Delete,
}

pub enum TreeEvent {
    /// The entry is the selected one, or else the folder that is shown.
    Wanted(Wish),
    /// A right click at a place in the window.
    MenuWanted(Point<Pixels>),
    Open(PathBuf),
    Failed(SshError),
    /// The user wants to see what is there now.
    Refreshed,
    /// Show or hide what has a name with a dot in front.
    ToggleHidden,
    /// The user wants to go back to the text.
    Left,
}

pub struct FileTree {
    root: Option<Root>,
    /// What is in the folders that were read.
    folders: HashMap<PathBuf, Vec<Entry>>,
    expanded: HashSet<PathBuf>,
    shows_hidden: bool,
    /// The lines on screen, following from the above.
    rows: Vec<Row>,
    selected: Option<PathBuf>,
    /// Should be on screen as soon as it is among the rows.
    revealed: Option<PathBuf>,
    /// The file in the active tab.
    current: Option<PathBuf>,
    repository: Option<Arc<Repository>>,
    /// Folders in which something differs from the last commit.
    changed_folders: HashSet<PathBuf>,
    /// Changes when another folder is opened, so that late answers about the old one are ignored.
    generation: usize,
    refreshing: Option<Task<()>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<TreeEvent> for FileTree {}

impl Focusable for FileTree {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FileTree {
    pub fn new(cx: &mut Context<Self>) -> Self {
        FileTree {
            root: None,
            folders: HashMap::new(),
            expanded: HashSet::new(),
            shows_hidden: true,
            rows: vec![],
            selected: None,
            revealed: None,
            current: None,
            repository: None,
            changed_folders: HashSet::new(),
            generation: 0,
            refreshing: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Shows this folder. If it is shown already, looks for changes in it.
    pub fn show(&mut self, root: Root, cx: &mut Context<Self>) {
        if !self.root.as_ref().is_some_and(|r| r.is_same_place(&root)) {
            self.folders.clear();
            self.expanded.clear();
            self.selected = None;
            self.generation += 1;
        }
        // Also for the same place, since the connection may be a new one.
        self.root = Some(root);
        self.update_rows(cx);
        self.refresh(cx);
    }

    pub fn is_local(&self) -> bool {
        matches!(self.root, Some(Root::Local(_)))
    }

    /// The names on screen, with two spaces for each level.
    pub fn lines(&self) -> Vec<String> {
        self.rows.iter().map(|r| format!("{}{}", "  ".repeat(r.depth), r.entry.name)).collect()
    }

    pub fn set_current(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.current != path {
            self.current = path;
            cx.notify();
        }
    }

    /// Marks what differs from the last commit.
    pub(crate) fn set_repository(&mut self, repository: Option<Arc<Repository>>, cx: &mut Context<Self>) {
        self.changed_folders.clear();
        for path in repository.iter().flat_map(|repository| repository.changes.keys()) {
            // The folders around it may be known from another file.
            for folder in path.ancestors().skip(1) {
                if !self.changed_folders.insert(folder.to_owned()) {
                    break;
                }
            }
        }
        self.repository = repository;
        cx.notify();
    }

    /// The letter and color of a file or folder that differs from the last commit.
    fn mark(&self, entry: &Entry) -> Option<(&'static str, Rgba)> {
        if let Some(change) = self.repository.as_ref()?.change(&entry.path) {
            let color = match change.kind {
                Kind::New | Kind::Added | Kind::Renamed => theme::added(),
                Kind::Changed => theme::changed(),
                Kind::Deleted | Kind::Conflict => theme::removed(),
            };
            return Some((change.kind.letter(), color));
        }
        let has_changes = entry.is_folder && self.changed_folders.contains(&entry.path);
        has_changes.then(|| ("•", theme::changed()))
    }

    /// The names on screen that have a mark, with it.
    pub fn marks(&self) -> Vec<String> {
        let marks = self.rows.iter().filter_map(|row| Some((row, self.mark(&row.entry)?.0)));
        marks.map(|(row, mark)| format!("{} {mark}", row.entry.name)).collect()
    }

    pub fn set_hidden(&mut self, shows_hidden: bool, cx: &mut Context<Self>) {
        if self.shows_hidden != shows_hidden {
            self.shows_hidden = shows_hidden;
            self.update_rows(cx);
        }
    }

    /// Shows a file that may be new.
    pub fn note_saved(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(folder) = path.parent() else { return };
        if self.folders.get(folder).is_some_and(|entries| entries.iter().all(|e| e.path != path)) {
            self.read(vec![folder.into()], cx).detach();
        }
    }

    pub(crate) fn root(&self) -> Option<&Root> {
        self.root.as_ref()
    }

    /// What the menu and its shortcuts are about: the selected entry, or else the folder that is shown.
    pub(crate) fn target(&self) -> Option<Entry> {
        if let Some(row) = self.selected_row() {
            return Some(self.rows[row].entry.clone());
        }
        let path = self.root.as_ref()?.path();
        Some(Entry { name: crate::workspace::name(&path), path, is_folder: true })
    }

    /// Whether a command of the menu can be used for what is selected.
    pub(crate) fn can_do(&self, action: &dyn Action) -> bool {
        let action = action.as_any();
        let selected = self.selected_row().map(|row| &self.rows[row].entry);
        if action.is::<OpenBeside>() {
            selected.is_some_and(|entry| !entry.is_folder)
        } else if action.is::<ShowEntryChanges>() {
            let known = selected.zip(self.repository.as_ref());
            known.is_some_and(|(entry, git)| !entry.is_folder && git.change(&entry.path).is_some())
        } else if action.is::<RevealEntry>() {
            self.is_local()
        } else if action.is::<DownloadEntry>() {
            matches!(self.root, Some(Root::Remote(..)))
        } else if action.is::<Cut>()
            || action.is::<Copy>()
            || action.is::<Rename>()
            || action.is::<DeleteEntry>()
            || action.is::<CopyEntryRelativePath>()
        {
            selected.is_some()
        } else {
            self.root.is_some()
        }
    }

    /// Opens the folders around a file or folder and selects it.
    pub(crate) fn reveal(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(root) = self.root.as_ref().map(Root::path) else { return };
        if !path.starts_with(&root) || path == root {
            return;
        }
        let around = path.ancestors().skip(1).take_while(|folder| *folder != root).map(PathBuf::from);
        let mut folders: Vec<_> = around.collect();
        self.expanded.extend(folders.iter().cloned());
        folders.push(root);
        folders.reverse();
        self.selected = Some(path.clone());
        self.revealed = Some(path);
        self.update_rows(cx);
        self.read(folders, cx).detach();
    }

    /// Keeps folders open that have another name or place now.
    pub(crate) fn note_moved(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let moved = |path: &PathBuf| {
            let inside = path.strip_prefix(from).ok()?;
            Some(if inside.as_os_str().is_empty() { to.to_owned() } else { to.join(inside) })
        };
        let mut open: Vec<_> = self.expanded.iter().filter_map(moved).collect();
        open.sort();
        self.expanded.retain(|path| !path.starts_with(from));
        self.expanded.extend(open.iter().cloned());
        self.read(open, cx).detach();
    }

    /// Reads a folder again in which something was changed.
    pub(crate) fn note_changed(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if self.folders.contains_key(&folder) {
            self.read(vec![folder], cx).detach();
        }
    }

    fn collapse_all(&mut self, cx: &mut Context<Self>) {
        self.expanded.clear();
        self.selected = None;
        self.update_rows(cx);
    }

    fn wish(&self, action: &dyn Action, wish: Wish, cx: &mut Context<Self>) {
        if self.can_do(action) {
            cx.emit(TreeEvent::Wanted(wish));
        }
    }

    /// Selects what was clicked, or nothing beside the entries, and asks for the menu.
    fn right_click(
        &mut self,
        path: Option<PathBuf>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        self.selected = path;
        cx.stop_propagation();
        cx.emit(TreeEvent::MenuWanted(event.position));
        cx.notify();
    }

    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        cx.emit(TreeEvent::Refreshed);
    }

    /// Reads all folders on screen again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = &self.root else { return };
        let mut folders = vec![root.path()];
        folders
            .extend(self.rows.iter().map(|r| &r.entry.path).filter(|p| self.expanded.contains(*p)).cloned());
        self.refreshing = Some(self.read(folders, cx));
    }

    /// Reads folders in the background, one after the other: hosts limit how much runs at once.
    fn read(&self, folders: Vec<PathBuf>, cx: &mut Context<Self>) -> Task<()> {
        let Some(root) = self.root.clone() else { return Task::ready(()) };
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            for folder in folders {
                let (wanted, from) = (folder.clone(), root.clone());
                let found = cx.background_spawn(async move { from.list(&wanted) }).await;
                let goes_on = this.update(cx, |this, cx| {
                    if this.generation != generation {
                        return false;
                    }
                    match found {
                        Ok(entries) => {
                            if this.folders.get(&folder) != Some(&entries) {
                                this.folders.insert(folder, entries);
                                this.update_rows(cx);
                            }
                            true
                        }
                        Err(error) => {
                            this.folders.remove(&folder);
                            this.expanded.remove(&folder);
                            this.update_rows(cx);
                            // A folder inside may just have been deleted. Without a login, asking for
                            // the others would only repeat the message.
                            let lost = error == SshError::NeedsLogin;
                            cx.emit(TreeEvent::Failed(error));
                            !lost
                        }
                    }
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
    }

    fn update_rows(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        if let Some(root) = &self.root {
            // A stack instead of recursion, with the next line on top.
            let children = |folder: &Path, depth: usize| {
                let entries = self.folders.get(folder).into_iter().flatten().rev();
                let entries = entries.filter(|e| self.shows_hidden || !is_hidden(&e.name));
                entries.map(move |e| Row { entry: e.clone(), depth }).collect::<Vec<_>>()
            };
            let mut waiting = children(&root.path(), 0);
            while let Some(row) = waiting.pop() {
                if row.entry.is_folder && self.expanded.contains(&row.entry.path) {
                    waiting.extend(children(&row.entry.path, row.depth + 1));
                }
                self.rows.push(row);
            }
        }
        let at = self.revealed.as_ref().and_then(|p| self.rows.iter().position(|r| r.entry.path == *p));
        if let Some(at) = at {
            self.revealed = None;
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn selected_row(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|r| r.entry.path == *selected)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(index) {
            self.selected = Some(row.entry.path.clone());
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let next = self.selected_row().map_or(0, |at| at.saturating_add_signed(by));
        self.select(next.min(self.rows.len().saturating_sub(1)), cx);
    }

    fn set_expanded(&mut self, folder: PathBuf, expanded: bool, cx: &mut Context<Self>) {
        if expanded {
            // What is known shows at once, and is read again in case it changed.
            self.read(vec![folder.clone()], cx).detach();
            self.expanded.insert(folder);
        } else {
            self.expanded.remove(&folder);
        }
        self.update_rows(cx);
    }

    fn expand(&mut self, _: &Expand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row().map(|i| &self.rows[i]) else { return self.step(0, cx) };
        if row.entry.is_folder && !self.expanded.contains(&row.entry.path) {
            self.set_expanded(row.entry.path.clone(), true, cx);
        } else {
            self.step(1, cx);
        }
    }

    fn collapse(&mut self, _: &Collapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_row() else { return };
        let row = &self.rows[index];
        if self.expanded.contains(&row.entry.path) {
            self.set_expanded(row.entry.path.clone(), false, cx);
        } else if let Some(parent) = self.rows[..index].iter().rposition(|r| r.depth < row.depth) {
            self.select(parent, cx);
        }
    }

    /// Opens a file, or opens or closes a folder.
    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row().map(|i| &self.rows[i]) else { return };
        let path = row.entry.path.clone();
        if row.entry.is_folder {
            let expanded = self.expanded.contains(&path);
            self.set_expanded(path, !expanded, cx);
        } else {
            cx.emit(TreeEvent::Open(path));
        }
    }

    fn render_row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let Row { entry, depth } = &self.rows[index];
        let path = entry.path.clone();
        let clicked = path.clone();
        let selected = self.selected.as_ref() == Some(&entry.path);
        let (icon, color) = match (entry.is_folder, self.expanded.contains(&entry.path)) {
            (false, _) => icons::of_file(&entry.path),
            (true, false) => (icons::FOLDER, theme::accent()),
            (true, true) => (icons::OPEN_FOLDER, theme::accent()),
        };
        let mark = self.mark(entry);
        let arrow = match (entry.is_folder, self.expanded.contains(&entry.path)) {
            (false, _) => None,
            (true, false) => Some(icons::RIGHT),
            (true, true) => Some(icons::DOWN),
        };
        let arrow = arrow.map(|drawing| icons::icon(drawing, px(ARROW), theme::muted()));
        // Lines that lead from an open folder to what is in it.
        let guides = (0..*depth).map(|level| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(6. + ARROW / 2. + 4. + 14. * level as f32))
                .w(px(1.))
                .bg(theme::border())
        });
        let guides: Vec<_> = guides.collect();
        let row = div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(4. + 14. * *depth as f32))
            .pr_1()
            .rounded_md()
            .hover(|row| row.bg(theme::hover()))
            // Without the focus, while the menu is open, it still shows what that is about.
            .when(selected || self.current.as_ref() == Some(&entry.path), |row| row.bg(theme::hover()))
            .when(selected && focused, |row| row.bg(theme::selection()))
            .child(div().flex_none().w(px(ARROW)).children(arrow))
            .child(icons::icon(icon, theme::scaled(16.), color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when_some(mark, |name, (_, color)| name.text_color(color))
                    .child(entry.name.clone()),
            )
            .children(mark.map(|(letter, color)| {
                div().flex_none().px_1().text_size(theme::scaled(12.)).text_color(color).child(letter)
            }));
        div()
            .id(index)
            .relative()
            .h(theme::scaled(26.))
            .w_full()
            .px(px(5.))
            .cursor_pointer()
            .child(row)
            .children(guides)
            .when(!entry.is_folder, |row| {
                let dragged = DraggedFile { path: entry.path.clone(), title: entry.name.clone().into() };
                row.on_drag(dragged, split::drawn)
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event, window, cx| {
                    this.right_click(Some(clicked.clone()), event, window, cx)
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.selected = Some(path.clone());
                cx.notify();
                this.confirm(cx);
            }))
            .into_any_element()
    }
}

impl Render for FileTree {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self.root.as_ref().map(Root::path).unwrap_or_default();
        let name = root.file_name().map_or_else(|| root.to_string_lossy(), |n| n.to_string_lossy());
        let name = SharedString::from(name.into_owned());
        let empty = match self.folders.get(&root) {
            None => Some("Looking…"),
            Some(entries) if entries.is_empty() => Some("This folder is empty"),
            Some(_) if self.rows.is_empty() => Some("Only hidden files"),
            Some(_) => None,
        };
        let eye = if self.shows_hidden { icons::EYE } else { icons::EYE_OFF };
        let button = |id: &'static str, drawing: &'static [u8]| {
            div()
                .id(id)
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|b| b.bg(theme::hover()))
                .child(icons::icon(drawing, theme::scaled(14.), theme::muted()))
        };
        let focused = self.focus.is_focused(window);
        let rows = cx.processor(move |this, range: Range<usize>, _, cx| {
            range
                .filter(|i| *i < this.rows.len())
                .map(|i| this.render_row(i, focused, cx))
                .collect::<Vec<_>>()
        });
        let mut root = div().key_context(CONTEXT);
        macro_rules! wishes {
            ($($action:ident => $wish:ident),* $(,)?) => {
                $(root = root.on_action(
                    cx.listener(|this, action: &$action, _, cx| this.wish(action, Wish::$wish, cx)),
                );)*
            };
        }
        wishes! {
            NewFileHere => NewFile, NewFolderHere => NewFolder, OpenBeside => OpenBeside,
            ShowEntryChanges => ShowChanges,
            OpenInTerminal => OpenInTerminal, RevealEntry => Reveal, Cut => Cut, Copy => Copy, Paste => Paste,
            CopyEntryPath => CopyPath, CopyEntryRelativePath => CopyRelativePath, Rename => Rename,
            DeleteEntry => Delete, DownloadEntry => Download,
        }
        root.track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CollapseAll, _, cx| this.collapse_all(cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh_all(cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event, window, cx| this.right_click(None, event, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &First, _, cx| this.select(0, cx)))
            .on_action(cx.listener(|this, _: &Last, _, cx| this.select(this.rows.len().max(1) - 1, cx)))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &Leave, _, cx| cx.emit(TreeEvent::Left)))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::panel())
            .child(
                div()
                    .h(theme::scaled(36.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .pl_3()
                    .pr_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(
                        button("hidden", eye)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TreeEvent::ToggleHidden))),
                    )
                    .child(
                        button("refresh", icons::REFRESH)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_all(cx))),
                    ),
            )
            .children(empty.map(|text| div().p_2().text_color(theme::muted()).child(text)))
            .child(uniform_list("files", self.rows.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0())
    }
}
