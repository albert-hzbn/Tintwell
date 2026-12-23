//! Reading and saving files without losing anything.

use std::{
    fmt,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use editor::Comments;
use text::Snapshot;

const BOM: &str = "\u{feff}";

#[derive(Debug)]
pub enum FileError {
    Io(io::Error),
    NotText,
    /// Another program changed the file since it was read or saved here.
    ChangedOnDisk,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileError::Io(error) => error.fmt(f),
            FileError::NotText => {
                f.write_str("the file is not UTF-8 text, which is all that is supported so far")
            }
            FileError::ChangedOnDisk => f.write_str("the file was changed by another program"),
        }
    }
}

impl std::error::Error for FileError {}

impl From<io::Error> for FileError {
    fn from(error: io::Error) -> Self {
        FileError::Io(error)
    }
}

/// Enough to notice that a file was replaced or rewritten.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> io::Result<Stamp> {
    match fs::metadata(path) {
        Ok(m) => Ok(Some((m.modified()?, m.len()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// A file on disk, as this editor last saw it.
#[derive(Clone, Debug)]
pub struct FileOnDisk {
    /// Absolute, with symbolic links resolved, so that saving keeps links in place.
    pub path: PathBuf,
    has_bom: bool,
    stamp: Stamp,
}

impl FileOnDisk {
    /// Reads a file. One that does not exist yet is empty and gets created on saving.
    pub fn open(path: &Path) -> Result<(FileOnDisk, String), FileError> {
        let path = fs::canonicalize(path).or_else(|_| std::path::absolute(path))?;
        // Taken before reading: a change in between is then noticed when saving.
        let stamp = stamp(&path)?;
        let bytes = if stamp.is_some() { fs::read(&path)? } else { vec![] };
        let mut text = String::from_utf8(bytes).map_err(|_| FileError::NotText)?;
        let has_bom = text.starts_with(BOM);
        if has_bom {
            text.drain(..BOM.len());
        }
        Ok((FileOnDisk { path, has_bom, stamp }, text))
    }

    /// A place for saving a new text or a copy. What is there now gets replaced on saving.
    pub fn at(path: &Path) -> Result<FileOnDisk, FileError> {
        let path = fs::canonicalize(path).or_else(|_| std::path::absolute(path))?;
        Ok(FileOnDisk { stamp: stamp(&path)?, path, has_bom: false })
    }

    /// Saves by writing a new file and moving it into place, so that a crash or full disk leaves
    /// the old content intact.
    pub fn save(&mut self, text: &Snapshot, overwrite: bool) -> Result<(), FileError> {
        if !overwrite && stamp(&self.path)? != self.stamp {
            return Err(FileError::ChangedOnDisk);
        }
        let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
        let folder = self.path.parent().ok_or_else(invalid)?;
        let name = self.path.file_name().ok_or_else(invalid)?.to_string_lossy();
        let temporary = folder.join(format!(".{name}.{}.tmp", std::process::id()));
        let written = self.write(&temporary, text).and_then(|()| fs::rename(&temporary, &self.path));
        if let Err(error) = written {
            let _ = fs::remove_file(&temporary);
            return Err(error.into());
        }
        self.stamp = stamp(&self.path)?;
        Ok(())
    }

    fn write(&self, temporary: &Path, text: &Snapshot) -> io::Result<()> {
        let file = File::options().write(true).create_new(true).open(temporary)?;
        if let Ok(existing) = fs::metadata(&self.path) {
            file.set_permissions(existing.permissions())?;
        }
        let mut out = BufWriter::new(file);
        if self.has_bom {
            out.write_all(BOM.as_bytes())?;
        }
        for chunk in text.rope().chunks() {
            out.write_all(chunk.as_bytes())?;
        }
        out.into_inner().map_err(|e| e.into_error())?.sync_all()
    }
}

/// The languages to choose from, by VS Code's ids.
pub const LANGUAGES: &[&str] = &[
    "plaintext",
    "c",
    "cpp",
    "css",
    "go",
    "html",
    "java",
    "javascript",
    "javascriptreact",
    "json",
    "jsonc",
    "markdown",
    "python",
    "rust",
    "shellscript",
    "toml",
    "typescript",
    "typescriptreact",
    "yaml",
];

pub fn comments(language: &str) -> Comments {
    let c_block = Some(("/*", "*/"));
    let (line, block) = match language {
        "c" | "cpp" | "go" | "java" | "javascript" | "javascriptreact" | "json" | "jsonc" | "rust"
        | "typescript" | "typescriptreact" => (Some("//"), c_block),
        "css" => (None, c_block),
        "html" | "markdown" => (None, Some(("<!--", "-->"))),
        "python" | "shellscript" | "toml" | "yaml" => (Some("#"), None),
        _ => (None, None),
    };
    Comments { line, block }
}

/// VS Code's language id for a file.
pub fn language(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if matches!(name, "tsconfig.json" | "jsconfig.json" | "settings.json" | ".eslintrc") {
        return "jsonc";
    }
    match path.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "jsx" => "javascriptreact",
        "tsx" => "typescriptreact",
        "json" => "json",
        "jsonc" => "jsonc",
        "md" => "markdown",
        "html" | "htm" => "html",
        "css" => "css",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        "go" => "go",
        "java" => "java",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "sh" | "bash" => "shellscript",
        _ => "plaintext",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use text::Buffer;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("texteditor-file-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn snapshot(text: &str) -> Snapshot {
        Buffer::new(text).snapshot()
    }

    #[test]
    fn saving_keeps_bom_line_endings_and_leaves_no_temporary_files() {
        let folder = folder("bom");
        let path = folder.join("a.txt");
        fs::write(&path, "\u{feff}one\r\ntwo\n").unwrap();
        let (mut file, text) = FileOnDisk::open(&path).unwrap();
        assert_eq!(text, "one\r\ntwo\n");
        file.save(&snapshot("one\r\nTWO\n"), false).unwrap();
        file.save(&snapshot("one\r\nTWO!\n"), false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}one\r\nTWO!\n");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn changes_by_others_are_not_overwritten() {
        let folder = folder("changed");
        let path = folder.join("a.txt");
        fs::write(&path, "mine").unwrap();
        let (mut file, _) = FileOnDisk::open(&path).unwrap();
        fs::write(&path, "theirs, longer").unwrap();
        assert!(matches!(file.save(&snapshot("new"), false), Err(FileError::ChangedOnDisk)));
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs, longer");
        file.save(&snapshot("new"), true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn new_and_binary_files() {
        let folder = folder("new");
        let (mut file, text) = FileOnDisk::open(&folder.join("new.txt")).unwrap();
        assert_eq!(text, "");
        file.save(&snapshot("hi"), false).unwrap();
        assert_eq!(fs::read_to_string(folder.join("new.txt")).unwrap(), "hi");
        fs::write(folder.join("binary"), [0xff, 0xfe, 0]).unwrap();
        assert!(matches!(FileOnDisk::open(&folder.join("binary")), Err(FileError::NotText)));
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn saving_keeps_links_and_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folder = folder("links");
        let (path, link) = (folder.join("run.sh"), folder.join("link"));
        fs::write(&path, "x").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
        symlink(&path, &link).unwrap();
        let (mut file, _) = FileOnDisk::open(&link).unwrap();
        file.save(&snapshot("y"), false).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&path).unwrap(), "y");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o750);
        fs::remove_dir_all(folder).unwrap();
    }
}
