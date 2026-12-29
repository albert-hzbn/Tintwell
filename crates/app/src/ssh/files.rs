//! Files and folders on a host: listing, reading and saving.

use std::sync::{Arc, Mutex};

use text::Snapshot;

use super::{Connection, Result, SshError};

const FILE_LIMIT: usize = 50_000;

const BOM: &str = "\u{feff}";

impl Connection {
    /// Files below a folder, relative to it. Follows `.gitignore` where Git is available.
    pub fn files(&self, folder: &str) -> Result<Vec<String>> {
        let script = format!(
            "cd -- \"$1\" || exit 1; {{ git -c core.quotePath=false ls-files -co --exclude-standard 2>/dev/null || \
             find . \\( -name .git -o -name node_modules -o -name .cache \\) -prune -o -type f -print; }} | \
             head -n {FILE_LIMIT}"
        );
        let mut files = lines(self.run(&script, &[folder], None)?);
        files.iter_mut().for_each(|f| *f = f.strip_prefix("./").unwrap_or(f).to_owned());
        files.sort();
        files.dedup();
        Ok(files)
    }

    /// The real path of a folder and what is in it, folders ending in a slash.
    pub fn list(&self, folder: &str) -> Result<(String, Vec<String>)> {
        self.list_with(folder, "ls -1Ap")
    }

    /// The same for going through folders, where links to folders count as folders.
    pub(crate) fn look_into(&self, folder: &str) -> Result<(String, Vec<String>)> {
        // Not with `ls -L`, which leaves out links that lead nowhere on macOS.
        self.list_with(
            folder,
            "ls >/dev/null && ls -1A | while IFS= read -r f; do \
             if [ -d \"./$f\" ]; then printf '%s/\\n' \"$f\"; else printf '%s\\n' \"$f\"; fi; done",
        )
    }

    fn list_with(&self, folder: &str, command: &str) -> Result<(String, Vec<String>)> {
        let script = format!("{EXPAND} cd -- \"$p\" && pwd -P && {command}");
        let mut names = lines(self.ask(&script, &[folder])?);
        if names.is_empty() {
            return Err(SshError::Failed("the host gave no answer".into()));
        }
        let folder = names.remove(0);
        names.sort_by_key(|n| (!n.ends_with('/'), n.to_lowercase()));
        Ok((folder, names))
    }

    /// The folders, ending in a slash, and ordinary files in a folder, as they are behind symbolic links.
    pub(crate) fn entries(&self, folder: &str) -> Result<Vec<String>> {
        let script = "cd -- \"$1\" || exit 1; ls -1A | while IFS= read -r f; do \
            if [ -d \"./$f\" ]; then printf '%s/\\n' \"$f\"; elif [ -f \"./$f\" ]; then printf '%s\\n' \"$f\"; fi; done";
        Ok(lines(self.run(script, &[folder], None)?))
    }

    /// Reads a file of any kind.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let script = format!("{EXPAND} exec 3<\"$p\" || exit 1; cat <&3");
        self.ask(&script, &[path])
    }

    /// Reads a file. One that does not exist yet is empty and gets created on saving.
    pub fn open(self: &Arc<Self>, path: &str) -> Result<Opened> {
        let script = format!(
            "{EXPAND} if [ -d \"$p\" ]; then echo folder; cd -- \"$p\" && pwd -P; exit; fi; \
             d=$(dirname -- \"$p\"); r=$(readlink -f -- \"$p\" 2>/dev/null); \
             if [ -n \"$r\" ]; then p=$r; else d=$(cd -- \"$d\" && pwd -P) || exit 1; p=${{d%/}}/$(basename -- \"$p\"); fi; \
             if [ ! -e \"$p\" ]; then echo new; printf '%s\\n' \"$p\"; exit; fi; \
             if [ ! -f \"$p\" ]; then echo 'not an ordinary file' >&2; exit 1; fi; \
             exec 3<\"$p\" || exit 1; echo file; printf '%s\\n' \"$p\"; cat <&3"
        );
        let answer = self.ask(&script, &[path])?;
        let mut parts = answer.splitn(3, |b| *b == b'\n');
        let mut line = || text_of(parts.next().unwrap_or_default().to_vec());
        let (kind, path) = (line()?, line()?);
        let content = parts.next().unwrap_or_default();
        if kind == "folder" {
            return Ok(Opened::Folder(path));
        }
        let mut text = text_of(content.to_vec())?;
        let has_bom = text.starts_with(BOM);
        if has_bom {
            text.drain(..BOM.len());
        }
        let stamp = if kind == "new" { ABSENT.into() } else { cksum(content) };
        let state = Arc::new(Mutex::new(State { stamp, version: 0 }));
        Ok(Opened::File(RemoteFile { connection: self.clone(), path, has_bom, state }, text))
    }
}

