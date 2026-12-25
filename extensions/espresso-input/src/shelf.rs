//! Finds the files of pseudopotentials: in the folder that the input names, or in the usual places.

use std::path::{Path, PathBuf};

use calculation::folder::{Folder, Trouble};

use crate::pseudo::{self, Library, Pseudo};

/// Where pw.x looks if the input does not say it.
pub const USUAL: &str = "~/espresso/pseudo";

/// What is known about a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Look {
    Known(Pseudo),
    Missing,
    /// It is on a host, or its text makes no sense.
    #[default]
    Unknown,
}

impl Look {
    pub fn known(&self) -> Option<&Pseudo> {
        if let Look::Known(pseudo) = self { Some(pseudo) } else { None }
    }
}

pub struct Shelf<'a> {
    pub folder: &'a Folder<'a>,
    pub library: &'a mut Library,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

fn is_here(name: &str) -> bool {
    matches!(name.trim_end_matches('/'), "" | ".")
}

impl Shelf<'_> {
    fn path(&self, name: &str) -> PathBuf {
        match (name.strip_prefix("~/"), home()) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => self.folder.path.parent().unwrap_or(Path::new("")).join(name),
        }
    }

    /// Looks at a file in the folder of this name.
    pub fn look(&mut self, folder: &str, file: &str) -> Result<Look, Trouble> {
        // Anything else would lead somewhere else.
        if file.is_empty() || file.contains(['/', '\\']) {
            return Ok(if file.is_empty() { Look::Missing } else { Look::Unknown });
        }
        if self.folder.is_on_host() {
            if !is_here(folder) {
                return Ok(Look::Unknown);
            }
            return Ok(match self.folder.bytes(file)? {
                Some(bytes) => {
                    let known = pseudo::read(file, &String::from_utf8_lossy(&bytes));
                    known.map_or(Look::Unknown, Look::Known)
                }
                None => Look::Missing,
            });
        }
        let path = self.path(folder).join(file);
        Ok(match self.library.get(&path) {
            Some(pseudo) => Look::Known(pseudo),
            None if path.exists() => Look::Unknown,
            None => Look::Missing,
        })
    }

    /// All files for an element, the best one first. Of those on a host, only the names are known.
    pub fn all(&mut self, folder: &str, element: &str) -> Vec<Pseudo> {
        if self.folder.is_on_host() {
            let names = if is_here(folder) { self.folder.names() } else { vec![] };
            let names = names.into_iter().filter(|name| pseudo::is_for(name, element));
            return names.map(|file| Pseudo { file, ..Default::default() }).collect();
        }
        let path = self.path(folder);
        self.library.all(&path, element)
    }

    /// The first of the usual places that has files for the most of these elements.
    pub fn best(&mut self, elements: &[String]) -> Option<String> {
        let system = "/usr/share/espresso/pseudo";
        let mut best = (0, None);
        for place in ["./", "./pseudo/", USUAL, system] {
            let count = elements.iter().filter(|element| !self.all(place, element).is_empty()).count();
            if count > best.0 {
                // pw.x does not know what ~ is.
                let name = if place == USUAL { self.path(place).display().to_string() } else { place.into() };
                best = (count, Some(name));
            }
        }
        best.1
    }
}
