//! `extension.json`: what an extension is called, and which files it is for.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

/// The version of the messages between the editor and extensions.
pub const PROTOCOL: u32 = 1;

/// What an `extension.json` says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Also the name of its folder: lowercase letters, digits and dashes.
    pub id: String,
    /// What people call it.
    pub name: String,
    pub version: String,
    pub description: String,
    /// A file in the folder. On Windows, `.exe` is added.
    pub program: String,
    pub protocol: u32,
    /// Endings of the names of files that it shows, such as `pdf`.
    pub opens: Vec<String>,
    /// Endings of texts that it can show too, when the user asks for a preview, such as `svg`.
    #[serde(default)]
    pub previews: Vec<String>,
    /// The same for names that programs give their files, such as `poscar`, which then may have more
    /// around them: `POSCAR-001` or `Si_POSCAR.old`. In lowercase letters.
    #[serde(default)]
    pub preview_names: Vec<String>,
    /// First words of lines, such as `&system`, for texts whose names say little. In lowercase letters.
    #[serde(default)]
    pub preview_texts: Vec<String>,
    /// What the button for the preview says, if it is more than that.
    #[serde(default)]
    pub preview_label: String,
    /// Endings of texts that it shows in another way while they are changed, such as `ipynb`.
    #[serde(default)]
    pub edits: Vec<String>,
    /// Hosts on which people publish repositories, such as `github.com`, if it is for the whole folder of one.
    #[serde(default)]
    pub repositories: Vec<String>,
    /// New files that it helps to write.
    #[serde(default)]
    pub creates: Vec<Creates>,
}

/// A file that an extension can start, which need not exist before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Creates {
    /// What people call it.
    pub name: String,
    /// The name that it gets in the folder of the user.
    pub file: String,
}

fn has_ending(file: &Path, endings: &[String]) -> bool {
    let ending = file.extension().map(|e| e.to_string_lossy().to_lowercase());
    ending.is_some_and(|ending| endings.contains(&ending))
}

/// Whether the name has one of these in it, with no other letters right before or after.
fn has_name(file: &Path, names: &[String]) -> bool {
    let name = file.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    names.iter().filter(|wanted| !wanted.is_empty()).any(|wanted| {
        name.match_indices(wanted.as_str()).any(|(at, _)| {
            let ends = !name[..at].ends_with(char::is_alphabetic);
            ends && !name[at + wanted.len()..].starts_with(char::is_alphabetic)
        })
    })
}

/// Whether one of the first lines starts with one of these words.
fn has_word(start: &str, words: &[String]) -> bool {
    const LINES: usize = 100;
    !words.is_empty()
        && start.lines().take(LINES).any(|line| {
            let word = line.split_whitespace().next().unwrap_or_default().to_lowercase();
            words.contains(&word)
        })
}

fn invalid(text: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text.into())
}

pub(crate) fn is_valid_id(id: &str) -> bool {
    let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    !id.is_empty() && id.len() <= 64 && id.chars().all(fits)
}

impl Manifest {
    pub fn read(folder: &Path) -> io::Result<Manifest> {
        let text = fs::read(folder.join("extension.json")).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => invalid("this folder has no extension.json"),
            _ => error,
        })?;
        let manifest: Manifest =
            serde_json::from_slice(&text).map_err(|error| invalid(format!("extension.json: {error}")))?;
        if !is_valid_id(&manifest.id) {
            return Err(invalid("extension.json: the id may only have lowercase letters, digits and dashes"));
        }
        // Anything else could lead out of the folder.
        if manifest.program.is_empty()
            || manifest.program.contains(['/', '\\', ':'])
            || manifest.program == ".."
        {
            return Err(invalid("extension.json: the program must be a file in the extension's folder"));
        }
        if manifest.protocol != PROTOCOL {
            let version = manifest.protocol;
            return Err(invalid(format!(
                "it was made for another version of the editor (protocol {version})"
            )));
        }
        if manifest.creates.iter().any(|new| new.file.is_empty() || new.file.contains(['/', '\\', ':'])) {
            return Err(invalid("extension.json: a new file must be in the folder of the user"));
        }
        if !folder.join(manifest.file()).is_file() {
            return Err(invalid(format!("its program {} is missing", manifest.file())));
        }
        Ok(manifest)
    }

    /// The name of the program's file on this system.
    pub fn file(&self) -> String {
        format!("{}{}", self.program, std::env::consts::EXE_SUFFIX)
    }

    pub fn opens(&self, file: &Path) -> bool {
        has_ending(file, &self.opens)
    }

    pub fn edits(&self, file: &Path) -> bool {
        has_ending(file, &self.edits)
    }

    /// `start` is how its text begins.
    pub fn previews(&self, file: &Path, start: &str) -> bool {
        has_ending(file, &self.previews) || has_name(file, &self.preview_names) || self.knows_text(start)
    }

    /// Whether it is for a repository that is published on one of these hosts.
    pub fn knows_host(&self, hosts: &[String]) -> bool {
        self.repositories.iter().any(|host| hosts.contains(host))
    }

    /// How well it fits as a preview: best if it knows the text, and a simple preview before all else.
    pub fn rank(&self, start: &str) -> u8 {
        if self.knows_text(start) { 2 } else { self.preview_label.is_empty() as u8 }
    }

    /// Whether it is the text that is for this extension, which says more than its name.
    pub fn knows_text(&self, start: &str) -> bool {
        has_word(start, &self.preview_texts)
    }
}
