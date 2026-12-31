//! What the menu of the file tree does: creating, renaming, copying, moving and deleting files, here, on
//! hosts and between them.

use std::path::{Path, PathBuf};

use gpui::{Context, Window, prelude::*};

use super::{Picking, Place, TabId, Workspace, name, notices::NoticeAction, remote::busy, split::Side};
use crate::{
    clipboard::{self, Pasted},
    file,
    picker::{Picker, PickerItem},
    problem::Severity,
    ssh::SshError,
    tree::{Entry, Root, Wish, move_to_trash},
};

/// Files that wait to be pasted.
#[derive(Clone)]
pub(crate) struct Carried {
    root: Root,
    entry: Entry,
    /// Whether they go away where they are.
    is_cut: bool,
    /// What the clipboard got for it. Once it has something else, that counts.
    text: String,
}

/// What a name is asked for.
pub(crate) enum Naming {
    File(Root, PathBuf),
    Folder(Root, PathBuf),
    Rename(Root, Entry),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Removal {
    Trash,
    Forever,
    Keep,
}

impl Workspace {
    pub(crate) fn do_in_tree(&mut self, wish: Wish, window: &mut Window, cx: &mut Context<Self>) {
        let tree = self.sidebar.tree.read(cx);
        let Some((root, entry)) = tree.root().cloned().zip(tree.target()) else { return };
        // New things go into a folder, or beside a file.
        let folder = match entry.is_folder {
            true => entry.path.clone(),
            false => entry.path.parent().map(PathBuf::from).unwrap_or_default(),
        };
        let path = entry.path.to_string_lossy().into_owned();
        match wish {
            Wish::NewFile => self.ask_for_name(Naming::File(root, folder), window, cx),
            Wish::NewFolder => self.ask_for_name(Naming::Folder(root, folder), window, cx),
            Wish::Rename => self.ask_for_name(Naming::Rename(root, entry), window, cx),
            Wish::Delete => self.ask_about_deleting(root, entry, window, cx),
            Wish::OpenBeside => self.drop_file(entry.path, self.tab_id(), Side::Right, window, cx),
            Wish::OpenInTerminal => self.terminal_in(&folder, window, cx),
            Wish::Download => {
                if let Root::Remote(connection, _) = root {
                    self.ask_where_to_download(connection, path, window, cx);
                }
            }
            Wish::ShowChanges => self.show_changes_of(entry.path, window, cx),
            Wish::Reveal => cx.reveal_path(&entry.path),
            Wish::CopyPath => clipboard::copy(path, cx),
            Wish::CopyRelativePath => {
                let relative = entry.path.strip_prefix(root.path()).unwrap_or(&entry.path);
                clipboard::copy(relative.to_string_lossy().into_owned(), cx);
            }
            Wish::Copy | Wish::Cut => {
                // Texts and terminals get the path.
                clipboard::copy(path.clone(), cx);
                self.carried = Some(Carried { root, entry, is_cut: wish == Wish::Cut, text: path });
            }
            Wish::Paste => self.paste_in_tree(root, folder, window, cx),
        }
    }

    fn ask_for_name(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        let (hint, old) = match &naming {
            Naming::File(_, folder) => (format!("Name of the new file in {}", folder.display()), None),
            Naming::Folder(_, folder) => (format!("Name of the new folder in {}", folder.display()), None),
            Naming::Rename(_, entry) => (format!("New name of {}", entry.name), Some(entry.clone())),
        };
        let view = cx.new(|cx| Picker::new(&hint, "Press Enter to confirm, Escape to cancel", vec![], cx));
        if let Some(Entry { name, is_folder, .. }) = old {
            // The ending mostly stays.
            let stem = name.rfind('.').filter(|at| *at > 0 && !is_folder).unwrap_or(name.len());
            view.update(cx, |view, cx| view.fill(&name, 0..stem, cx));
        }
        self.pick(view, Picking::TreeName(naming), window, cx);
    }

