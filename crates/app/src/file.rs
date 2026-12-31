//! Reading and saving files without losing anything.

use std::{
    fmt,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use editor::Comments;
use serde_json::{Value, json};
use text::{Buffer, Snapshot};

const BOM: &str = "\u{feff}";

#[derive(Debug)]
pub enum FileError {
    Io(io::Error),
    NotText,
    /// Another program changed the file since it was read or saved here.
    ChangedOnDisk,
    TooLarge,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileError::Io(error) => error.fmt(f),
            FileError::NotText => {
                f.write_str("the file is not UTF-8 text, which is all that is supported so far")
            }
            FileError::TooLarge => f.write_str("the file is larger than 4 GB, which is not supported"),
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
        if stamp.is_some_and(|(_, length)| length > u32::MAX as u64) {
            return Err(FileError::TooLarge);
        }
        let bytes = if stamp.is_some() { fs::read(&path)? } else { vec![] };
        let mut text = String::from_utf8(bytes).map_err(|_| FileError::NotText)?;
        let has_bom = text.starts_with(BOM);
        if has_bom {
            text.drain(..BOM.len());
        }
        Ok((FileOnDisk { path, has_bom, stamp }, text))
    }

    /// Reads a file, and prepares its text for editing. For large files this belongs in the background.
    pub fn load(path: &Path) -> Result<(FileOnDisk, Buffer), FileError> {
        let (file, text) = Self::open(path)?;
        let text = Buffer::try_new(&text).map_err(|_| FileError::TooLarge)?;
        Ok((file, text))
    }

    /// A place for saving a new text or a copy. What is there now gets replaced on saving.
    pub fn at(path: &Path) -> Result<FileOnDisk, FileError> {
        let path = fs::canonicalize(path).or_else(|_| std::path::absolute(path))?;
        Ok(FileOnDisk { stamp: stamp(&path)?, path, has_bom: false })
    }

    /// When the file was changed and how long it was, as far as this editor knows. For `set_known`.
    pub fn known(&self) -> Value {
        let time = |time: SystemTime| time.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        self.stamp
            .map_or(Value::Null, |(at, length)| json!([time(at).as_secs(), time(at).subsec_nanos(), length]))
    }

    /// Whether the file is as it was when `known` was written down.
    pub fn is_as_known(&self, known: &Value) -> bool {
        self.known() == *known
    }

    /// Takes the file for one that was seen earlier, so that saving notices what happened to it since.
    pub fn set_known(&mut self, known: &Value) {
        let part = |index: usize| known.get(index).and_then(Value::as_u64);
        self.stamp = part(0).zip(part(1)).zip(part(2)).and_then(|((seconds, nanos), length)| {
            let time =
                Duration::new(seconds, u32::try_from(nanos).ok().filter(|nanos| *nanos < 1_000_000_000)?);
            Some((SystemTime::UNIX_EPOCH.checked_add(time)?, length))
        });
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
    "bat",
    "bibtex",
    "c",
    "clojure",
    "cmake",
    "coffeescript",
    "cpp",
    "crystal",
    "csharp",
    "css",
    "csv",
    "dart",
    "diff",
    "dockerfile",
    "dotenv",
    "elixir",
    "elm",
    "erlang",
    "fish",
    "fortran",
    "fsharp",
    "git-commit",
    "glsl",
    "go",
    "graphql",
    "groovy",
    "haskell",
    "html",
    "ignore",
    "ini",
    "java",
    "javascript",
    "javascriptreact",
    "json",
    "jsonc",
    "julia",
    "kotlin",
    "latex",
    "less",
    "lisp",
    "lua",
    "makefile",
    "markdown",
    "matlab",
    "nginx",
    "nim",
    "nix",
    "objective-c",
    "ocaml",
    "odin",
    "pascal",
    "perl",
    "php",
    "powershell",
    "properties",
    "proto",
    "python",
    "r",
    "ruby",
    "rust",
    "sass",
    "scala",
    "scss",
    "shellscript",
    "solidity",
    "sql",
    "svelte",
    "swift",
    "tcl",
    "terraform",
    "toml",
    "typescript",
    "typescriptreact",
    "typst",
    "viml",
    "vue",
    "wgsl",
    "xml",
    "yaml",
    "zig",
];

pub fn comments(language: &str) -> Comments {
    let c_block = Some(("/*", "*/"));
    let (line, block) = match language {
        "c" | "cpp" | "csharp" | "dart" | "glsl" | "go" | "groovy" | "java" | "javascript"
        | "javascriptreact" | "json" | "jsonc" | "kotlin" | "less" | "objective-c" | "odin" | "php"
        | "proto" | "rust" | "sass" | "scala" | "scss" | "solidity" | "swift" | "typescript"
        | "typescriptreact" | "typst" | "wgsl" => (Some("//"), c_block),
        "css" => (None, c_block),
        "zig" => (Some("//"), None),
        "html" | "markdown" | "svelte" | "vue" | "xml" => (None, Some(("<!--", "-->"))),
        "cmake" | "coffeescript" | "crystal" | "dockerfile" | "dotenv" | "elixir" | "fish" | "git-commit"
        | "graphql" | "ignore" | "makefile" | "nginx" | "perl" | "properties" | "python" | "r" | "ruby"
        | "shellscript" | "tcl" | "toml" | "yaml" => (Some("#"), None),
        "julia" => (Some("#"), Some(("#=", "=#"))),
        "nim" => (Some("#"), Some(("#[", "]#"))),
        "nix" | "terraform" => (Some("#"), c_block),
        "powershell" => (Some("#"), Some(("<#", "#>"))),
        "elm" | "haskell" => (Some("--"), Some(("{-", "-}"))),
        "lua" => (Some("--"), Some(("--[[", "]]"))),
        "sql" => (Some("--"), c_block),
        "fsharp" => (Some("//"), Some(("(*", "*)"))),
        "ocaml" => (None, Some(("(*", "*)"))),
        "pascal" => (Some("//"), Some(("{", "}"))),
        "bibtex" | "erlang" | "latex" | "matlab" => (Some("%"), None),
        "clojure" | "ini" | "lisp" => (Some(";"), None),
        "bat" => (Some("rem"), None),
        "fortran" => (Some("!"), None),
        "viml" => (Some("\""), None),
        _ => (None, None),
    };
    Comments { line, block }
}

/// The quotes that come in pairs. In words and in names such as `'a`, one stands alone.
pub fn quotes(language: &str) -> &'static str {
    match language {
        "plaintext" | "csv" | "diff" | "git-commit" | "ignore" | "viml" => "",
        "bibtex" | "clojure" | "haskell" | "latex" | "lisp" | "ocaml" | "rust" | "typst" => "\"",
        "markdown" => "`",
        "go" | "javascript" | "javascriptreact" | "shellscript" | "svelte" | "typescript"
        | "typescriptreact" | "vue" => "\"'`",
        _ => "\"'",
    }
}

