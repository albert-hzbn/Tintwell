//! `UriComponents`, the JSON form of a URI in VS Code's protocol.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub fn from_path(path: &Path) -> Value {
    let mut text = path.to_string_lossy().replace('\\', "/");
    if !text.starts_with('/') {
        text.insert(0, '/'); // C:/dir becomes /C:/dir
    }
    // `$mid` 1 tells the receiver to turn this object into a Uri instance.
    json!({ "$mid": 1, "scheme": "file", "authority": "", "path": text, "query": "", "fragment": "" })
}

/// The file path, if this is a `file:` URI.
pub fn to_path(uri: &Value) -> Option<PathBuf> {
    if uri["scheme"] != "file" {
        return None;
    }
    let path = uri["path"].as_str()?;
    let has_drive = path.as_bytes().get(2) == Some(&b':');
    Some(PathBuf::from(if cfg!(windows) && has_drive { &path[1..] } else { path }))
}
