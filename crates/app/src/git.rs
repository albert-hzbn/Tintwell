//! What Git knows about a folder: its branch, which files have changed, and how they were in the last commit.
//!
//! It asks the system's `git`, which may take long, so nothing here is for the thread of the window. Git can be
//! told by the files of a repository to run programs. Those may come from anywhere, so that is turned off.

pub mod lines;

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

use text::{Buffer, Snapshot};

/// How a file differs from the last commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Git does not know it yet.
    New,
    /// It will be in the next commit for the first time.
    Added,
    Changed,
    Renamed,
    Deleted,
    /// A merge could not decide what is right.
    Conflict,
}

impl Kind {
    /// The letter for it in lists, which is that of Git, where new files have none.
    pub fn letter(self) -> &'static str {
        match self {
            Kind::New => "U",
            Kind::Added => "A",
            Kind::Changed => "M",
            Kind::Renamed => "R",
            Kind::Deleted => "D",
            Kind::Conflict => "!",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Kind::New => "new",
            Kind::Added => "added",
            Kind::Changed => "changed",
            Kind::Renamed => "renamed",
            Kind::Deleted => "deleted",
            Kind::Conflict => "in conflict",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub kind: Kind,
    /// Where it was in the last commit, if that is another place.
    pub from: Option<PathBuf>,
}

/// The state of a repository when it was read.
#[derive(Debug, PartialEq)]
pub struct Repository {
    pub top: PathBuf,
    /// The name of the branch, or the start of the commit if there is none.
    pub branch: String,
    /// By path. A folder with nothing but new files is there itself.
    pub changes: BTreeMap<PathBuf, Change>,
    own_files: Vec<PathBuf>,
    pub stamp: Stamp,
}

/// Is another one after a commit, or whatever else Git was told to do.
pub type Stamp = Vec<Option<SystemTime>>;

impl Repository {
    /// Reads the repository that a folder is in. None if there is none, or Git cannot be used.
    pub fn read(folder: &Path) -> Option<Repository> {
        if !is_inside(folder) {
            return None;
        }
        let places = ask(folder, ["rev-parse", "--show-toplevel", "--absolute-git-dir"])?;
        let places = String::from_utf8(places).ok()?;
        let mut places = places.lines().map(PathBuf::from);
        let (top, own) = (places.next()?, places.next()?);
        let own_files: Vec<_> = ["HEAD", "index", "logs/HEAD"].iter().map(|name| own.join(name)).collect();
        // Taken before, so that a change in between is noticed.
        let stamp = stamp(&own_files);
        let args = [
            "status",
            "--porcelain=v2",
            "--branch",
            "--no-ahead-behind",
            "--untracked-files=normal",
            // Looking into them would use their settings.
            "--ignore-submodules=dirty",
            "-z",
        ];
        let status = command(&top).args(filters_off(&top)).args(args).output().ok()?;
        if !status.status.success() {
            return None;
        }
        let (branch, changes) = parse(&status.stdout, &top);
        Some(Repository { top, branch, changes, own_files, stamp })
    }

    /// Looks whether Git was used since the repository was read.
    pub fn stamp_now(&self) -> Stamp {
        stamp(&self.own_files)
    }

