//! Choices that are remembered, in a JSON file that may also be edited by hand.

use std::{fs, io, path::Path};

use serde_json::{Map, Value};

/// A file that does not exist has no settings.
pub fn read(file: &Path) -> io::Result<Map<String, Value>> {
    match fs::read(file) {
        Ok(text) => Ok(serde_json::from_slice(&text)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error),
    }
}

/// Changes one setting and keeps the others. A file with mistakes in it stays as it is.
pub fn write(file: &Path, name: &str, value: &str) -> io::Result<()> {
    let mut settings = read(file)?;
    settings.insert(name.into(), value.into());
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    // Moved into place, so that a crash cannot leave half of it.
    let new = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&new, serde_json::to_vec_pretty(&settings)?)?;
    fs::rename(&new, file)
}
