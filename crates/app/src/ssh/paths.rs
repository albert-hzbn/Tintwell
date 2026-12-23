//! Paths on hosts, which always have slashes.

/// Joins a folder and a name on the host, where paths always use slashes.
pub fn join(folder: &str, name: &str) -> String {
    if name.starts_with(['/', '~']) {
        name.into()
    } else {
        format!("{}/{name}", folder.trim_end_matches('/'))
    }
}

/// The folder that a path on the host leads to.
pub fn folder_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((folder, _)) => folder,
        None => ".",
    }
}
