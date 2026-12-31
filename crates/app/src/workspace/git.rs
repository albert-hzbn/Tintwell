//! What Git knows, in the window: marks in texts and in the tree, the branch, and tabs with what has changed.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui::{AppContext, Context, Task, Window};
use text::{Buffer, Snapshot};

use super::{NoticeAction, Picking, Place, TabId, Workspace, name};
use crate::{
    commands::*,
    editor_view::MOST_COMPARED,
    file::{self, FileError, FileOnDisk},
    git::{
        self, Kind, Repository,
        lines::{self, Comparison},
    },
    icons,
    picker::{Picker, PickerItem},
    problem::Severity,
};

/// Tells the tab with the changes of a file from the one with the file.
pub(super) const CHANGES: &str = " (changes)";
/// A command in the terminal is often done after this.
const PAUSE: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(crate) struct Git {
    /// The folder that was asked about, which has to be on this computer.
    folder: Option<PathBuf>,
    pub repository: Option<Arc<Repository>>,
    is_reading: bool,
    /// Something happened while it was read.
    is_outdated: bool,
    /// Looks up the last commit for texts that have been on screen since the repository was read.
    committed: HashMap<TabId, Task<()>>,
    comparing: HashMap<TabId, Task<()>>,
    checking: Option<Task<()>>,
}

