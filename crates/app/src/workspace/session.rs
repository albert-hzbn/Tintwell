//! Remembers which files and folder are open, and opens them again at the next start.

use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{AppContext, Context, Focusable, Task, Window};
use serde_json::{Value, json};
use text::Buffer;

use super::{Place, Workspace, remote::busy};
use crate::file::FileOnDisk;

/// So that going through many tabs writes once.
const DELAY: Duration = Duration::from_secs(1);
/// More than this would make the start slow.
const MOST_FILES: usize = 40;

pub(super) struct Session {
    file: PathBuf,
    /// Held as long as this window is open, so that others neither read nor write.
    _lock: File,
    soon: Option<Task<()>>,
    /// What was open before, until all of it is open again.
    reopening: Option<Value>,
}

impl Workspace {
    /// Keeps what is open in this file, unless another window does that already. With `reopens`, opens what
    /// is in it, if the settings want that. They must be known before.
    pub fn use_session(&mut self, file: PathBuf, reopens: bool, window: &mut Window, cx: &mut Context<Self>) {
        let _ = file.parent().map(std::fs::create_dir_all);
        let Ok(lock) = File::create(file.with_extension("lock")) else { return };
        if lock.try_lock().is_err() {
            return;
        }
        let read = || std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let before: Option<Value> = if reopens && self.settings.reopen { read() } else { None };
        self.session = Some(Session { file, _lock: lock, soon: None, reopening: before.clone() });
        if let Some(before) = before {
            self.reopen(before, window, cx);
        }
    }

    fn reopen(&mut self, before: Value, window: &mut Window, cx: &mut Context<Self>) {
        let path = |value: &Value| value.as_str().map(PathBuf::from);
        if let Some(folder) = path(&before["folder"]).filter(|folder| folder.is_dir()) {
            self.folder = folder;
            self.sidebar.visible = before["tree"] == true;
            self.update_tree(cx);
        }
        let paths = before["files"].as_array().into_iter().flatten().take(MOST_FILES);
        let paths = paths.filter_map(|open| path(&open["path"]));
        let large: Vec<_> = paths.filter(|path| self.is_large_text(path)).collect();
        if large.is_empty() {
            return self.reopen_files(&before, HashMap::new(), window, cx);
        }
        // All of them wait for the large ones, so that they stay in their order.
        let loading = cx.background_spawn(async move {
            let loaded =
                large.into_iter().filter_map(|path| Some((path.clone(), FileOnDisk::load(&path).ok()?)));
            loaded.collect()
        });
        let shown = self.tab_id();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = busy(&this, cx, "Opening files…".into(), loading).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Somebody may work on something else already.
                let other = (this.tab_id() != shown || this.is_dirty()).then(|| this.tab_id());
                this.reopen_files(&before, loaded, window, cx);
                if let Some(id) = other {
                    this.activate_tab(id, window, cx);
                }
            });
        })
        .detach();
    }

    fn reopen_files(
        &mut self,
        before: &Value,
        mut loaded: HashMap<PathBuf, (FileOnDisk, Buffer)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = |value: &Value| value.as_str().map(PathBuf::from);
        let mut active = None;
        for (index, open) in before["files"].as_array().into_iter().flatten().take(MOST_FILES).enumerate() {
            // Files that are gone are no reason for a message.
            let Some(path) = path(&open["path"]).filter(|path| path.is_file()) else { continue };
            match loaded.remove(&path) {
                Some((file, text)) => self.show_opened(Place::Local(file), text, window, cx),
                None => self.open_path(&path, window, cx),
            }
            if self.tab().path() != Some(&path) {
                continue;
            }
            if before["active"] == index {
                active = Some(self.tab_id());
            }
            let place = |name: &str| open[name].as_u64().unwrap_or(0) as usize;
            let (line, column) = (place("line"), place("column"));
            if self.active_viewer().is_none() {
                self.editor().update(cx, |editor, cx| {
                    editor.update(cx, |e| {
                        e.go_to_line(line, column);
                        vec![]
                    })
                });
            }
        }
        if let Some(id) = active {
            self.activate_tab(id, window, cx);
        }
        window.focus(&self.focus_handle(cx), cx);
        if let Some(session) = &mut self.session {
            session.reopening = None;
        }
    }

    /// What is open now. Files on hosts need a login, and new texts have no place, so both are left out.
    fn session(&self, cx: &gpui::App) -> Value {
        if let Some(before) = self.session.as_ref().and_then(|session| session.reopening.clone()) {
            return before;
        }
        let mut active = None;
        let mut files = vec![];
        for tab in &self.tabs {
            let path: &Path = match (&tab.file, tab.path()) {
                (Place::Local(_) | Place::Viewed(_), Some(path)) => path,
                _ => continue,
            };
            let Some(path) = path.to_str() else { continue };
            if tab.id == self.tab_id() {
                active = Some(files.len());
            }
            let at = tab.editor.read(cx).editor().position();
            files.push(json!({ "path": path, "line": at.line, "column": at.column }));
        }
        json!({ "folder": self.folder.to_str(), "tree": self.has_tree(), "files": files, "active": active })
    }

    /// Writes down what is open after a moment.
    pub(super) fn note_session(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else { return };
        session.soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            let work = this.update(cx, |this, cx| {
                let file = this.session.as_ref().map(|session| session.file.clone())?;
                this.settings.reopen.then(|| (file, this.session(cx)))
            });
            if let Ok(Some((file, now))) = work {
                cx.background_spawn(async move { write(&file, &now) }).await;
            }
        }));
    }

    /// Writes down what is open at once, since the window closes.
    pub(super) fn end_session(&mut self, cx: &mut Context<Self>) {
        crate::clipboard::catch_up(cx);
        let now = self.settings.reopen.then(|| self.session(cx));
        if let Some(session) = &mut self.session {
            session.soon = None;
            if let Some(now) = now {
                write(&session.file, &now);
            }
        }
    }
}

/// Losing this is no reason to bother anyone.
fn write(file: &Path, now: &Value) {
    let new = file.with_extension("tmp");
    if std::fs::write(&new, now.to_string()).is_ok() {
        let _ = std::fs::rename(&new, file);
    }
}
