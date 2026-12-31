//! Saving texts here and on hosts, and going back to what was saved.

use std::path::Path;

use futures::{FutureExt, channel::oneshot, future::join_all};
use gpui::{Context, Task, Window, prelude::*};
use text::{Author, Edit, Snapshot};

use super::{Place, Saving, Tab, TabId, Workspace, copies::Send, name, notices::NoticeAction};
use crate::{
    commands::*,
    editor_view::{AT_ONCE, Done},
    file::{self, FileError, FileOnDisk},
    problem::Severity,
    ssh::{Opened, RemoteFile, SshError},
};

/// The place that a text was read from, and what differs there. Or why it could not be read.
pub(super) type Reverted = Result<(Place, Edit), String>;

/// Turns the old text into the new one. Replacing only what differs keeps the cursor and scroll position.
pub(super) fn difference(old: &Snapshot, new: &str) -> Edit {
    let old = old.text();
    let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let rest = old[start..].bytes().rev().zip(new[start..].bytes().rev());
    let mut end = rest.take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    Edit::new(start..old.len() - end, &new[start..new.len() - end])
}

impl Workspace {
    pub(super) fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_where_to_save(self.tab().id, window, cx).detach();
    }

    pub(super) fn save_all(&mut self, _: &SaveAll, window: &mut Window, cx: &mut Context<Self>) {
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

    /// Cleans up a text as the settings want it, right before it is saved.
    fn tidy(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Done> {
        let tab = &self.tabs[index];
        // At the end of a line of Markdown, spaces have a meaning.
        let trim = self.settings.trim_on_save && tab.language != "markdown";
        let end_with_break = self.settings.break_at_end;
        let is_wanted = (trim || end_with_break) && !matches!(tab.file, Place::Viewed(_));
        tab.editor.update(cx, |e, cx| if is_wanted { e.tidy(trim, end_with_break, cx) } else { None })
    }

    /// Saves a tab, asking for a place if it has none. The result tells whether it was saved.
    pub(super) fn save_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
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
        let Some(index) = self.index(id) else { return Task::ready(false) };
        // What was asked for before belongs in the file.
        if let Some(done) = self.tabs[index].editor.read(cx).when_done() {
            return self.save_after(id, done, Self::save_tab, window, cx);
        }
        if let Some(tidied) = self.tidy(index, cx) {
            return self.save_after(id, tidied.map(drop), Self::save_tidied, window, cx);
        }
        self.save_tidied(id, window, cx)
    }

    /// Saves when something else is done. Closing the tab waits for that.
    fn save_after(
        &mut self,
        id: TabId,
        done: impl Future<Output = ()> + 'static,
        save: fn(&mut Self, TabId, &mut Window, &mut Context<Self>) -> Task<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let (sender, waiting) = oneshot::channel();
        let waiting = waiting.shared();
        if let Some(index) = self.index(id) {
            let before = self.tabs[index].waiting.replace(waiting.clone());
            // One that waits already is not forgotten.
            if let Some(before) = before.filter(|before| before.peek().is_none()) {
                self.tabs[index].waiting = Some(before);
            }
        }
        cx.spawn_in(window, async move |this, cx| {
            done.await;
            let saved = match this.update_in(cx, |this, window, cx| save(this, id, window, cx)) {
                Ok(saved) => saved.await,
                Err(_) => false,
            };
            let _ = sender.send(saved);
        })
        .detach();
        cx.spawn(async move |_, _| waiting.await == Ok(true))
    }

    fn save_tidied(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        match self.index(id) {
            None => Task::ready(false),
            Some(index) => match self.tabs[index].file {
                Place::Local(_) => self.write(id, false, cx),
                Place::Remote(_) => self.write_remote(id, false, cx),
                Place::New => self.ask_where_to_save(id, window, cx),
                Place::Changes(_) => Task::ready(false),
                Place::Viewed(_) => {
                    let viewer = self.tabs[index].viewer.clone();
                    let Some(viewer) = viewer.filter(|viewer| viewer.read(cx).is_program()) else {
                        self.cannot_save_page(id, cx);
                        return Task::ready(false);
                    };
                    // It may ask for a name, and hears nothing while it is not on screen.
                    self.activate(index, window, cx);
                    let saved = viewer.update(cx, |viewer, cx| viewer.save_program(cx));
                    cx.spawn(async move |this, cx| {
                        if !saved.await {
                            return false;
                        }
                        match this.update(cx, |this, cx| this.send_home(id, Send::All, cx)) {
                            Ok(sent) => sent.await,
                            Err(_) => false,
                        }
                    })
                }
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
            Place::Viewed(_) | Place::Changes(_) => return Task::ready(false),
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
                    Task::ready(false)
                }
                _ => Task::ready(false),
            });
            match saved {
                Ok(saved) => saved.await,
                Err(_) => false,
            }
        })
    }

    /// Saves a tab in a new place, where it stays from then on.
    fn save_to(&mut self, id: TabId, path: &Path, cx: &mut Context<Self>) -> Task<bool> {
        let Some(index) = self.index(id) else { return Task::ready(false) };
        let file = match FileOnDisk::at(path) {
            Ok(file) => file,
            Err(error) => {
                self.notify(Severity::Error, format!("Not saved: {error}"), NoticeAction::None, cx);
                return Task::ready(false);
            }
        };
        if self.tabs.iter().any(|t| t.id != id && t.path() == Some(&file.path)) {
            let text = format!("Not saved: {} is open in another tab", name(&file.path));
            self.notify(Severity::Error, text, NoticeAction::None, cx);
            return Task::ready(false);
        }
        let new_path = file.path.clone();
        let old = std::mem::replace(&mut self.tabs[index].file, Place::Local(file));
        // The dialog has already asked about replacing an existing file.
        let writing = self.write(id, true, cx);
        cx.spawn(async move |this, cx| {
            let saved = writing.await;
            let _ = this.update(cx, |this, cx| {
                let Some(index) = this.index(id) else { return };
                let tab = &mut this.tabs[index];
                if !saved {
                    tab.file = old;
                    return;
                }
                tab.title = name(&new_path);
                tab.set_language(file::language(&new_path), cx);
                this.note_recent(new_path.clone());
                this.saved_in_tree(new_path, true, cx);
                this.refresh_git(cx);
                cx.notify();
            });
            saved
        })
    }

    /// Writes the file in the background, since disks can take long. The result tells whether that worked. Failures
    /// are shown. The tab counts as changed until everything is on the disk.
    pub(super) fn write(&mut self, id: TabId, overwrite: bool, cx: &mut Context<Self>) -> Task<bool> {
        let Some(index) = self.index(id) else { return Task::ready(false) };
        let tab = &mut self.tabs[index];
        if let Some(before) = tab.saving.clone() {
            // Two at once would disturb each other. The later one saves what was typed until its turn.
            return cx.spawn(async move |this, cx| {
                let saved = before.await == Ok(true);
                let again = this.update(cx, |this, cx| {
                    let is_done = saved && this.index(id).is_none_or(|index| !this.tabs[index].dirty.1);
                    if is_done && !overwrite { Task::ready(true) } else { this.write(id, overwrite, cx) }
                });
                match again {
                    Ok(again) => again.await,
                    Err(_) => false,
                }
            });
        }
        let Place::Local(file) = &tab.file else { return Task::ready(false) };
        let mut file = file.clone();
        tab.editor.update(cx, |e, _| e.seal());
        let snapshot = tab.editor.read(cx).editor().snapshot();
        let (done, saving) = oneshot::channel();
        let saving = saving.shared();
        tab.saving = Some(saving.clone());
        let text = snapshot.clone();
        let writing = cx.background_spawn(async move {
            let result = file.save(&text, overwrite);
            (file, result)
        });
        // Not even closing the tab stops this.
        cx.spawn(async move |this, cx| {
            let (file, result) = writing.await;
            let saved = result.is_ok();
            let _ = this.update(cx, |this, cx| this.finish_write(id, file, snapshot, result, cx));
            let _ = done.send(saved);
        })
        .detach();
        cx.spawn(async move |_, _| saving.await == Ok(true))
    }

    fn finish_write(
        &mut self,
        id: TabId,
        saved: FileOnDisk,
        text: Snapshot,
        result: Result<(), FileError>,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let Some(index) = self.index(id) else { return };
        let tab = &mut self.tabs[index];
        tab.saving = None;
        let path = saved.path.clone();
        // The text may have got another place meanwhile, and is not saved there.
        if !matches!(&tab.file, Place::Local(file) if file.path == path) {
            return;
        }
        self.notices.retain(|n| !matches!(n.action, NoticeAction::Overwrite(tab) if tab == id));
        let tab = &mut self.tabs[index];
        match result {
            Ok(()) => {
                tab.file = Place::Local(saved);
                tab.mark_saved(text);
                tab.cannot_save = false;
                // The user may have typed on in the meantime.
                self.update_dirty(id, cx);
                let settings = self.settings_file.clone();
                if let Some(file) = settings.filter(|f| f.canonicalize().is_ok_and(|f| f == path)) {
                    self.use_settings(file, cx);
                }
                self.shortcuts_saved(&path, cx);
                self.refresh_git(cx);
                self.note_unsaved(cx);
                // A change after this one may have waited for it.
                self.save_soon(id, cx);
            }
            Err(error) => {
                let changed = matches!(error, FileError::ChangedOnDisk);
                let action = if changed { NoticeAction::Overwrite(id) } else { NoticeAction::None };
                tab.cannot_save = true;
                self.notify(Severity::Error, format!("{} not saved: {error}", name(&path)), action, cx);
            }
        }
    }

    /// Waits for texts that are being changed in the background, and for files that are being written.
    pub(super) fn when_written(
        &self,
        ids: &[TabId],
        cx: &Context<Self>,
    ) -> Option<impl Future<Output = ()> + use<>> {
        let tabs: Vec<_> = self.tabs.iter().filter(|tab| ids.contains(&tab.id)).collect();
        let is_running = |saving: &Saving| saving.peek().is_none();
        let running = tabs.iter().flat_map(|tab| [tab.saving.clone(), tab.waiting.clone()]).flatten();
        let running: Vec<_> = running.filter(is_running).collect();
        let changing: Vec<_> = tabs.iter().filter_map(|tab| tab.editor.read(cx).when_done()).collect();
        let is_any = !running.is_empty() || !changing.is_empty();
        is_any.then_some(async move {
            join_all(changing).await;
            join_all(running).await;
        })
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
                self.update_dirty(id, cx);
                self.note_unsaved(cx);
                if let Place::Remote(file) = &self.tabs[index].file {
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
        let version = self.editor().read(cx).editor().buffer().version();
        if let Place::Viewed(viewed) = &self.tab().file {
            return match viewed.remote.clone() {
                Some((_, path)) => self.open_remote(path, window, cx),
                None => self.start_viewer(id, window, cx),
            };
        }
        if let Place::Remote(file) = &self.tab().file {
            let (connection, path) = (file.connection.clone(), file.path.clone());
            let old = self.editor().read(cx).editor().snapshot();
            let opening = cx.background_spawn(async move {
                match connection.open(&path) {
                    Ok(Opened::File(file, text)) => Some(Ok((Place::Remote(file), difference(&old, &text)))),
                    Ok(Opened::Folder(_)) => None,
                    Err(error) => Some(Err(error.to_string())),
                }
            });
            return self.finish_revert(id, version, opening, cx);
        }
        let Some(path) = self.tab().path().map(Path::to_owned) else { return };
        let old = self.editor().read(cx).editor().snapshot();
        let is_large = old.len() > AT_ONCE || self.is_large_text(&path);
        let read = move || {
            let opened = FileOnDisk::open(&path).map_err(|error| error.to_string())?;
            Ok((Place::Local(opened.0), difference(&old, &opened.1)))
        };
        if is_large {
            let reading = cx.background_spawn(async move { Some(read()) });
            return self.finish_revert(id, version, reading, cx);
        }
        self.take_reverted(id, version, read(), cx);
    }

    fn finish_revert(
        &mut self,
        id: TabId,
        version: u64,
        reading: Task<Option<Reverted>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            if let Some(read) = reading.await {
                let _ = this.update(cx, |this, cx| this.take_reverted(id, version, read, cx));
            }
        })
        .detach();
    }

    /// Puts what was saved into a text, unless somebody typed on since `version`.
    pub(super) fn take_reverted(&mut self, id: TabId, version: u64, read: Reverted, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        let editor = self.tabs[index].editor.clone();
        let (file, edit) = match read {
            Ok(_) if editor.read(cx).editor().buffer().version() != version => {
                let text = "Not reverted, because the text was changed meanwhile. Revert it again";
                return self.notify(Severity::Warning, text.to_owned(), NoticeAction::None, cx);
            }
            Ok(read) => read,
            Err(error) => {
                let text = format!("Cannot revert: {error}");
                return self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        };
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
        self.note_unsaved(cx);
        cx.notify();
    }

    pub(super) fn overwrite(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        match self.tabs[index].file {
            Place::Remote(_) => self.write_remote(id, true, cx).detach(),
            Place::Viewed(_) => self.send_home(id, Send::Over, cx).detach(),
            _ => self.write(id, true, cx).detach(),
        }
    }
}