/// What a tab with changes shows, with its language. None if nothing has changed. Or why it cannot be shown.
type Compared = Result<Option<(Comparison, &'static str)>, String>;

/// Compares a file with the last commit. `text` is what an open tab has.
fn compare(path: &Path, text: Option<Snapshot>, change: Option<git::Change>) -> Compared {
    let title = name(path);
    let new = match text {
        Some(text) => text,
        None if !path.exists() => Buffer::new("").snapshot(),
        None => match FileOnDisk::load(path) {
            Ok((_, text)) => text.snapshot(),
            Err(FileError::NotText) => return Err(format!("{title} is not text")),
            Err(error) => return Err(format!("Cannot read {title}: {error}")),
        },
    };
    let is_new = change.as_ref().is_some_and(|change| matches!(change.kind, Kind::New | Kind::Added));
    let from = change.as_ref().and_then(|change| change.from.as_deref());
    let old = match git::committed(path, from) {
        Some(old) => old,
        None if is_new => Buffer::new("").snapshot(),
        None => return Err(format!("There is no text of {title} in a last commit")),
    };
    if old.len().max(new.len()) > MOST_COMPARED {
        return Err(format!("{title} is too large to show its changes"));
    }
    let shown = if new.is_empty() { &old } else { &new };
    let first_line: String = shown.rope().line(0).chars().take(1000).collect();
    let language = file::language_of(path, &first_line);
    Ok(lines::together(&old, &new).map(|both| (both, language)))
}

impl Workspace {
    /// Has to be called when another folder or tab is shown.
    pub(super) fn note_git(&mut self, cx: &mut Context<Self>) {
        if self.git.folder == self.folder_for_git() {
            self.read_committed(cx);
            self.refresh_comparisons(cx);
        } else {
            self.refresh_git(cx);
        }
    }

    fn folder_for_git(&self) -> Option<PathBuf> {
        self.connection().is_none().then(|| self.folder.clone())
    }

    /// Asks Git again, since something may have changed.
    pub(crate) fn refresh_git(&mut self, cx: &mut Context<Self>) {
        if self.git.is_reading {
            self.git.is_outdated = true;
            return;
        }
        let folder = self.folder_for_git();
        if self.git.folder != folder {
            self.git.folder = folder.clone();
            self.use_repository(None, cx);
        }
        self.git.is_reading = true;
        let reading = cx.background_spawn(async move { folder.and_then(|folder| Repository::read(&folder)) });
        cx.spawn(async move |this, cx| {
            let read = reading.await;
            let _ = this.update(cx, |this, cx| {
                this.git.is_reading = false;
                if this.git.folder == this.folder_for_git() {
                    this.use_repository(read.map(Arc::new), cx);
                    this.git.committed.clear();
                    this.read_committed(cx);
                    this.refresh_comparisons(cx);
                }
                if std::mem::take(&mut this.git.is_outdated) {
                    this.refresh_git(cx);
                }
            });
        })
        .detach();
    }

    fn use_repository(&mut self, repository: Option<Arc<Repository>>, cx: &mut Context<Self>) {
        self.git.repository = repository.clone();
        self.sidebar.tree.update(cx, |tree, cx| tree.set_repository(repository, cx));
        cx.notify();
    }

    /// Looks a moment later whether a command in a terminal was one of Git.
    pub(super) fn check_git(&mut self, cx: &mut Context<Self>) {
        let Some(repository) = self.git.repository.clone().filter(|_| self.git.checking.is_none()) else {
            return;
        };
        self.git.checking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let looking = cx.background_spawn(async move { repository.stamp_now() != repository.stamp });
            let is_used = looking.await;
            let _ = this.update(cx, |this, cx| {
                this.git.checking = None;
                if is_used {
                    this.refresh_git(cx);
                }
            });
        }));
    }

    /// The local text files on screen.
    fn shown_files(&self) -> Vec<(TabId, PathBuf)> {
        let shown = self.tabs.iter().filter(|tab| self.layout.has(tab.id));
        let files = shown.filter_map(|tab| match &tab.file {
            Place::Local(file) => Some((tab.id, file.path.clone())),
            _ => None,
        });
        files.collect()
    }

    /// Finds out for the texts on screen how they were in the last commit, unless that is known.
    fn read_committed(&mut self, cx: &mut Context<Self>) {
        for (id, path) in self.shown_files() {
            if self.git.committed.contains_key(&id) {
                continue;
            }
            let from = self.change_of(&path).and_then(|change| change.from);
            let wanted = path.clone();
            let reading = cx.background_spawn(async move { git::committed(&wanted, from.as_deref()) });
            let task = cx.spawn(async move |this, cx| {
                let text = reading.await;
                let _ = this.update(cx, |this, cx| {
                    let is_there = |place: &Place| matches!(place, Place::Local(file) if file.path == path);
                    if let Some(tab) = this.tabs.iter().find(|tab| tab.id == id && is_there(&tab.file)) {
                        tab.editor.update(cx, |editor, cx| editor.set_committed(text, cx));
                    }
                });
            });
            self.git.committed.insert(id, task);
        }
    }

    fn change_of(&self, path: &Path) -> Option<git::Change> {
        self.git.repository.as_ref()?.change(path).cloned()
    }

    fn start_comparing(&self, path: &Path, cx: &mut Context<Self>) -> Task<Compared> {
        let has_it = |place: &Place| matches!(place, Place::Local(file) if file.path == path);
        let tab = self.tabs.iter().find(|tab| has_it(&tab.file));
        let text = tab.map(|tab| tab.editor.read(cx).editor().snapshot());
        let (path, change) = (path.to_owned(), self.change_of(path));
        cx.background_spawn(async move { compare(&path, text, change) })
    }

    /// Opens a tab with what has changed in a file since the last commit.
    pub(crate) fn show_changes_of(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let comparing = self.start_comparing(&path, cx);
        cx.spawn_in(window, async move |this, cx| {
            let compared = comparing.await;
            let _ = this.update_in(cx, |this, window, cx| match compared {
                Ok(Some((both, language))) => {
                    this.show_opened(Place::Changes(path), Buffer::new(""), window, cx);
                    this.fill_changes(this.tab_id(), both, language, cx);
                }
                Ok(None) => {
                    let text = format!("{} is as in the last commit", name(&path));
                    this.notify(Severity::Info, text, NoticeAction::None, cx);
                }
                Err(reason) => this.notify(Severity::Info, reason, NoticeAction::None, cx),
            });
        })
        .detach();
    }

    fn fill_changes(&mut self, id: TabId, both: Comparison, language: &'static str, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        let tab = &mut self.tabs[index];
        tab.language = language;
        let text = tab.editor.update(cx, |editor, cx| {
            editor.show_comparison(both, language, cx);
            editor.editor().snapshot()
        });
        // There is nothing to save.
        tab.mark_saved(text);
        cx.notify();
    }

    /// Compares again for the tabs on screen that show changes.
    fn refresh_comparisons(&mut self, cx: &mut Context<Self>) {
        let shown = self.tabs.iter().filter(|tab| self.layout.has(tab.id));
        let shown = shown.filter_map(|tab| match &tab.file {
            Place::Changes(path) => Some((tab.id, path.clone())),
            _ => None,
        });
        for (id, path) in shown.collect::<Vec<_>>() {
            let comparing = self.start_comparing(&path, cx);
            let task = cx.spawn(async move |this, cx| {
                // After a commit nothing differs any more, and what did can still be read.
                if let Ok(Some((both, language))) = comparing.await {
                    let _ = this.update(cx, |this, cx| this.fill_changes(id, both, language, cx));
                }
            });
            self.git.comparing.insert(id, task);
        }
    }

    /// Whether the active file can be compared with the last commit, or is such a comparison.
    pub(super) fn can_show_changes(&self, cx: &gpui::App) -> bool {
        match self.active_place() {
            Place::Changes(_) => true,
            Place::Local(_) => self.editor().read(cx).is_committed(),
            _ => false,
        }
    }

    /// Goes from a file to its changes, or back to the same line.
    fn show_changes(&mut self, _: &ShowChanges, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_place() {
            Place::Local(file) => self.show_changes_of(file.path.clone(), window, cx),
            Place::Changes(path) => {
                let path = path.clone();
                if !path.exists() {
                    let text = format!("{} is deleted", name(&path));
                    return self.notify(Severity::Info, text, NoticeAction::None, cx);
                }
                let line = self.editor().read(cx).compared_line().unwrap_or(0);
                let wanted = path.clone();
                let go = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    if this.active_path() == Some(&wanted) {
                        this.editor().update(cx, |editor, cx| {
                            editor.update(cx, |e| {
                                e.go_to_line(line, 0);
                                vec![]
                            })
                        });
                    }
                };
                self.open_path_then(&path, go, window, cx);
            }
            _ => {}
        }
    }

    /// Lists the files that differ from the last commit.
    fn changed_files(&mut self, _: &ChangedFiles, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repository) = self.git.repository.clone() else {
            let text = "This folder is not in a Git repository";
            return self.notify(Severity::Info, text, NoticeAction::None, cx);
        };
        let items = repository.changes.iter().map(|(path, change)| {
            let short = path.strip_prefix(&repository.top).unwrap_or(path).to_string_lossy().into_owned();
            let (drawing, color) = icons::of_file(path);
            PickerItem::new(short, change.kind.word()).with_icon(drawing, color)
        });
        let items = items.collect();
        let hint = format!("Changed files on {}", repository.branch);
        let view = cx.new(|cx| Picker::new(&hint, "Nothing has changed", items, cx));
        let paths = repository.changes.iter().map(|(path, change)| (path.clone(), change.kind)).collect();
        self.pick(view, Picking::Changed(paths), window, cx);
        // What other programs did meanwhile is in the next list.
        self.refresh_git(cx);
    }

    pub(super) fn picked_changed(
        &mut self,
        path: PathBuf,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path.is_dir() {
            self.show_tree(window, cx);
            self.sidebar.tree.update(cx, |tree, cx| tree.reveal(path, cx));
        } else if kind == Kind::New {
            // All of it is new, so there is nothing to compare.
            self.open_path(&path, window, cx);
        } else {
            self.show_changes_of(path, window, cx);
        }
    }

    /// The branch, and how many files have changed.
    pub fn git_status(&self) -> Option<String> {
        let repository = self.git.repository.as_ref()?;
        Some(match repository.changes.len() {
            0 => repository.branch.clone(),
            count => format!("{} · {count} changed", repository.branch),
        })
    }

    pub(super) fn git_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::InteractiveElement;
        root.on_action(cx.listener(Self::show_changes))
            .on_action(cx.listener(Self::changed_files))
            .on_action(cx.listener(|this, _: &NextChange, _, cx| {
                this.editor().update(cx, |editor, cx| editor.step_change(true, cx))
            }))
            .on_action(cx.listener(|this, _: &PreviousChange, _, cx| {
                this.editor().update(cx, |editor, cx| editor.step_change(false, cx))
            }))
            .on_action(cx.listener(|this, _: &UndoGitChange, _, cx| {
                this.editor().update(cx, |editor, cx| editor.undo_change(cx))
            }))
    }
}
