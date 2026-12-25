//! Copies of files on hosts, and sending back what a program such as AtomForge saves beside them.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use gpui::{AppContext, Context, Task};

use super::{Place, TabId, Workspace, notices::NoticeAction};
use crate::{
    problem::Severity,
    ssh::{ABSENT, Connection, SshError, cksum, join},
};

/// How often to look for files that a program has written without being told to save, such as pictures.
const LOOK: Duration = Duration::from_secs(1);

/// A folder with a file from a host, which only this user can enter.
pub(crate) struct Copy {
    folder: PathBuf,
    is_kept: AtomicBool,
}

impl Copy {
    /// Writes the file, and returns its path too.
    pub fn new(name: &str, content: &[u8]) -> io::Result<(Copy, PathBuf)> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let time = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.subsec_nanos());
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("te-{}-{number}-{time:x}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails if it exists, so nobody else can have prepared it.
        builder.create(&folder)?;
        let copy = Copy { folder, is_kept: AtomicBool::new(false) };
        let path = copy.folder.join(name);
        fs::write(&path, content)?;
        Ok((copy, path))
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        if !self.is_kept.load(Ordering::Relaxed) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

/// When a file was written, and its length.
type Look = (SystemTime, u64);

/// A file in the copy.
#[derive(Default)]
struct Known {
    /// How it looked when it was the same as on the host.
    sent: Option<Look>,
    /// How it looked last, to leave out what is still being written.
    seen: Option<Look>,
    /// How it looked when it could not be sent.
    failed: Option<Look>,
    /// Whether the user has to say first that the one on the host may be replaced.
    is_refused: bool,
    /// The checksum of what is on the host, as far as this editor knows.
    stamp: Option<String>,
}

/// What to send.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Send {
    /// What is complete and did not fail before.
    Settled,
    /// All that did not fail before.
    New,
    /// All, as the user has asked for it.
    All,
    /// All, and over what other programs wrote on the host.
    Over,
}

/// A copy, and the folder on a host that it belongs to.
pub(crate) struct Home {
    copy: Copy,
    connection: Mutex<Arc<Connection>>,
    folder: String,
    known: Mutex<HashMap<String, Known>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

fn look_of(path: &Path) -> Option<Look> {
    let about = path.symlink_metadata().ok().filter(|about| about.is_file())?;
    Some((about.modified().ok()?, about.len()))
}

/// The files in a folder and below, by their paths from there.
fn files(folder: &Path, before: &str, all: &mut Vec<String>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let path = format!("{before}{name}");
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => files(&entry.path(), &format!("{path}/"), all),
            Ok(kind) if kind.is_file() => all.push(path),
            _ => {}
        }
    }
}

/// Whether a program made this only to be faster the next time, as AtomForge does for large files.
fn is_cache(folder: &Path, name: &str) -> bool {
    let of = name.strip_suffix(".afcloud").is_some_and(|of| folder.join(of).is_file());
    of || name.ends_with(".afcloud-part") || name.ends_with(".afcloud.probe")
}

impl Home {
    /// `folder` is where the file is on the host, and `is_there` tells whether it is.
    pub fn new(
        copy: Copy,
        connection: Arc<Connection>,
        folder: String,
        name: &str,
        content: &[u8],
        is_there: bool,
    ) -> Home {
        let look = look_of(&copy.folder.join(name));
        let stamp = is_there.then(|| cksum(content));
        let known = Known { sent: look, seen: look, stamp, ..Known::default() };
        let known = Mutex::new([(name.to_owned(), known)].into());
        Home { copy, connection: Mutex::new(connection), folder, known }
    }

    pub fn use_connection(&self, connection: &Arc<Connection>) {
        let mut mine = locked(&self.connection);
        if mine.host == connection.host {
            *mine = connection.clone();
        }
    }

    /// Notes that a file came from the host just now.
    pub fn fetched(&self, name: &str, content: &[u8]) {
        let look = look_of(&self.copy.folder.join(name));
        let known = Known { sent: look, seen: look, stamp: Some(cksum(content)), ..Known::default() };
        locked(&self.known).insert(name.to_owned(), known);
    }

    /// Sends what differs from the host, and returns whether there is something left. This may take long.
    fn send(&self, what: Send) -> (bool, Option<(String, SshError)>) {
        let mut names = vec![];
        files(&self.copy.folder, "", &mut names);
        names.sort();
        let mut all = locked(&self.known);
        let (mut is_left, mut problem) = (false, None);
        for name in names.into_iter().filter(|name| !is_cache(&self.copy.folder, name)) {
            let path = self.copy.folder.join(&name);
            let Some(look) = look_of(&path) else { continue };
            let known = all.entry(name.clone()).or_default();
            if known.sent == Some(look) {
                continue;
            }
            let was_seen = known.seen.replace(look) == Some(look);
            let has_failed = known.failed == Some(look);
            let waits = what == Send::Settled && !was_seen;
            if waits || has_failed && matches!(what, Send::Settled | Send::New) {
                is_left = true;
                continue;
            }
            let expected = match (what, known.is_refused) {
                (Send::Over, true) => "any",
                _ => known.stamp.as_deref().unwrap_or(ABSENT),
            };
            let connection = locked(&self.connection).clone();
            let sent = fs::read(&path).map_err(SshError::from).and_then(|content| {
                let stamp = cksum(&content);
                match expected == stamp {
                    // It was written again as it was.
                    true => Ok(stamp),
                    false => connection.write(&join(&self.folder, &name), content, expected),
                }
            });
            match sent {
                Ok(stamp) => {
                    *known =
                        Known { sent: Some(look), seen: Some(look), stamp: Some(stamp), ..Known::default() }
                }
                Err(error) => {
                    is_left = true;
                    known.failed = Some(look);
                    known.is_refused = matches!(error, SshError::Changed | SshError::Exists);
                    problem.get_or_insert((name, error));
                }
            }
        }
        (is_left, problem)
    }
}

