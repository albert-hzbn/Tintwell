//! The folders with extensions: those on offer, and those that were added.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{Manifest, manifest::is_valid_id};

/// The extensions that the user has added, and those that came with the editor and can be added.
#[derive(Clone, Debug, Default)]
pub struct Store {
    added: PathBuf,
    shipped: PathBuf,
}

/// An extension as the user sees it in the list.
#[derive(Clone, Debug)]
pub struct Known {
    /// The name of its folder.
    pub id: String,
    /// What the added one says about itself, or why it cannot be used. None if it was not added.
    pub added: Option<Result<Manifest, String>>,
    /// The one that came with the editor.
    pub shipped: Option<Manifest>,
}

impl Known {
    pub fn is_usable(&self) -> bool {
        matches!(self.added, Some(Ok(_)))
    }

    /// What it says about itself.
    pub fn manifest(&self) -> Option<&Manifest> {
        self.added.as_ref().and_then(|a| a.as_ref().ok()).or(self.shipped.as_ref())
    }

    pub fn name(&self) -> &str {
        self.manifest().map_or(&self.id, |m| &m.name)
    }

    /// Whether the one that came with the editor is another version than the one that was added.
    pub fn has_update(&self) -> bool {
        match (&self.added, &self.shipped) {
            (Some(Ok(added)), Some(shipped)) => added.version != shipped.version,
            (Some(Err(_)), Some(_)) => true,
            _ => false,
        }
    }
}

fn folders(of: &Path) -> impl Iterator<Item = String> + use<> {
    let entries = fs::read_dir(of).into_iter().flatten().flatten();
    entries
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_valid_id(n))
}

impl Store {
    /// Keeps extensions in the folder `added`. `shipped` has one folder for each that came with the editor.
    pub fn new(added: PathBuf, shipped: PathBuf) -> Store {
        Store { added, shipped }
    }

    /// All of them, by name.
    pub fn list(&self) -> Vec<Known> {
        let mut ids: Vec<_> = folders(&self.added).chain(folders(&self.shipped)).collect();
        ids.sort();
        ids.dedup();
        let mut all: Vec<_> = ids.into_iter().filter_map(|id| self.get(&id)).collect();
        all.sort_by_key(|known| known.name().to_lowercase());
        all
    }

    pub fn get(&self, id: &str) -> Option<Known> {
        if !is_valid_id(id) {
            return None;
        }
        let folder = self.added.join(id);
        let added = folder.is_dir().then(|| Manifest::read(&folder).map_err(|error| error.to_string()));
        let shipped = Manifest::read(&self.shipped.join(id)).ok().filter(|m| m.id == id);
        (added.is_some() || shipped.is_some()).then(|| Known { id: id.into(), added, shipped })
    }

    /// The extension that shows such files, preferring one that was added.
    pub fn for_file(&self, file: &Path) -> Option<Known> {
        self.find(|m| m.opens(file))
    }

    /// All that can show a text as a picture, pages or a form, the best one first. `start` is how it begins.
    pub fn for_preview(&self, file: &Path, start: &str) -> Vec<Known> {
        let fits = |known: &Known| known.manifest().is_some_and(|m| m.previews(file, start));
        let mut all: Vec<_> = self.list().into_iter().filter(fits).collect();
        all.sort_by_key(|known| {
            let rank = known.manifest().map(|m| m.rank(start));
            std::cmp::Reverse((known.is_usable(), rank))
        });
        all
    }

    /// The same for a text that is changed in it.
    pub fn for_editing(&self, file: &Path) -> Option<Known> {
        self.find(|m| m.edits(file))
    }

    /// The one for a repository that is published on these hosts.
    pub fn for_repository(&self, hosts: &[String]) -> Option<Known> {
        self.find(|m| m.knows_host(hosts))
    }

    fn find(&self, fits: impl Fn(&Manifest) -> bool) -> Option<Known> {
        let fits = |known: &Known| known.manifest().is_some_and(&fits);
        self.list().into_iter().filter(fits).max_by_key(Known::is_usable)
    }

    /// The program of an added extension.
    pub fn program(&self, manifest: &Manifest) -> PathBuf {
        self.added.join(&manifest.id).join(manifest.file())
    }

    /// Adds the one that came with the editor, or replaces an older one with it.
    pub fn add_shipped(&self, id: &str) -> io::Result<Manifest> {
        self.add(&self.shipped.join(id))
    }

