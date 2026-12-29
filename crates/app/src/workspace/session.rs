//! Remembers which files and folder are open, and opens them again at the next start.

use std::{
    fs::File,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{AppContext, Context, Focusable, Task, Window};
use serde_json::{Value, json};

use super::{Place, Workspace};

/// So that going through many tabs writes once.
const DELAY: Duration = Duration::from_secs(1);
/// More than this would make the start slow.
const MOST_FILES: usize = 40;

pub(super) struct Session {
    file: PathBuf,
    /// Held as long as this window is open, so that others neither read nor write.
    _lock: File,
    soon: Option<Task<()>>,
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
        if reopens && self.settings.reopen {
            let read = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
            if let Some(before) = read {
                self.reopen(&before, window, cx);
            }
        }
        self.session = Some(Session { file, _lock: lock, soon: None });
    }

    fn reopen(&mut self, before: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let path = |value: &Value| value.as_str().map(PathBuf::from);
        if let Some(folder) = path(&before["folder"]).filter(|folder| folder.is_dir()) {
            self.folder = folder;
            self.sidebar.visible = before["tree"] == true;
            self.update_tree(cx);
        }
        let mut active = None;
        for (index, open) in before["files"].as_array().into_iter().flatten().take(MOST_FILES).enumerate() {
            // Files that are gone are no reason for a message.
            let Some(path) = path(&open["path"]).filter(|path| path.is_file()) else { continue };
            self.open_path(&path, window, cx);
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
    }

    /// What is open now. Files on hosts need a login, and new texts have no place, so both are left out.
    fn session(&self, cx: &gpui::App) -> Value {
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
