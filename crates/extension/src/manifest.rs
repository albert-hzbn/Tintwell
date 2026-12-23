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
}

fn has_ending(file: &Path, endings: &[String]) -> bool {
    let ending = file.extension().map(|e| e.to_string_lossy().to_lowercase());
    ending.is_some_and(|ending| endings.contains(&ending))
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

    pub fn previews(&self, file: &Path) -> bool {
        has_ending(file, &self.previews)
    }
}
