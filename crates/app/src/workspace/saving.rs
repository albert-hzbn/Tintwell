//! Saving texts here and on hosts, and going back to what was saved.

use std::path::Path;

use gpui::{Context, Task, Window, prelude::*};
use text::{Author, Edit, Snapshot};

use super::{Place, Tab, TabId, Workspace, copies::Send, name, notices::NoticeAction};
use crate::{
    commands::*,
    file::{self, FileError, FileOnDisk},
    problem::Severity,
    ssh::{Opened, RemoteFile, SshError},
};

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
    fn tidy(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = &self.tabs[index];
        // At the end of a line of Markdown, spaces have a meaning.
        let trim = self.settings.trim_on_save && tab.language != "markdown";
        let end_with_break = self.settings.break_at_end;
        if (trim || end_with_break) && !matches!(tab.file, Place::Viewed(_)) {
            tab.editor.update(cx, |e, cx| e.tidy(trim, end_with_break, cx));
        }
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
        if let Some(index) = self.index(id) {
            self.tidy(index, cx);
        }
        match self.index(id) {
            None => Task::ready(false),
            Some(index) => match self.tabs[index].file {
                Place::Local(_) => Task::ready(self.write(id, false, cx)),
                Place::Remote(_) => self.write_remote(id, false, cx),
                Place::New => self.ask_where_to_save(id, window, cx),
                Place::Viewed(_) => {
                    let viewer = self.tabs[index].viewer.clone();
                    let Some(viewer) = viewer.filter(|viewer| viewer.read(cx).is_program()) else {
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
    pub(super) fn write(&mut self, id: TabId, overwrite: bool, cx: &mut Context<Self>) -> bool {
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
                self.tabs[index].cannot_save = false;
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
                self.tabs[index].cannot_save = true;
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

    pub(super) fn overwrite(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        match self.tabs[index].file {
            Place::Remote(_) => self.write_remote(id, true, cx).detach(),
            Place::Viewed(_) => self.send_home(id, Send::Over, cx).detach(),
            _ => drop(self.write(id, true, cx)),
        }
    }
}