/// VS Code's language id for a file.
pub fn language(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    match name {
        "tsconfig.json" | "jsconfig.json" | "settings.json" | ".eslintrc" => return "jsonc",
        "Dockerfile" | "Containerfile" => return "dockerfile",
        "Makefile" | "makefile" | "GNUmakefile" => return "makefile",
        "CMakeLists.txt" => return "cmake",
        "Cargo.lock" | "poetry.lock" | "uv.lock" | "Pipfile" => return "toml",
        "Gemfile" | "Rakefile" | "Vagrantfile" | "Podfile" | "Fastfile" => return "ruby",
        "Jenkinsfile" => return "groovy",
        "COMMIT_EDITMSG" | "MERGE_MSG" => return "git-commit",
        ".gitignore" | ".dockerignore" | ".npmignore" | ".ignore" => return "ignore",
        ".bashrc" | ".bash_profile" | ".bash_aliases" | ".profile" | ".zshrc" | ".zshenv" | ".zprofile" => {
            return "shellscript";
        }
        ".vimrc" => return "viml",
        ".gitconfig" | ".gitmodules" | ".editorconfig" | ".npmrc" => return "ini",
        "nginx.conf" => return "nginx",
        _ if name == ".env" || name.starts_with(".env.") => return "dotenv",
        _ if name.starts_with("Dockerfile.") => return "dockerfile",
        _ => {}
    }
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "bat" | "cmd" => "bat",
        "bib" => "bibtex",
        "c" | "h" => "c",
        "clj" | "cljs" | "cljc" | "edn" => "clojure",
        "cmake" => "cmake",
        "coffee" => "coffeescript",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "ipp" | "inl" => "cpp",
        "cr" => "crystal",
        "cs" | "csx" => "csharp",
        "css" => "css",
        "csv" => "csv",
        "dart" => "dart",
        "diff" | "patch" => "diff",
        "dockerfile" => "dockerfile",
        "ex" | "exs" => "elixir",
        "elm" => "elm",
        "erl" | "hrl" => "erlang",
        "fish" => "fish",
        "f90" | "f95" | "f03" | "f08" => "fortran",
        "fs" | "fsi" | "fsx" => "fsharp",
        "glsl" | "vert" | "frag" | "comp" | "geom" => "glsl",
        "go" => "go",
        "graphql" | "gql" => "graphql",
        "groovy" | "gradle" => "groovy",
        "hs" => "haskell",
        "html" | "htm" | "xhtml" => "html",
        "ini" | "cfg" | "conf" | "service" | "desktop" => "ini",
        "java" => "java",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "json" | "webmanifest" | "ipynb" => "json",
        "jsonc" | "code-workspace" => "jsonc",
        "jl" => "julia",
        "kt" | "kts" => "kotlin",
        "tex" | "sty" | "cls" => "latex",
        "less" => "less",
        "lisp" | "cl" | "el" | "scm" => "lisp",
        "lua" => "lua",
        "mk" => "makefile",
        "md" | "markdown" => "markdown",
        "nim" => "nim",
        "nix" => "nix",
        "m" | "mm" => "objective-c",
        "ml" | "mli" => "ocaml",
        "odin" => "odin",
        "pas" => "pascal",
        "pl" | "pm" => "perl",
        "php" | "phtml" => "php",
        "ps1" | "psm1" | "psd1" => "powershell",
        "properties" => "properties",
        "proto" => "proto",
        "py" | "pyi" | "pyw" => "python",
        "r" => "r",
        "rb" | "rake" | "gemspec" => "ruby",
        "rs" => "rust",
        "sass" => "sass",
        "scala" | "sbt" | "sc" => "scala",
        "scss" => "scss",
        "sh" | "bash" | "zsh" | "ksh" => "shellscript",
        "sol" => "solidity",
        "sql" => "sql",
        "svelte" => "svelte",
        "swift" => "swift",
        "tcl" => "tcl",
        "tf" | "tfvars" | "hcl" => "terraform",
        "toml" => "toml",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "typ" => "typst",
        "vim" => "viml",
        "vue" => "vue",
        "wgsl" => "wgsl",
        "xml" | "xsd" | "xsl" | "xslt" | "svg" | "plist" | "csproj" => "xml",
        "yaml" | "yml" => "yaml",
        "zig" => "zig",
        _ => "plaintext",
    }
}