    pub(super) fn tree_named(
        &mut self,
        naming: Naming,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = typed.trim().to_owned();
        if typed.is_empty() {
            return;
        }
        if typed.contains(['/', '\0'])
            || cfg!(windows) && typed.contains('\\')
            || [".", ".."].contains(&&*typed)
        {
            let text = format!("{typed} cannot be a name");
            return self.notify(Severity::Error, text, NoticeAction::None, cx);
        }
        match naming {
            Naming::File(root, folder) => {
                let path = root.join(&folder, &typed);
                let (on, new) = (root.clone(), path.clone());
                let done = cx.background_spawn(async move { on.create_file(&new) });
                cx.spawn_in(window, async move |this, cx| {
                    let done = busy(&this, cx, format!("Creating {typed}…"), done).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.changed_in_tree(&format!("{typed} was not created"), done, &[folder], cx) {
                            this.sidebar.tree.update(cx, |t, cx| t.reveal(path.clone(), cx));
                            this.open_from(&root, &path, window, cx);
                        }
                    });
                })
                .detach();
            }
            Naming::Folder(root, folder) => {
                let path = root.join(&folder, &typed);
                let new = path.clone();
                let done = cx.background_spawn(async move { root.create_folder(&new) });
                cx.spawn_in(window, async move |this, cx| {
                    let done = busy(&this, cx, format!("Creating {typed}…"), done).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.changed_in_tree(&format!("{typed} was not created"), done, &[folder], cx) {
                            this.sidebar.tree.update(cx, |t, cx| t.reveal(path, cx));
                        }
                    });
                })
                .detach();
            }
            Naming::Rename(root, entry) if typed != entry.name => {
                let folder = entry.path.parent().map(PathBuf::from).unwrap_or_default();
                let to = root.join(&folder, &typed);
                self.move_in_tree(root, entry, to, window, cx);
            }
            Naming::Rename(..) => {}
        }
    }

    /// Gives something in the tree another name or place, also in the tabs that show it.
    fn move_in_tree(
        &mut self,
        root: Root,
        entry: Entry,
        to: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (on, from, new) = (root.clone(), entry.path.clone(), to.clone());
        let done = cx.background_spawn(async move { on.rename(&from, &new) });
        cx.spawn_in(window, async move |this, cx| {
            let done = busy(&this, cx, format!("Moving {}…", entry.name), done).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let folders = [&entry.path, &to].map(|p| p.parent().map(PathBuf::from).unwrap_or_default());
                if this.changed_in_tree(&format!("{} was not moved", entry.name), done, &folders, cx) {
                    this.tabs_moved(&root, &entry.path, &to, window, cx);
                    this.sidebar.tree.update(cx, |t, cx| {
                        t.note_moved(&entry.path, &to, cx);
                        t.reveal(to, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Shows a failure, or reads folders again after a change. Returns whether it worked.
    fn changed_in_tree(
        &mut self,
        failure: &str,
        done: Result<(), SshError>,
        folders: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> bool {
        // Something may have changed even if not all of it worked.
        self.sidebar.tree.update(cx, |t, cx| folders.iter().for_each(|f| t.note_changed(f.clone(), cx)));
        self.refresh_git(cx);
        if let Err(error) = &done {
            self.remote_error(failure, error, cx);
        }
        done.is_ok()
    }

    fn open_from(&mut self, root: &Root, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match root {
            Root::Local(_) => self.open_path(path, window, cx),
            // Unless the user went to another computer meanwhile.
            Root::Remote(connection, _) if self.remote_host() == Some(&connection.host) => {
                self.open_remote(path.to_string_lossy().into_owned(), window, cx)
            }
            Root::Remote(..) => {}
        }
    }

    /// The tabs with this file, or with files in this folder, and where in it.
    fn tabs_below(&self, root: &Root, path: &Path) -> Vec<(TabId, PathBuf)> {
        let below = self.tabs.iter().filter_map(|tab| {
            let there = match (&tab.file, root) {
                (Place::Remote(file), Root::Remote(c, _)) if file.connection.host == c.host => {
                    PathBuf::from(&file.path)
                }
                (Place::Viewed(viewed), Root::Remote(c, _)) => {
                    let (host, path) = viewed.remote.as_ref()?;
                    (*host == c.host).then(|| PathBuf::from(path))?
                }
                (_, Root::Local(_)) => tab.path()?.to_owned(),
                _ => return None,
            };
            there.strip_prefix(path).ok().map(|inside| (tab.id, inside.to_owned()))
        });
        below.collect()
    }

    /// Lets open tabs follow their files, with what is not saved in them.
    fn tabs_moved(
        &mut self,
        root: &Root,
        from: &Path,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (id, inside) in self.tabs_below(root, from) {
            // Joining nothing would add a slash.
            let path = if inside.as_os_str().is_empty() { to.to_owned() } else { to.join(inside) };
            let Some(index) = self.index(id) else { continue };
            let tab = &mut self.tabs[index];
            match &mut tab.file {
                Place::Local(file) => file.path = path.clone(),
                Place::Remote(file) => file.path = path.to_string_lossy().into_owned(),
                // An extension reads the file by its name, and nothing in such a tab can be lost.
                Place::Viewed(viewed) => {
                    let is_preview = viewed.is_preview;
                    self.remove_tab(id, window, cx);
                    if !is_preview {
                        self.open_from(root, &path, window, cx);
                    }
                    continue;
                }
                Place::New | Place::Changes(_) => continue,
            }
            tab.title = name(&path);
            tab.set_language(file::language(&path), cx);
            if let Some(viewer) = &tab.viewer {
                viewer.update(cx, |viewer, _| viewer.set_path(path));
            }
        }
        self.mark_in_tree(cx);
        cx.notify();
    }

    fn ask_about_deleting(&mut self, root: Root, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let what = if entry.is_folder { "the folder" } else { "the file" };
        let ways = match root {
            Root::Local(_) if !cfg!(windows) => vec![Removal::Trash, Removal::Forever, Removal::Keep],
            _ => vec![Removal::Forever, Removal::Keep],
        };
        let item = |way: &Removal| match way {
            Removal::Trash => PickerItem::new("Move to Trash", ""),
            Removal::Forever => PickerItem::new("Delete Permanently", "cannot be undone"),
            Removal::Keep => PickerItem::new("Cancel", ""),
        };
        let items = ways.iter().map(item).collect();
        let hint = format!("Delete {what} {}?", entry.name);
        let view = cx.new(|cx| Picker::new(&hint, "Choose one of the answers", items, cx));
        self.pick(view, Picking::TreeDelete(root, entry, ways), window, cx);
    }

    pub(super) fn remove_in_tree(
        &mut self,
        root: Root,
        entry: Entry,
        way: Removal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if way == Removal::Keep {
            return;
        }
        let (on, path) = (root.clone(), entry.path.clone());
        let done = cx.background_spawn(async move {
            if way == Removal::Trash { move_to_trash(&path) } else { on.delete(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = busy(&this, cx, format!("Deleting {}…", entry.name), done).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let folder = entry.path.parent().map(PathBuf::from).unwrap_or_default();
                if !this.changed_in_tree(&format!("{} was not deleted", entry.name), done, &[folder], cx) {
                    return;
                }
                // Texts with unsaved changes stay, since nothing else has them now.
                for (id, _) in this.tabs_below(&root, &entry.path) {
                    if this.index(id).is_some_and(|index| !this.tabs[index].dirty.1) {
                        this.remove_tab(id, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Pastes what was copied or cut in the tree, or files that a file manager has copied.
    fn paste_in_tree(&mut self, root: Root, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let pasted = clipboard::pasted(cx);
        let Some(coming @ Pasted::Coming(_)) = pasted else {
            let copied = pasted.as_ref().and_then(Pasted::short_text).unwrap_or_default();
            return self.paste_paths(root, folder, copied, window, cx);
        };
        cx.spawn_in(window, async move |this, cx| {
            coming.clone().arrives().await;
            let copied = coming.short_text().unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| this.paste_paths(root, folder, copied, window, cx));
        })
        .detach();
    }

    fn paste_paths(
        &mut self,
        root: Root,
        folder: PathBuf,
        copied: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let carried = self.carried.take().filter(|carried| carried.text == copied);
        // What was cut can be pasted only once.
        self.carried = carried.clone().filter(|carried| !carried.is_cut);
        let (source, paths) = match carried {
            Some(Carried { root: from, entry, is_cut: true, .. }) if from.is_same_computer(&root) => {
                let to = root.join(&folder, &entry.name);
                if to != entry.path {
                    self.move_in_tree(root, entry, to, window, cx);
                }
                return;
            }
            Some(Carried { root: from, entry, is_cut, .. }) => {
                if is_cut {
                    let text =
                        format!("{} is copied to the other computer. It also stays where it is", entry.name);
                    self.notify(Severity::Info, text, NoticeAction::None, cx);
                }
                (from, vec![entry.path])
            }
            None => (Root::Local(PathBuf::new()), copied.lines().map(PathBuf::from).collect()),
        };
        if paths.is_empty() || paths.iter().any(|path| !path.has_root() || path.file_name().is_none()) {
            let text = "There are no files to paste. Copy some in the file tree or in a file manager first";
            return self.notify(Severity::Info, text, NoticeAction::None, cx);
        }
        let what = if let [path] = &paths[..] { name(path) } else { format!("{} files", paths.len()) };
        let (on, into) = (root.clone(), folder.clone());
        let done = cx.background_spawn(async move {
            let mut last = PathBuf::new();
            for path in paths {
                last = on.copy_from(&source, &path, &into)?;
            }
            Ok(last)
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = busy(&this, cx, format!("Copying {what}…"), done).await;
            let _ = this.update(cx, |this, cx| {
                let last = done.as_ref().ok().cloned();
                this.changed_in_tree(&format!("{what} was not copied"), done.map(drop), &[folder], cx);
                if let Some(last) = last {
                    this.sidebar.tree.update(cx, |t, cx| t.reveal(last, cx));
                }
            });
        })
        .detach();
    }
}
