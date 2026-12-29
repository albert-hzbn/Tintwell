//! The folder that the tree shows, here or on a host, and changing the files in it.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};

use crate::ssh::{self, Connection, Download, Downloaded, SshError};

type Result<T> = std::result::Result<T, SshError>;

/// The folder that is shown.
#[derive(Clone)]
pub enum Root {
    Local(PathBuf),
    Remote(Arc<Connection>, String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_folder: bool,
}

impl Root {
    pub(crate) fn path(&self) -> PathBuf {
        match self {
            Root::Local(path) => path.clone(),
            Root::Remote(_, path) => path.into(),
        }
    }

    pub(super) fn is_same_place(&self, other: &Root) -> bool {
        self.is_same_computer(other) && self.path() == other.path()
    }

    pub(crate) fn is_same_computer(&self, other: &Root) -> bool {
        match (self, other) {
            (Root::Local(_), Root::Local(_)) => true,
            (Root::Remote(a, _), Root::Remote(b, _)) => a.host == b.host,
            _ => false,
        }
    }

    pub(crate) fn join(&self, folder: &Path, name: &str) -> PathBuf {
        match self {
            Root::Local(_) => folder.join(name),
            // Always with slashes, whatever this computer uses.
            Root::Remote(..) => ssh::join(&folder.to_string_lossy(), name).into(),
        }
    }

    /// What the tree shows of a folder, other folders first.
    pub(super) fn list(&self, folder: &Path) -> Result<Vec<Entry>> {
        let mut entries = self.list_all(folder)?;
        entries.retain(|e| e.name != ".git" && e.name != ".DS_Store");
        entries.sort_by_cached_key(|e| (!e.is_folder, e.name.to_lowercase(), e.name.clone()));
        Ok(entries)
    }

    fn list_all(&self, folder: &Path) -> Result<Vec<Entry>> {
        let mut entries = vec![];
        match self {
            Root::Local(_) => {
                for entry in fs::read_dir(folder)?.flatten() {
                    let path = entry.path();
                    // Follows links, unlike the type in the entry.
                    let is_folder = path.is_dir();
                    entries.push(Entry { name: crate::workspace::name(&path), path, is_folder });
                }
            }
            Root::Remote(connection, _) => {
                for name in connection.list(&text(folder))?.1 {
                    let (name, is_folder) = match name.strip_suffix('/') {
                        Some(name) => (name.to_owned(), true),
                        None => (name, false),
                    };
                    entries.push(Entry { path: self.join(folder, &name), name, is_folder });
                }
            }
        }
        Ok(entries)
    }

    /// Creates an empty file. One that is there already stays as it is.
    pub(crate) fn create_file(&self, path: &Path) -> Result<()> {
        self.write_new(path, vec![], false)
    }

    pub(crate) fn create_folder(&self, path: &Path) -> Result<()> {
        match self {
            Root::Local(_) => fs::create_dir(path).map_err(explained),
            Root::Remote(connection, _) => connection.create_folder(&text(path)),
        }
    }

    /// Gives a file or folder another name or place, but never that of another one.
    pub(crate) fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        match self {
            Root::Local(_) if fs::symlink_metadata(to).is_ok() => Err(SshError::Exists),
            Root::Local(_) => fs::rename(from, to).map_err(explained),
            Root::Remote(connection, _) => connection.rename(&text(from), &text(to)),
        }
    }

    /// Deletes a file, or a folder with everything in it, for good.
    pub(crate) fn delete(&self, path: &Path) -> Result<()> {
        if matches!(self, Root::Local(_)) && path.parent().is_none_or(|folder| folder.parent().is_none()) {
            return Err(SshError::Failed("this cannot be deleted".into()));
        }
        match self {
            // A link to a folder goes away, and not what is in the folder.
            Root::Local(_) if fs::symlink_metadata(path)?.is_dir() => Ok(fs::remove_dir_all(path)?),
            Root::Local(_) => Ok(fs::remove_file(path)?),
            Root::Remote(connection, _) => connection.delete(&text(path)),
        }
    }

    /// Copies a file, or a folder with everything in it, from this or another computer into a folder here.
    /// If the name is taken, the copy gets another one. Returns where the copy is.
    pub(crate) fn copy_from(&self, source: &Root, from: &Path, folder: &Path) -> Result<PathBuf> {
        let same = self.is_same_computer(source);
        if same && folder.starts_with(from) {
            return Err(SshError::Failed("a folder cannot be copied into itself".into()));
        }
        let taken: Vec<_> = self.list_all(folder)?.into_iter().map(|e| e.name).collect();
        let to = self.join(folder, &free_name(&crate::workspace::name(from), &taken));
        match (self, source) {
            (Root::Remote(connection, _), _) if same => connection.copy(&text(from), &text(&to))?,
            _ => {
                let is_folder = match source {
                    Root::Local(_) => from.is_dir(),
                    Root::Remote(connection, _) => connection.is_folder(&text(from))?,
                };
                self.receive(source, from, is_folder, &to)?;
            }
        }
        Ok(to)
    }

