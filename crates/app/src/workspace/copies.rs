//! Copies of files on hosts, and sending back what a program such as AtomForge saves beside them.

use std::{
    collections::HashMap,
    fs, io,
    path::{Component, Path, PathBuf},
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
    ssh::{ABSENT, Connection, SshError, cksum},
};

/// How often to look for files that a program has written without being told to save, such as pictures.
const LOOK: Duration = Duration::from_secs(1);

/// A folder with a file from a host, which only this user can enter.
pub(crate) struct Copy {
    folder: PathBuf,
    is_kept: AtomicBool,
}

impl Copy {
    pub fn new() -> io::Result<Copy> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let time = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.subsec_nanos());
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("te-{}-{number}-{time:x}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails if it exists, so nobody else can have prepared it.
        builder.create(&folder)?;
        Ok(Copy { folder, is_kept: AtomicBool::new(false) })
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
    /// Whether it only shows that there is such a file on the host. It is empty until somebody needs it.
    is_empty: bool,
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

/// The part of a host that was needed so far, with the same folders as there.
pub(crate) struct Home {
    copy: Copy,
    /// The folder here that stands for the one below.
    top: PathBuf,
    /// The whole host, or a folder on it.
    far: String,
    connection: Mutex<Arc<Connection>>,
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

/// Names for folders here, whatever people call their hosts.
fn plain(host: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '@');
    let name: String = host.chars().map(|c| if is_plain(c) || c == '.' { c } else { '_' }).collect();
    if name.contains(is_plain) { name } else { "host".into() }
}

/// Whether a host may have a file with this name, as names from there lead to files here.
fn is_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(part)) if part == name) && parts.next().is_none()
}

impl Known {
    fn same(look: Option<Look>, content: &[u8]) -> Known {
        Known { sent: look, seen: look, stamp: Some(cksum(content)), ..Known::default() }
    }
}

impl Home {
    /// Copies a file of a host, or starts one that is not there yet. Returns where it is here, too.
    pub fn new(
        connection: Arc<Connection>,
        folder: &str,
        name: &str,
        content: Option<&[u8]>,
    ) -> io::Result<(Home, PathBuf)> {
        let copy = Copy::new()?;
        let top = copy.folder.join(plain(&connection.host));
        // If the host does not say where the folder is, only that folder is known.
        let is_whole =
            folder.starts_with('/') && folder.split('/').all(|part| part.is_empty() || is_name(part));
        let far = if is_whole { "/" } else { folder };
        let here = if is_whole { top.join(folder.trim_matches('/')) } else { top.clone() };
        fs::create_dir_all(&here)?;
        let file = here.join(name);
        fs::write(&file, content.unwrap_or_default())?;
        let look = look_of(&file);
        let known = match content {
            Some(content) => Known::same(look, content),
            None => Known { sent: look, seen: look, ..Known::default() },
        };
        let home = Home {
            copy,
            top,
            far: far.to_owned(),
            connection: Mutex::new(connection),
            known: Mutex::default(),
        };
        if let Some(name) = home.name_of(&file) {
            locked(&home.known).insert(name, known);
        }
        Ok((home, file))
    }

    pub fn top(&self) -> &Path {
        &self.top
    }

    pub fn use_connection(&self, connection: &Arc<Connection>) {
        let mut mine = locked(&self.connection);
        if mine.host == connection.host {
            *mine = connection.clone();
        }
    }

