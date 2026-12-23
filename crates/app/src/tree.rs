//! The files of the opened folder, beside the text. Folders are read when they are opened, so the
//! size of a project does not matter.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, IntoElement, Render, ScrollStrategy,
    SharedString, Task, UniformListScrollHandle, Window, actions, div, prelude::*, px, uniform_list,
};

use crate::{
    icons,
    ssh::{self, Connection, SshError},
    theme,
    workspace::split::{self, DraggedFile},
};

actions!(tree, [Next, Previous, First, Last, Expand, Collapse, Confirm, Leave]);

const CONTEXT: &str = "FileTree";

pub fn bind_keys(cx: &mut App) {
    crate::bind(cx, "down", Box::new(Next), CONTEXT);
    crate::bind(cx, "up", Box::new(Previous), CONTEXT);
    crate::bind(cx, "home", Box::new(First), CONTEXT);
    crate::bind(cx, "end", Box::new(Last), CONTEXT);
    crate::bind(cx, "right", Box::new(Expand), CONTEXT);
    crate::bind(cx, "left", Box::new(Collapse), CONTEXT);
    crate::bind(cx, "enter", Box::new(Confirm), CONTEXT);
    crate::bind(cx, "escape", Box::new(Leave), CONTEXT);
}

/// The folder that is shown.
#[derive(Clone)]
pub enum Root {
    Local(PathBuf),
    Remote(Arc<Connection>, String),
}

impl Root {
    fn path(&self) -> PathBuf {
        match self {
            Root::Local(path) => path.clone(),
            Root::Remote(_, path) => path.into(),
        }
    }

    fn is_same_place(&self, other: &Root) -> bool {
        match (self, other) {
            (Root::Local(a), Root::Local(b)) => a == b,
            (Root::Remote(a, p), Root::Remote(b, q)) => a.host == b.host && p == q,
            _ => false,
        }
    }

    fn join(&self, folder: &Path, name: &str) -> PathBuf {
        match self {
            Root::Local(_) => folder.join(name),
            // Always with slashes, whatever this computer uses.
            Root::Remote(..) => ssh::join(&folder.to_string_lossy(), name).into(),
        }
    }

    /// What is in a folder, other folders first.
    fn list(&self, folder: &Path) -> Result<Vec<Entry>, SshError> {
        let mut entries = vec![];
        match self {
            Root::Local(_) => {
                for entry in std::fs::read_dir(folder)?.flatten() {
                    let path = entry.path();
                    // Follows links, unlike the type in the entry.
                    let is_folder = path.is_dir();
                    entries.push(Entry { name: crate::workspace::name(&path), path, is_folder });
                }
            }
            Root::Remote(connection, _) => {
                for name in connection.list(&folder.to_string_lossy())?.1 {
                    let (name, is_folder) = match name.strip_suffix('/') {
                        Some(name) => (name.to_owned(), true),
                        None => (name, false),
                    };
                    entries.push(Entry { path: self.join(folder, &name), name, is_folder });
                }
            }
        }
        entries.retain(|e| e.name != ".git" && e.name != ".DS_Store");
        entries.sort_by_cached_key(|e| (!e.is_folder, e.name.to_lowercase(), e.name.clone()));
        Ok(entries)
    }
}

/// By the custom of Unix, which many programs follow on other systems too.
pub(crate) fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

#[derive(Clone, PartialEq)]
struct Entry {
    name: String,
    path: PathBuf,
    is_folder: bool,
}

struct Row {
    entry: Entry,
    depth: usize,
}

pub enum TreeEvent {
    Open(PathBuf),
    Failed(SshError),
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
    /// The file in the active tab.
    current: Option<PathBuf>,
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
            current: None,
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
        let selected = self.selected.as_ref() == Some(&entry.path);
        let (icon, color) = match (entry.is_folder, self.expanded.contains(&entry.path)) {
            (false, _) => (icons::FILE, icons::file_color(&entry.path)),
            (true, false) => (icons::FOLDER, theme::accent()),
            (true, true) => (icons::OPEN_FOLDER, theme::accent()),
        };
        // Lines that lead from an open folder to what is in it.
        let guides = (0..*depth).map(|level| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(18. + 14. * level as f32))
                .w(px(1.))
                .bg(theme::border())
        });
        let guides: Vec<_> = guides.collect();
        let row = div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .pl(px(6. + 14. * *depth as f32))
            .pr_1()
            .rounded_md()
            .hover(|row| row.bg(theme::hover()))
            .when(self.current.as_ref() == Some(&entry.path), |row| row.bg(theme::hover()))
            .when(selected && focused, |row| row.bg(theme::selection()))
            .child(icons::icon(icon, theme::scaled(16.), color))
            .child(div().flex_1().min_w_0().truncate().child(entry.name.clone()));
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
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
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
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .children(empty.map(|text| div().p_2().text_color(theme::muted()).child(text)))
            .child(uniform_list("files", self.rows.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0())
    }
}