    /// How a file has changed, also if all of its folder is new.
    pub fn change(&self, path: &Path) -> Option<&Change> {
        let is_new = |change: &&Change| change.kind == Kind::New;
        let around = || path.ancestors().skip(1).take_while(|folder| folder.starts_with(&self.top));
        self.changes.get(path).or_else(|| around().find_map(|folder| self.changes.get(folder).filter(is_new)))
    }
}

/// The hosts on which a repository is published, such as `github.com`. Asks nobody but the repository.
pub fn hosts(top: &Path) -> Vec<String> {
    let names = ask(top, ["config", "-z", "--get-regexp", r"^remote\..*\.url$"]).unwrap_or_default();
    let names = String::from_utf8_lossy(&names);
    // Each has its name, a line break and the address.
    let mut hosts: Vec<_> = names.split('\0').filter_map(|one| host_of(one.split_once('\n')?.1)).collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// The host in an address as Git knows them: `https://host/…`, `ssh://me@host:22/…` or `me@host:…`.
fn host_of(address: &str) -> Option<String> {
    let (start, is_url) = match address.split_once("://") {
        Some((_, rest)) => (rest.split('/').next()?, true),
        None => (address.split_once(':')?.0, false),
    };
    let host = start.rsplit('@').next()?;
    let host = if is_url { host.split(':').next()? } else { host };
    (!host.is_empty() && !host.contains(['/', '\\'])).then(|| host.to_lowercase())
}

/// A file as it was in the last commit. `from` is where it was then, if that is another place. None if it was
/// not there, is not text, or if there is no repository.
pub fn committed(path: &Path, from: Option<&Path>) -> Option<Snapshot> {
    let path = from.unwrap_or(path);
    // Its folder may be gone.
    let folder = path.ancestors().skip(1).find(|folder| folder.is_dir())?;
    if !is_inside(folder) {
        return None;
    }
    let mut object = OsString::from("HEAD:./");
    object.push(path.strip_prefix(folder).ok()?);
    let bytes = ask(folder, [OsString::from("cat-file"), "blob".into(), object])?;
    let text = String::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    // Only a note about where the content is.
    if text.starts_with("version https://git-lfs.github.com/") || text.contains('\0') {
        return None;
    }
    Some(Buffer::try_new(text).ok()?.snapshot())
}

/// Looks for a repository without starting a program, since many folders are in none.
fn is_inside(folder: &Path) -> bool {
    folder.ancestors().any(|folder| folder.join(".git").exists())
}

fn stamp(files: &[PathBuf]) -> Stamp {
    files.iter().map(|file| fs::metadata(file).and_then(|data| data.modified()).ok()).collect()
}

fn command(folder: &Path) -> Command {
    let mut command = Command::new("git");
    // Nothing is written, fetched or asked, and no program is run to watch the files.
    command
        .current_dir(folder)
        .args(["--no-optional-locks", "--no-pager", "-c", "core.fsmonitor=false"])
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    // Git sets these for the editor that it starts to write a message.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX", "GIT_OBJECT_DIRECTORY"] {
        command.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    command
}

fn ask<A: AsRef<std::ffi::OsStr>>(folder: &Path, args: impl IntoIterator<Item = A>) -> Option<Vec<u8>> {
    let done = command(folder).args(args).output().ok()?;
    done.status.success().then_some(done.stdout)
}

/// Turns off the programs that the repository itself wants to be run over its files. Those that the user has
/// set up for all repositories stay, such as for large files.
fn filters_off(top: &Path) -> Vec<String> {
    let args = ["config", "--show-scope", "--includes", "--name-only", "-z", "--get-regexp", r"^filter\."];
    let names = ask(top, args).unwrap_or_default();
    let names = String::from_utf8_lossy(&names).into_owned();
    let mut parts = names.split('\0');
    let mut off = vec![];
    while let (Some(scope), Some(name)) = (parts.next(), parts.next()) {
        if matches!(scope, "local" | "worktree") {
            let value = if name.ends_with(".required") { "false" } else { "" };
            off.extend(["-c".to_owned(), format!("{name}={value}")]);
        }
    }
    off
}

#[cfg(unix)]
fn path_of(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::from_bytes(bytes).into()
}

#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

/// Reads what `git status --porcelain=v2 -z` says. What it does not know is left out.
fn parse(status: &[u8], top: &Path) -> (String, BTreeMap<PathBuf, Change>) {
    let (mut branch, mut commit) = (String::new(), String::new());
    let mut changes = BTreeMap::new();
    let mut entries = status.split(|byte| *byte == 0);
    while let Some(entry) = entries.next() {
        let (kind, rest) = entry.split_at(entry.len().min(2));
        // The path is behind this many words.
        let path_after = |words: usize| {
            let path = rest.splitn(words + 1, |byte| *byte == b' ').nth(words)?;
            Some(top.join(path_of(path)))
        };
        let states = rest.get(..2).unwrap_or_default();
        let (path, kind, from) = match kind {
            b"# " => {
                let text = String::from_utf8_lossy(rest);
                if let Some(name) = text.strip_prefix("branch.head ") {
                    branch = name.to_owned();
                } else if let Some(id) = text.strip_prefix("branch.oid ") {
                    commit = id.chars().take(8).collect();
                }
                continue;
            }
            // The slash at the end of a folder goes away.
            b"? " => (Some(top.join(path_of(rest)).components().collect()), Kind::New, None),
            b"1 " => {
                let kind = match states {
                    [_, b'D'] | [b'D', b'.'] => Kind::Deleted,
                    [b'A', _] | [_, b'A'] => Kind::Added,
                    _ => Kind::Changed,
                };
                (path_after(7), kind, None)
            }
            b"2 " => {
                let from = entries.next().map(|from| top.join(path_of(from)));
                let kind = if states.ends_with(b"D") { Kind::Deleted } else { Kind::Renamed };
                (path_after(8), kind, from)
            }
            b"u " => (path_after(9), Kind::Conflict, None),
            _ => continue,
        };
        if let Some(path) = path {
            changes.insert(path, Change { kind, from });
        }
    }
    (if branch == "(detached)" { commit } else { branch }, changes)
}

#[cfg(test)]
mod tests;