    /// The path from the top, with slashes, if it is below that.
    fn name_of(&self, path: &Path) -> Option<String> {
        let parts = path.strip_prefix(&self.top).ok()?.components();
        let parts = parts.map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        });
        Some(parts.collect::<Option<Vec<_>>>()?.join("/"))
    }

    fn on_host(&self, name: &str) -> String {
        format!("{}/{name}", self.far.trim_end_matches('/'))
    }

    /// Gets a file, or what is in a folder. `path` leads there from `folder` on the host, or is a whole path here.
    pub fn fetch(&self, folder: &str, path: &str) -> Result<(), String> {
        if Path::new(path).is_absolute() {
            let Some(name) = self.name_of(Path::new(path)) else { return Ok(()) };
            return self.renew(&name).map_err(|error| error.to_string());
        }
        let whole =
            if self.far == "/" { format!("{}/{path}", folder.trim_matches('/')) } else { path.into() };
        self.renew_file(whole.trim_start_matches('/'), &mut locked(&self.known))
            .map_err(|error| error.to_string())
    }

    fn renew(&self, name: &str) -> Result<(), SshError> {
        let here = self.top.join(name);
        let mut all = locked(&self.known);
        if here.is_file() {
            // What the program has written here is newer.
            let is_mine = all.get(name).is_none_or(|known| known.sent != look_of(&here));
            return if is_mine { Ok(()) } else { self.renew_file(name, &mut all) };
        }
        match self.list(name, &mut all) {
            Err(SshError::Failed(_)) if !here.is_dir() => self.renew_file(name, &mut all),
            listed => listed,
        }
    }

    fn renew_file(&self, name: &str, all: &mut HashMap<String, Known>) -> Result<(), SshError> {
        let connection = locked(&self.connection).clone();
        let content = connection.read(&self.on_host(name))?;
        let here = self.top.join(name);
        let is_same = all.get(name).is_some_and(|known| known.stamp.as_deref() == Some(&cksum(&content)));
        if !is_same || !here.is_file() {
            fs::create_dir_all(here.parent().unwrap_or(&self.top))?;
            fs::write(&here, &content)?;
            all.insert(name.to_owned(), Known::same(look_of(&here), &content));
        }
        Ok(())
    }

    /// Makes a folder look as on the host, with empty files for those that nobody needed yet.
    fn list(&self, name: &str, all: &mut HashMap<String, Known>) -> Result<(), SshError> {
        let connection = locked(&self.connection).clone();
        let entries = connection.entries(&self.on_host(name))?;
        let here = self.top.join(name);
        fs::create_dir_all(&here)?;
        let before = if name.is_empty() { String::new() } else { format!("{name}/") };
        let is_here = |path: &String| path.strip_prefix(&before).is_some_and(|name| !name.contains('/'));
        // What is gone from the host goes here too, unless it was needed.
        let gone = all.iter().filter(|(path, known)| {
            let is_untouched = known.is_empty && known.sent == look_of(&self.top.join(path));
            is_untouched && is_here(path) && !entries.iter().any(|entry| *entry == path[before.len()..])
        });
        for path in gone.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            let _ = fs::remove_file(self.top.join(&path));
            all.remove(&path);
        }
        for entry in entries {
            let (entry, is_folder) = match entry.strip_suffix('/') {
                Some(folder) => (folder, true),
                None => (entry.as_str(), false),
            };
            let path = here.join(entry);
            if !is_name(entry) || path.symlink_metadata().is_ok() {
                continue;
            }
            if is_folder {
                fs::create_dir(&path)?;
            } else {
                fs::write(&path, "")?;
                let look = look_of(&path);
                let known = Known { sent: look, seen: look, is_empty: true, ..Known::default() };
                all.insert(format!("{before}{entry}"), known);
            }
        }
        Ok(())
    }

    /// Sends what differs from the host, and returns whether there is something left. This may take long.
    fn send(&self, what: Send) -> (bool, Option<(String, SshError)>) {
        let mut names = vec![];
        files(&self.top, "", &mut names);
        names.sort();
        let mut all = locked(&self.known);
        let (mut is_left, mut problem) = (false, None);
        for name in names.into_iter().filter(|name| !is_cache(&self.top, name)) {
            let path = self.top.join(&name);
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
                    false => connection.write(&self.on_host(&name), content, expected),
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
        let copy = Copy::new().unwrap();
        fs::write(copy.folder.join("run.dump"), "ITEM: TIMESTEP").unwrap();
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

    #[test]
    fn names_from_hosts_stay_in_their_folder() {
        assert!(["a b.cif", "~x", "é", ".hidden"].iter().all(|name| is_name(name)));
        assert!(["", ".", "..", "a/b", "/a", "a/.."].iter().all(|name| !is_name(name)));
        assert_eq!(plain("me@box.example:22"), "me@box.example_22");
        assert_eq!(plain(".."), "host");
    }
}