impl Connection {
    /// Writes a new file and moves it into place, but only after all of it arrived. What is there must have the
    /// expected checksum, unless that is "any". Returns the new one.
    pub(crate) fn write(&self, path: &str, content: Vec<u8>, expected: &str) -> Result<String> {
        let stamp = cksum(&content);
        let length = content.len().to_string();
        let process = std::process::id().to_string();
        // `cp -p` gives the new file the permissions of the old one.
        let script = format!(
            "{EXPAND} r=$(readlink -f -- \"$p\" 2>/dev/null); [ -z \"$r\" ] || p=$r; \
             d=$(dirname -- \"$p\"); mkdir -p -- \"$d\" || exit 1; t=${{d%/}}/.$(basename -- \"$p\").$2.tmp; \
             trap 'rm -f -- \"$t\"' EXIT; trap 'exit 1' HUP INT TERM; \
             if [ -e \"$p\" ]; then cp -p -- \"$p\" \"$t\" || exit 1; fi; \
             cat >\"$t\" || exit 1; n=$(wc -c <\"$t\"); \
             if [ \"$((n))\" != \"$3\" ]; then echo 'the connection broke while saving' >&2; exit 1; fi; \
             if [ \"$4\" != any ]; then now=absent; \
             if [ -e \"$p\" ]; then s=$(cksum <\"$p\") || exit 1; set -- \"$1\" \"$2\" \"$3\" \"$4\" $s; now=\"$5 $6\"; fi; \
             if [ \"$now\" != \"$4\" ]; then echo changed; exit; fi; fi; \
             mv -f -- \"$t\" \"$p\" || exit 1; echo saved"
        );
        let answer = self.run(&script, &[path, &process, &length, expected], Some(content))?;
        match text_of(answer)?.trim_end() {
            "saved" => Ok(stamp),
            "changed" if expected == ABSENT => Err(SshError::Exists),
            "changed" => Err(SshError::Changed),
            other => Err(SshError::Failed(format!("unexpected answer: {other}"))),
        }
    }
}

pub enum Opened {
    File(RemoteFile, String),
    Folder(String),
}

/// `$1` with `~` replaced, in `$p`.
pub(super) const EXPAND: &str = "p=$1; case $p in '~') p=$HOME;; '~/'*) p=$HOME/${p#??};; esac;";

/// Stands for the checksum of a file that is not there.
pub(crate) const ABSENT: &str = "absent";

pub(super) struct State {
    /// The checksum of what is on the host, as far as this editor knows.
    stamp: String,
    /// The version of the text that was saved last.
    version: u64,
}

/// A file on another computer, as this editor last saw it.
#[derive(Clone)]
pub struct RemoteFile {
    pub connection: Arc<Connection>,
    /// Absolute, with symbolic links resolved.
    pub path: String,
    pub(super) has_bom: bool,
    pub(super) state: Arc<Mutex<State>>,
}

impl PartialEq for RemoteFile {
    fn eq(&self, other: &Self) -> bool {
        self.connection.host == other.connection.host && self.path == other.path
    }
}

impl RemoteFile {
    /// The same place for a new text, which must not replace what is there without asking.
    pub fn for_new_text(self) -> RemoteFile {
        let state = Arc::new(Mutex::new(State { stamp: ABSENT.into(), version: 0 }));
        RemoteFile { has_bom: false, state, ..self }
    }

    /// Writes the text, unless another program changed the file.
    pub fn save(&self, text: &Snapshot, overwrite: bool) -> Result<()> {
        let mut state = self.state.lock().expect("not poisoned");
        if state.version > text.version() {
            return Ok(()); // A later save was faster.
        }
        let mut content = if self.has_bom { BOM.as_bytes().to_vec() } else { vec![] };
        text.rope().chunks().for_each(|chunk| content.extend(chunk.as_bytes()));
        let expected = if overwrite { "any" } else { state.stamp.as_str() };
        let stamp = self.connection.write(&self.path, content, expected)?;
        *state = State { stamp, version: text.version() };
        Ok(())
    }
}
/// What the POSIX `cksum` command prints for these bytes.
pub(crate) fn cksum(bytes: &[u8]) -> String {
    let mut crc = 0u32;
    let mut add = |byte: u8| {
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            crc = if crc >> 31 == 1 { crc << 1 ^ 0x04c1_1db7 } else { crc << 1 };
        }
    };
    bytes.iter().for_each(|b| add(*b));
    let mut length = bytes.len();
    while length > 0 {
        add(length as u8);
        length >>= 8;
    }
    format!("{} {}", !crc, bytes.len())
}

pub(super) fn text_of(bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes).map_err(|_| {
        SshError::Failed("the file is not UTF-8 text, which is all that is supported so far".into())
    })
}

pub(super) fn lines(bytes: Vec<u8>) -> Vec<String> {
    String::from_utf8_lossy(&bytes).lines().map(str::to_owned).collect()
}
