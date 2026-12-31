//! Opening files of this computer, and remembering them.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

use gpui::{AppContext, Context, PathPromptOptions, Window};

use text::Buffer;

use super::{Place, Tab, Workspace, name, notices::NoticeAction, remote::busy};
use crate::{
    clipboard,
    commands::*,
    editor_view::AT_ONCE,
    file::{FileError, FileOnDisk},
    problem::Severity,
    ssh::{Connection, RemoteFile},
    workspace::extensions::Viewed,
};

const RECENT_LIMIT: usize = 50;

impl Workspace {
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

    /// Opens a file in a new tab, or goes to the tab that has it. Opens folders too.
    pub fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path_then(path, |_, _, _| {}, window, cx);
    }

    /// Opens a file or folder and does something afterwards, even if it could not be opened. Large texts are
    /// read in the background.
    pub(super) fn open_path_then(
        &mut self,
        path: &Path,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path.is_dir() {
            self.open_folder(path, window, cx);
            return then(self, window, cx);
        }
        if let Some(known) = self.extension_for(path).filter(|_| path.exists()) {
            self.view_file(&known, path, window, cx);
            return then(self, window, cx);
        }
        if !self.is_large_text(path) {
            self.show_loaded(path, FileOnDisk::load(path), window, cx);
            return then(self, window, cx);
        }
        if let Some(file) = self.open_file_at(path) {
            self.show_opened(Place::Local(file), Buffer::new(""), window, cx);
            return then(self, window, cx);
        }
        let path = path.to_owned();
        let wanted = path.clone();
        let loading = cx.background_spawn(async move { FileOnDisk::load(&wanted) });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = busy(&this, cx, format!("Opening {}…", name(&path)), loading).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.show_loaded(&path, loaded, window, cx);
                then(this, window, cx);
            });
        })
        .detach();
    }

    /// Whether reading this file would hold up the window.
    pub(super) fn is_large_text(&self, path: &Path) -> bool {
        path.metadata().is_ok_and(|data| data.is_file() && data.len() > AT_ONCE as u64)
            && self.extension_for(path).is_none()
    }

    /// The file of the tab that has it, if there is one.
    fn open_file_at(&self, path: &Path) -> Option<FileOnDisk> {
        let path = path.canonicalize().ok()?;
        self.tabs.iter().find_map(|tab| match &tab.file {
            Place::Local(file) if file.path == path => Some(file.clone()),
            _ => None,
        })
    }

    pub(super) fn show_loaded(
        &mut self,
        path: &Path,
        loaded: Result<(FileOnDisk, Buffer), FileError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match loaded {
            Ok((file, text)) => self.show_opened(Place::Local(file), text, window, cx),
            Err(error) => {
                let text = format!("Cannot open {}: {error}", path.display());
                self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        }
    }

    /// Shows an opened file in a new tab, or goes to the tab that has it.
    pub(crate) fn show_opened(
        &mut self,
        file: Place,
        text: Buffer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match &file {
            Place::Local(file) => Some(file.path.to_string_lossy().into_owned()),
            Place::Remote(file) => Some(file.path.clone()),
            Place::Viewed(Viewed { remote: Some((_, path)), .. }) => Some(path.clone()),
            Place::Viewed(viewed) => Some(viewed.path.to_string_lossy().into_owned()),
            Place::New | Place::Changes(_) => None,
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

    pub(super) fn show_opened_here(
        &mut self,
        file: Place,
        text: Buffer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = |tab: &Tab| match (&tab.file, &file) {
            (Place::Local(a), Place::Local(b)) => a.path == b.path,
            (Place::Remote(a), Place::Remote(b)) => a == b,
            (Place::Viewed(a), Place::Viewed(b)) => a == b,
            (Place::Changes(a), Place::Changes(b)) => a == b,
            _ => false,
        };
        if let Some(index) = self.tabs.iter().position(same) {
            // A new copy from the host may differ from the one before. A program would lose what is not saved.
            if let (Place::Viewed(new), Some(viewer)) = (&file, &self.tabs[index].viewer)
                && new.remote.is_some()
                && !viewer.read(cx).is_program()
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
        self.add_tab(Place::New, Buffer::new(""), window, cx);
    }

    pub(super) fn new_window(&mut self, _: &NewWindow, _: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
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
            if let Place::Viewed(Viewed { home: Some(home), .. }) = &tab.file {
                home.use_connection(connection);
            }
            if let Place::Remote(file) = &mut tab.file
                && file.connection.host == connection.host
            {
                file.connection = connection.clone();
                any = true;
            }
        }
        any
    }

    pub(super) fn copy_path(&mut self, _: &CopyPath, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.current_path() {
            clipboard::copy(path.to_string_lossy().into_owned(), cx);
        }
    }

    pub(super) fn copy_relative_path(
        &mut self,
        _: &CopyRelativePath,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Outside of the folder only the whole path says where it is.
        if let Some(path) = self.path_in_folder().or_else(|| self.current_path()) {
            clipboard::copy(path.to_string_lossy().into_owned(), cx);
        }
    }

    pub(super) fn reveal_file(&mut self, _: &RevealFile, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.tab().path() {
            cx.reveal_path(path);
        }
    }
}