    /// Copies an extension from any folder. It replaces one with the same id.
    pub fn add(&self, from: &Path) -> io::Result<Manifest> {
        let manifest = Manifest::read(from)?;
        fs::create_dir_all(&self.added)?;
        // The dot keeps it from being taken for an extension before it is complete.
        let new = self.added.join(format!(".{}-{}", manifest.id, std::process::id()));
        let _ = fs::remove_dir_all(&new);
        let to = self.added.join(&manifest.id);
        let copied = copy(from, &new).and_then(|()| {
            if to.exists() {
                fs::remove_dir_all(&to)?;
            }
            fs::rename(&new, &to)
        });
        if copied.is_err() {
            let _ = fs::remove_dir_all(&new);
        }
        copied.map(|()| manifest)
    }

    pub fn remove(&self, id: &str) -> io::Result<()> {
        if !is_valid_id(id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::remove_dir_all(self.added.join(id))
    }
}

/// Copies files and folders. Links are left out, because they could lead anywhere.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, target) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("tintwell-store-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn extension(&self, id: &str, version: &str, change: impl Fn(String) -> String) -> PathBuf {
            let folder = self.0.join("shipped").join(id);
            fs::create_dir_all(folder.join("data")).unwrap();
            let manifest = format!(
                r#"{{ "id": "{id}", "name": "Name of {id}", "version": "{version}", "description": "",
                    "program": "run", "protocol": {}, "opens": ["abc"] }}"#,
                crate::PROTOCOL
            );
            fs::write(folder.join("extension.json"), change(manifest)).unwrap();
            fs::write(folder.join(format!("run{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
            fs::write(folder.join("data/more"), "more").unwrap();
            folder
        }

        fn store(&self) -> Store {
            Store::new(self.0.join("added"), self.0.join("shipped"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn texts_are_known_by_their_words() {
        let folder = Folder::new("texts");
        let with =
            |more: &'static str| move |m: String| m.replace("\"opens\"", &format!("{more}, \"opens\""));
        folder.extension("a", "1", with(r#""previews": ["in"]"#));
        folder.extension("b", "1", with(r#""preview_texts": ["&system"]"#));
        let store = folder.store();
        let ids = |start: &str| -> Vec<String> {
            store.for_preview(Path::new("pw.in"), start).into_iter().map(|known| known.id).collect()
        };
        assert_eq!(ids("! note\n  &SYSTEM ibrav=0\n"), ["b", "a"]);
        assert_eq!(ids("units metal # &system\n"), ["a"]);
        // What was added comes before what is only offered.
        store.add_shipped("a").unwrap();
        assert_eq!(ids("&system\n"), ["a", "b"]);
    }

    #[test]
    fn adding_updating_and_removing() {
        let folder = Folder::new("add");
        folder.extension("one", "1", |m| m);
        let store = folder.store();
        let known = store.for_file(Path::new("x/file.ABC")).unwrap();
        assert!(!known.is_usable() && !known.has_update());
        assert!(store.for_file(Path::new("abc")).is_none());
        assert!(
            store.for_preview(Path::new("file.abc"), "").is_empty(),
            "the manifest does not name previews"
        );

        let manifest = store.add_shipped("one").unwrap();
        assert!(store.program(&manifest).is_file());
        assert_eq!(fs::read_to_string(folder.0.join("added/one/data/more")).unwrap(), "more");
        assert!(store.for_file(Path::new("file.abc")).unwrap().is_usable());

        folder.extension("one", "2", |m| m);
        assert!(store.get("one").unwrap().has_update());
        store.add_shipped("one").unwrap();
        assert!(!store.get("one").unwrap().has_update());
        assert_eq!(fs::read_dir(folder.0.join("added")).unwrap().count(), 1, "nothing is left over");

        store.remove("one").unwrap();
        assert!(!store.get("one").unwrap().is_usable(), "it can be added again");
        assert!(store.remove("../shipped").is_err() && store.remove("").is_err());
        assert!(folder.0.join("shipped/one").exists());
    }

    #[test]
    fn broken_extensions_are_refused() {
        let folder = Folder::new("broken");
        let store = folder.store();
        let refuse = |id: &str, change: fn(String) -> String, reason: &str| {
            let error = store.add(&folder.extension(id, "1", change)).unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
        };
        refuse("outside", |m| m.replace("\"run\"", "\"../run\""), "in the extension's folder");
        refuse("gone", |m| m.replace("\"run\"", "\"walk\""), "missing");
        refuse("future", |m| m.replace("\"protocol\": 1", "\"protocol\": 99"), "another version");
        refuse("name", |m| m.replace("\"id\": \"name\"", "\"id\": \"../name\""), "the id");
        refuse("syntax", |_| "{".into(), "extension.json");
        assert!(store.list().is_empty());
        // One that breaks later is still listed, so that it can be removed.
        store.add(&folder.extension("fine", "1", |m| m)).unwrap();
        fs::write(folder.0.join("added/fine/extension.json"), "{").unwrap();
        assert!(matches!(store.get("fine").unwrap().added, Some(Err(_))));
    }
}
