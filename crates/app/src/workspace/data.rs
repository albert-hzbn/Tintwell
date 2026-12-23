//! Where the editor keeps its own files.

use std::path::{Path, PathBuf};

pub fn data_folder() -> PathBuf {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let base = if cfg!(windows) {
        variable("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        variable("XDG_DATA_HOME").or_else(|| variable("HOME").map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("tintwell")
}

/// Takes over settings, hosts and extensions from when the editor was called Text Editor.
pub fn take_old_data() {
    move_old_data(&data_folder());
}

fn move_old_data(new: &Path) {
    let old = new.with_file_name("texteditor");
    if !new.exists() && old.is_dir() {
        // If this fails, the editor starts afresh, and nothing is lost.
        let _ = std::fs::rename(old, new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_data_is_taken_over_once() {
        let folder = std::env::temp_dir().join(format!("tintwell-data-{}", std::process::id()));
        let (old, new) = (folder.join("texteditor"), folder.join("tintwell"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("ssh.json"), "1").unwrap();
        move_old_data(&new);
        assert!(!old.exists() && new.join("ssh.json").exists());
        // What is there already stays.
        std::fs::create_dir_all(&old).unwrap();
        move_old_data(&new);
        assert!(old.exists() && new.join("ssh.json").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