    /// Downloads a file or folder of this host into a folder of this computer, where nothing is replaced.
    pub(crate) fn download(&self, from: &Path, folder: &Path, download: &Download) -> Result<Downloaded> {
        let Root::Remote(connection, _) = self else {
            return Err(SshError::Failed("this is on this computer already".into()));
        };
        let free = || {
            let taken = fs::read_dir(folder)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned());
            Ok(folder.join(free_name(&crate::workspace::name(from), &taken.collect::<Vec<_>>())))
        };
        connection.download(&text(from), folder, free, download)
    }

    fn receive(&self, source: &Root, from: &Path, is_folder: bool, to: &Path) -> Result<()> {
        if is_folder {
            self.create_folder(to)?;
            for entry in source.list_all(from)? {
                // Links to folders may lead around in a circle.
                let is_link = matches!(source, Root::Local(_)) && entry.path.is_symlink();
                if !(entry.is_folder && is_link) {
                    self.receive(source, &entry.path, entry.is_folder, &self.join(to, &entry.name))?;
                }
            }
            return Ok(());
        }
        match (self, source) {
            (Root::Local(_), Root::Local(_)) => {
                fs::copy(from, to)?;
                Ok(())
            }
            (_, Root::Local(_)) => self.write_new(to, fs::read(from)?, runs(from)),
            (_, Root::Remote(connection, _)) => self.write_new(to, connection.read(&text(from))?, false),
        }
    }

    fn write_new(&self, path: &Path, content: Vec<u8>, runs: bool) -> Result<()> {
        match self {
            Root::Local(_) => {
                let mut file =
                    fs::File::options().write(true).create_new(true).open(path).map_err(explained)?;
                Ok(file.write_all(&content)?)
            }
            Root::Remote(connection, _) => connection.write_new(&text(path), content, runs),
        }
    }
}

/// Puts a file or folder of this computer where the desktop keeps what was deleted.
pub(crate) fn move_to_trash(path: &Path) -> Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/trash")
    } else {
        let mut command = Command::new("gio");
        command.args(["trash", "--"]);
        command
    };
    let done = command.arg(path).stdin(Stdio::null()).output();
    let done =
        done.map_err(|_| SshError::Failed("this desktop has no trash that the editor can use".into()))?;
    if done.status.success() {
        return Ok(());
    }
    Err(SshError::Failed(String::from_utf8_lossy(&done.stderr).trim().to_owned()))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn explained(error: std::io::Error) -> SshError {
    match error.kind() {
        std::io::ErrorKind::AlreadyExists => SshError::Exists,
        _ => error.into(),
    }
}

#[cfg(unix)]
fn runs(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o100 != 0)
}

#[cfg(not(unix))]
fn runs(_: &Path) -> bool {
    false
}

/// A name that is not taken: `a.txt`, then `a copy.txt`, then `a copy 2.txt`.
fn free_name(name: &str, taken: &[String]) -> String {
    let (stem, ending) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    let copies = (1..).map(|n| match n {
        1 => format!("{stem} copy{ending}"),
        n => format!("{stem} copy {n}{ending}"),
    });
    let mut names = std::iter::once(name.to_owned()).chain(copies);
    // Some systems take `A` and `a` for the same.
    let is_free = |name: &String| !taken.iter().any(|t| t.to_lowercase() == name.to_lowercase());
    names.find(is_free).expect("endless names")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_get_names_that_are_free() {
        let taken = ["a.txt", "a copy.txt", ".env", "src"].map(str::to_owned);
        assert_eq!(free_name("b.txt", &taken), "b.txt");
        assert_eq!(free_name("A.txt", &taken), "A copy 2.txt");
        assert_eq!(free_name(".env", &taken), ".env copy");
        assert_eq!(free_name("src", &taken), "src copy");
    }

    #[test]
    fn nothing_is_replaced() {
        let folder = std::env::temp_dir().join(format!("tintwell-root-{}", std::process::id()));
        fs::create_dir_all(folder.join("deep/er")).unwrap();
        fs::write(folder.join("a"), "a").unwrap();
        fs::write(folder.join("deep/er/b"), "b").unwrap();
        let root = Root::Local(folder.clone());
        assert_eq!(root.create_file(&folder.join("a")), Err(SshError::Exists));
        assert_eq!(root.create_folder(&folder.join("deep")), Err(SshError::Exists));
        assert_eq!(root.rename(&folder.join("a"), &folder.join("deep/er/b")), Err(SshError::Exists));
        assert_eq!(fs::read_to_string(folder.join("a")).unwrap(), "a");
        let copy = root.copy_from(&root, &folder.join("deep"), &folder).unwrap();
        assert_eq!(copy, folder.join("deep copy"));
        assert_eq!(fs::read_to_string(copy.join("er/b")).unwrap(), "b");
        assert!(root.copy_from(&root, &folder.join("deep"), &folder.join("deep/er")).is_err());
        root.delete(&copy).unwrap();
        assert!(!copy.exists() && folder.join("deep/er/b").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