impl Workspace {
    /// The copy of a tab in which a program works on a file of a host.
    fn home_of(&self, id: TabId, cx: &gpui::App) -> Option<Arc<Home>> {
        let tab = &self.tabs[self.index(id)?];
        let Place::Viewed(viewed) = &tab.file else { return None };
        viewed.home.clone().filter(|_| tab.viewer.as_ref().is_some_and(|viewer| viewer.read(cx).is_program()))
    }

    /// Whether a program has something that is not saved, or that is not on its host yet.
    pub(super) fn program_unsaved(&mut self, id: TabId, is_unsaved: bool, cx: &mut Context<Self>) {
        let is_far = self.home_of(id, cx).is_some();
        if is_unsaved || !is_far {
            self.set_unsaved(id, is_unsaved, cx);
        } else {
            // It has saved, so now the host gets it. Until then, the tab stays unsaved.
            self.send_home(id, Send::New, cx).detach();
        }
    }

    fn set_unsaved(&mut self, id: TabId, is_unsaved: bool, cx: &mut Context<Self>) {
        if let Some(index) = self.index(id)
            && std::mem::replace(&mut self.tabs[index].dirty.1, is_unsaved) != is_unsaved
        {
            cx.notify();
        }
    }

    /// Sends to the host what the program in a tab has saved. The result is whether all of it is there.
    pub(super) fn send_home(&mut self, id: TabId, what: Send, cx: &mut Context<Self>) -> Task<bool> {
        let Some(home) = self.home_of(id, cx) else { return Task::ready(true) };
        let sending = cx.background_spawn(async move { home.send(what) });
        cx.spawn(async move |this, cx| {
            let (is_left, problem) = sending.await;
            let _ = this.update(cx, |this, cx| {
                let Some(index) = this.index(id) else { return };
                let viewer = this.tabs[index].viewer.as_ref();
                let is_unsaved = viewer.is_some_and(|viewer| viewer.read(cx).is_unsaved());
                this.set_unsaved(id, is_unsaved || is_left, cx);
                let Some((name, error)) = problem else { return };
                this.notices.retain(|n| !matches!(n.action, NoticeAction::Overwrite(tab) if tab == id));
                let host = match &this.tabs[index].file {
                    Place::Viewed(viewed) => viewed.remote.as_ref().map(|(host, _)| host.clone()),
                    _ => None,
                };
                let action = match (&error, host) {
                    (SshError::Changed | SshError::Exists, _) => NoticeAction::Overwrite(id),
                    (SshError::NeedsLogin, Some(host)) => NoticeAction::Reconnect(host),
                    _ => NoticeAction::None,
                };
                this.notify(Severity::Error, format!("{name} not saved on the host: {error}"), action, cx);
            });
            !is_left
        })
    }

    /// Looks for files that the program in a tab writes, as long as the tab is there.
    pub(super) fn watch_home(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        let Place::Viewed(viewed) = &mut self.tabs[index].file else { return };
        if viewed.home.is_none() || viewed.watch.is_some() {
            return;
        }
        viewed.watch = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let Ok(sent) = this.update(cx, |this, cx| this.send_home(id, Send::Settled, cx)) else {
                    return;
                };
                sent.await;
            }
        }));
    }

    /// Sends what a program wrote right before its tab closed. If that fails, the copy stays.
    pub(super) fn send_last(&mut self, home: Arc<Home>, cx: &mut Context<Self>) {
        let last = home.clone();
        let sending = cx.background_spawn(async move { last.send(Send::New) });
        cx.spawn(async move |this, cx| {
            let (_, Some((name, error))) = sending.await else { return };
            home.copy.is_kept.store(true, Ordering::Relaxed);
            let folder = home.copy.folder.display();
            let text = format!("{name} not saved on the host: {error}. It is kept in {folder}");
            let _ = this.update(cx, |this, cx| this.notify(Severity::Error, text, NoticeAction::None, cx));
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_programs_keep_to_be_faster_stays_here() {
        let (copy, _) = Copy::new("run.dump", b"ITEM: TIMESTEP").unwrap();
        fs::create_dir(copy.folder.join("more")).unwrap();
        fs::write(copy.folder.join("more/a.png"), "").unwrap();
        let mut names = vec![];
        files(&copy.folder, "", &mut names);
        names.sort();
        assert_eq!(names, ["more/a.png", "run.dump"]);
        assert!(is_cache(&copy.folder, "run.dump.afcloud"));
        assert!(!is_cache(&copy.folder, "chosen.afcloud"));
        let folder = copy.folder.clone();
        drop(copy);
        assert!(!folder.exists());
    }
}
