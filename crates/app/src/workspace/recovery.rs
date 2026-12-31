//! Keeps texts that are not saved, so that they come back after a crash or a power failure.
//!
//! Each window has a folder for them, which it locks. A folder that nobody locks is from a window that did not
//! end as it should, so the next window takes over what is in it.

use std::{
    collections::HashMap,
    fs::{self, DirBuilder, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{AppContext, Context, Window};
use serde_json::{Value, json};
use text::{Author, Buffer, Edit, Snapshot};

use super::{Place, TabId, Workspace, notices::NoticeAction, saving::difference};
use crate::{
    editor_view::AT_ONCE,
    file::{FileOnDisk, LANGUAGES},
    problem::Severity,
};

/// How much typing can get lost.
const DELAY: Duration = Duration::from_secs(1);
/// The same for texts that take a while to write.
const LONG_DELAY: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Recovery {
    /// Where all windows have their folders. Without it nothing is kept.
    folder: Option<PathBuf>,
    /// The folder of this window, once there was something to keep, and what locks it.
    own: Option<(PathBuf, File)>,
    /// The versions of the texts that are in it.
    kept: HashMap<TabId, u64>,
    is_running: bool,
    has_warned: bool,
    /// What came back at the start. It goes away as soon as it is in the folder of this window.
    taken: Vec<Taken>,
}

/// The folder of a window that crashed.
struct Taken {
    folder: PathBuf,
    lock: File,
    texts: Vec<PathBuf>,
}

impl Taken {
    fn remove(self) {
        self.texts.iter().for_each(|text| drop(fs::remove_file(text)));
        // One that could not be read keeps the folder there.
        let only_lock = fs::read_dir(&self.folder).is_ok_and(|files| files.count() <= 1);
        drop(self.lock);
        if only_lock {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

/// A text that came back, and where it belongs.
struct Found {
    about: Value,
    text: String,
    /// The file as it is now, its text, and what was not saved.
    file: Option<(FileOnDisk, Buffer, Edit)>,
}

/// A step that brings the folder up to date.
enum Step {
    Write(TabId, Value, Snapshot),
    Remove(TabId),
}

fn file_of(folder: &Path, id: TabId) -> PathBuf {
    folder.join(format!("{}.txt", id.number()))
}

/// Unsaved texts are nobody else's business.
fn make_private(folder: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Makes a folder that no other window has.
fn new_folder(all: &Path) -> io::Result<(PathBuf, File)> {
    if let Some(parent) = all.parent() {
        fs::create_dir_all(parent)?;
    }
    if !all.is_dir() {
        make_private(all).or_else(|error| if all.is_dir() { Ok(()) } else { Err(error) })?;
    }
    let time = std::time::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_nanos());
    for number in 0..100 {
        let folder = all.join(format!("{}-{time:x}-{number}", std::process::id()));
        // It may exist already, or another window that starts now may take it before it is locked.
        if make_private(&folder).is_err() {
            continue;
        }
        let lock = File::create(folder.join("lock"))?;
        if lock.try_lock().is_ok() {
            return Ok((folder, lock));
        }
    }
    Err(io::Error::other("no folder can be made for them"))
}

/// Writes what a text is on the first line, and the text below.
fn write(place: &Path, about: &Value, text: &Snapshot) -> io::Result<()> {
    let new = place.with_extension("tmp");
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = BufWriter::new(options.open(&new)?);
    writeln!(out, "{about}")?;
    for chunk in text.rope().chunks() {
        out.write_all(chunk.as_bytes())?;
    }
    out.into_inner().map_err(|error| error.into_error())?.sync_all()?;
    fs::rename(&new, place)
}

fn read(place: &Path) -> Option<Found> {
    let mut text = String::from_utf8(fs::read(place).ok()?).ok()?;
    // Whatever happened to the first line, the text must not get lost.
    let about = text.split_once('\n').and_then(|(line, _)| serde_json::from_str::<Value>(line).ok());
    if about.is_some() {
        text.drain(..text.find('\n').map_or(0, |end| end + 1));
    }
    let about = about.unwrap_or_default();
    let path = about["path"].as_str().map(PathBuf::from);
    let file = path.and_then(|path| FileOnDisk::load(&path).ok()).map(|(file, buffer)| {
        let edit = difference(&buffer.snapshot(), &text);
        (file, buffer, edit)
    });
    Some(Found { about, text, file })
}

/// Takes over what windows that are gone have left.
fn take_all(all: &Path) -> Vec<(Taken, Vec<Found>)> {
    let folders = fs::read_dir(all).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut folders: Vec<_> = folders.filter(|path| path.is_dir()).collect();
    folders.sort();
    let mut taken = vec![];
    for folder in folders {
        let Ok(lock) = File::create(folder.join("lock")) else { continue };
        if lock.try_lock().is_err() {
            continue;
        }
        let files = fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path());
        let mut files: Vec<_> = files.filter(|path| path.extension().is_some_and(|e| e == "txt")).collect();
        // In the order of their tabs.
        let number = |path: &PathBuf| path.file_stem().and_then(|n| n.to_str()?.parse::<usize>().ok());
        files.sort_by_key(number);
        let read = files.into_iter().filter_map(|path| read(&path).map(|found| (path, found)));
        let (texts, found) = read.unzip();
        taken.push((Taken { folder, lock, texts }, found));
    }
    taken
}

impl Workspace {
    /// Keeps texts that are not saved in this folder from now on, and brings back those of windows that crashed.
    pub fn recover_unsaved(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.recovery.folder = Some(folder.clone());
        let taking = cx.background_spawn(async move { take_all(&folder) });
        cx.spawn_in(window, async move |this, cx| {
            let all = taking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let mut found = vec![];
                for (taken, texts) in all {
                    this.recovery.taken.push(taken);
                    found.extend(texts);
                }
                if !found.is_empty() {
                    this.bring_back(found, window, cx);
                }
                this.note_unsaved(cx);
            });
        })
        .detach();
    }

    fn bring_back(&mut self, found: Vec<Found>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.tab_id();
        let (mut names, mut remarks) = (vec![], vec![]);
        for Found { about, text, file } in found {
            let title = about["title"].as_str().unwrap_or("Untitled").to_owned();
            let is_free = |file: &FileOnDisk| {
                let is_it = |place: &Place| matches!(place, Place::Local(other) if other.path == file.path);
                self.find_text(is_it).and_then(|id| self.index(id)).is_none_or(|i| !self.tabs[i].dirty.1)
            };
            match file.filter(|(file, ..)| is_free(file)) {
                Some((mut file, buffer, edit)) => {
                    let is_other = !file.is_as_known(&about["stamp"]);
                    let on_disk = buffer.snapshot();
                    self.show_opened_here(Place::Local(file.clone()), buffer, window, cx);
                    let now = self.editor().read(cx).editor().snapshot();
                    let edit = if now.rope() == on_disk.rope() { edit } else { difference(&now, &text) };
                    if is_other {
                        // So that saving asks before it replaces what the other program wrote.
                        file.set_known(&about["stamp"]);
                        self.tabs[self.active].file = Place::Local(file);
                        remarks.push(format!("{title} was changed by another program meanwhile."));
                    }
                    let _ = self.editor().update(cx, |view, cx| view.apply(Author::User, vec![edit], cx));
                }
                None => {
                    self.show_opened_here(Place::New, Buffer::new(""), window, cx);
                    let edit = Edit::insert(0, text);
                    let _ = self.editor().update(cx, |view, cx| view.apply(Author::User, vec![edit], cx));
                    let tab = &mut self.tabs[self.active];
                    if about["path"].is_string() || about["host"].is_string() {
                        tab.title = title.clone();
                        remarks.push(match about["host"].as_str() {
                            Some(host) => {
                                format!("{title} is from {host}. Connect, and save it there again.")
                            }
                            None => format!("{title} cannot be opened any more. Save it in another place."),
                        });
                    }
                    let language = LANGUAGES.iter().find(|language| about["language"] == **language);
                    if let Some(language) = language {
                        tab.set_language(language, cx);
                    }
                }
            }
            self.update_dirty(self.tab_id(), cx);
            let place = |name: &str| about[name].as_u64().unwrap_or(0) as usize;
            let (line, column) = (place("line"), place("column"));
            if self.active_viewer().is_none() {
                self.editor().update(cx, |view, cx| {
                    view.update(cx, |e| {
                        e.go_to_line(line, column);
                        vec![]
                    })
                });
            }
            names.push(self.tab().title.clone());
        }
        // An unused empty text is gone now.
        self.activate_tab(before, window, cx);
        let mut text = format!("Unsaved text is back: {}.", names.join(", "));
        remarks.into_iter().for_each(|remark| text = format!("{text} {remark}"));
        self.notify(Severity::Info, text, NoticeAction::None, cx);
    }

    /// The texts that are not saved, and those that no longer have to be kept.
    fn steps(&self, cx: &gpui::App) -> Vec<Step> {
        let mut steps = vec![];
        let mut unsaved = vec![];
        for tab in self.tabs.iter().filter(|tab| tab.dirty.1) {
            let mut about = match &tab.file {
                Place::New => json!({}),
                Place::Local(file) => json!({ "path": file.path.to_str(), "stamp": file.known() }),
                Place::Remote(file) => json!({ "host": file.connection.host }),
                Place::Viewed(_) | Place::Changes(_) => continue,
            };
            unsaved.push(tab.id);
            let editor = tab.editor.read(cx).editor();
            let text = editor.snapshot();
            if self.recovery.kept.get(&tab.id) == Some(&text.version()) {
                continue;
            }
            let at = editor.position();
            about["title"] = tab.title.clone().into();
            about["language"] = tab.language.into();
            about["line"] = at.line.into();
            about["column"] = at.column.into();
            steps.push(Step::Write(tab.id, about, text));
        }
        let kept = self.recovery.kept.keys().copied();
        steps.extend(kept.filter(|id| !unsaved.contains(id)).map(Step::Remove));
        steps
    }

    /// Keeps what is not saved after a moment, and forgets what is.
    pub(super) fn note_unsaved(&mut self, cx: &mut Context<Self>) {
        if self.recovery.folder.is_none() || self.recovery.is_running {
            return;
        }
        self.recovery.is_running = true;
        cx.spawn(async move |this, cx| {
            loop {
                let is_large = this.read_with(cx, |this, cx| {
                    let unsaved = this.tabs.iter().filter(|tab| tab.dirty.1);
                    unsaved
                        .map(|tab| tab.editor.read(cx).editor().buffer().len())
                        .any(|len| len > 10 * AT_ONCE)
                });
                let Ok(is_large) = is_large else { return };
                cx.background_executor().timer(if is_large { LONG_DELAY } else { DELAY }).await;
                let Ok(goes_on) = this.update(cx, |this, cx| this.keep_unsaved(cx)) else { return };
                if !goes_on.await {
                    return;
                }
            }
        })
        .detach();
    }

    /// Brings the folder up to date, and says whether that may be needed again.
    fn keep_unsaved(&mut self, cx: &mut Context<Self>) -> gpui::Task<bool> {
        let steps = self.steps(cx);
        if steps.is_empty() {
            self.recovery.is_running = false;
            // What came back is either in the folder of this window, or was saved or closed.
            let taken = std::mem::take(&mut self.recovery.taken);
            cx.background_spawn(async move { taken.into_iter().for_each(Taken::remove) }).detach();
            return gpui::Task::ready(false);
        }
        let Some(all) = self.recovery.folder.clone() else { return gpui::Task::ready(false) };
        let own = self.recovery.own.as_ref().map(|(folder, _)| folder.clone());
        let work = cx.background_spawn(async move {
            let mut done = vec![];
            let (folder, new) = match own {
                Some(folder) => (folder, None),
                None => match new_folder(&all) {
                    Ok((folder, lock)) => (folder.clone(), Some((folder, lock))),
                    Err(error) => return (None, done, Err(error)),
                },
            };
            for step in steps {
                match step {
                    Step::Write(id, about, text) => {
                        if let Err(error) = write(&file_of(&folder, id), &about, &text) {
                            return (new, done, Err(error));
                        }
                        done.push((id, Some(text.version())));
                    }
                    Step::Remove(id) => {
                        let _ = fs::remove_file(file_of(&folder, id));
                        done.push((id, None));
                    }
                }
            }
            (new, done, Ok(()))
        });
        cx.spawn(async move |this, cx| {
            let (new, done, result) = work.await;
            let next = this.update(cx, |this, cx| {
                if new.is_some() {
                    this.recovery.own = new;
                }
                for (id, version) in done {
                    match version {
                        Some(version) => this.recovery.kept.insert(id, version),
                        None => this.recovery.kept.remove(&id),
                    };
                }
                match result {
                    Ok(()) => gpui::Task::ready(true),
                    Err(error) => this.cannot_keep(error, cx),
                }
            });
            match next {
                Ok(next) => next.await,
                Err(_) => false,
            }
        })
    }

    /// Tries again after the next change, but says it only once.
    fn cannot_keep(&mut self, error: io::Error, cx: &mut Context<Self>) -> gpui::Task<bool> {
        self.recovery.is_running = false;
        if !std::mem::replace(&mut self.recovery.has_warned, true) {
            let text = format!("Unsaved text would not survive a crash: {error}. Save often.");
            self.notify(Severity::Warning, text, NoticeAction::None, cx);
        }
        gpui::Task::ready(false)
    }

    /// The window closes, and whoever uses it knows what was not saved.
    pub(super) fn forget_unsaved(&mut self) {
        self.recovery.folder = None;
        self.recovery.taken.drain(..).for_each(Taken::remove);
        if let Some((folder, lock)) = self.recovery.own.take() {
            drop(lock);
            let _ = fs::remove_dir_all(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_living_windows_are_left_alone() {
        let all = std::env::temp_dir().join(format!("tintwell-unsaved-{}", std::process::id()));
        let (own, lock) = new_folder(&all).unwrap();
        let text = Buffer::new("one\n\"two\"\n").snapshot();
        write(&own.join("3.txt"), &json!({ "title": "a" }), &text).unwrap();
        // A first line that makes no sense belongs to the text.
        fs::write(own.join("12.txt"), "what\nis this").unwrap();
        fs::write(own.join("4.txt"), [0xff, b'\n']).unwrap();
        assert!(take_all(&all).is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&all), mode(&own), mode(&own.join("3.txt"))), (0o700, 0o700, 0o600));
        }
        drop(lock);
        // A program that another test starts has the lock too, until it really runs.
        let mut taken = vec![];
        for _ in 0..200 {
            taken = take_all(&all);
            if !taken.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let (first, texts) = taken.pop().unwrap();
        let texts: Vec<_> = texts.iter().map(|found| found.text.as_str()).collect();
        assert_eq!(texts, ["one\n\"two\"\n", "what\nis this"]);
        first.remove();
        assert!(own.join("4.txt").exists() && !own.join("3.txt").exists(), "what is not understood stays");
        fs::remove_dir_all(all).unwrap();
    }
}