/// Like `language`, but looks at the first line of files whose name says nothing, such as scripts.
pub fn language_of(path: &Path, text: &str) -> &'static str {
    let by_name = language(path);
    let first = text.lines().next().unwrap_or_default();
    if by_name != "plaintext" || path.extension().is_some() {
        return by_name;
    }
    if first.starts_with("<?xml") {
        return "xml";
    }
    let Some(command) = first.strip_prefix("#!") else { return by_name };
    // Such as `/usr/bin/env -S python3 -u`.
    let mut words = command.split_whitespace().map(|word| word.rsplit('/').next().unwrap_or_default());
    let program = words.find(|word| *word != "env" && !word.starts_with('-')).unwrap_or_default();
    match program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.') {
        "sh" | "bash" | "zsh" | "dash" | "ksh" => "shellscript",
        "python" => "python",
        "node" | "bun" => "javascript",
        "deno" => "typescript",
        "ruby" => "ruby",
        "perl" => "perl",
        "php" => "php",
        "lua" => "lua",
        "fish" => "fish",
        "tclsh" => "tcl",
        "pwsh" => "powershell",
        "Rscript" => "r",
        _ => by_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use text::Buffer;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tintwell-file-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn snapshot(text: &str) -> Snapshot {
        Buffer::new(text).snapshot()
    }

    #[test]
    fn languages_have_colors_and_are_recognized() {
        let missing: Vec<_> = LANGUAGES[1..].iter().filter(|l| !syntax::is_supported(l)).collect();
        assert!(missing.is_empty(), "no grammar for {missing:?}");
        assert!(LANGUAGES[1..].is_sorted());
        for (name, text, expected) in [
            ("a.RS", "", "rust"),
            ("Dockerfile", "", "dockerfile"),
            (".env.local", "", "dotenv"),
            ("run", "#!/usr/bin/env -S python3.12 -u\nx", "python"),
            ("run", "#!/bin/sh", "shellscript"),
            ("notes.txt", "#!/bin/sh", "plaintext"),
            ("notes", "hello", "plaintext"),
        ] {
            assert_eq!(language_of(Path::new(name), text), expected, "{name}");
        }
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
