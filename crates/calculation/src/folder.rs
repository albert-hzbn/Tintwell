//! The files beside the one that a form is for, on this computer or copied from a host.

use std::path::{Path, PathBuf};

use atomforge::{Structure, cif, poscar, simulation::read_simulation_format, xyz};

/// Why there is no form.
#[derive(Debug)]
pub enum Trouble {
    /// The editor has to get this file first.
    Needs(String),
    Failed(String),
}

pub struct Folder<'a> {
    /// The file that was opened.
    pub path: &'a Path,
    /// The names on the host, if they come from one and have to be asked for.
    pub beside: Option<&'a [String]>,
}

impl Folder<'_> {
    pub fn is_on_host(&self) -> bool {
        self.beside.is_some()
    }

    pub fn beside(&self, name: &str) -> PathBuf {
        self.path.with_file_name(name)
    }

    /// The names of the files in it. Those that cannot be read are left out.
    pub fn names(&self) -> Vec<String> {
        let mut names = match self.beside {
            Some(names) => names.to_vec(),
            None => {
                let folder = self.path.parent().map(std::fs::read_dir);
                let entries = folder.into_iter().flatten().flatten().flatten();
                entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
            }
        };
        names.sort();
        names
    }

    /// A file as bytes, or nothing if there is none.
    pub fn bytes(&self, name: &str) -> Result<Option<Vec<u8>>, Trouble> {
        match std::fs::read(self.beside(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match self.beside.is_some_and(|names| names.iter().any(|other| other == name)) {
                    true => Err(Trouble::Needs(name.to_owned())),
                    false => Ok(None),
                }
            }
            Err(error) => Err(Trouble::Failed(format!("{name} cannot be read: {error}"))),
        }
    }

    /// The text of a file, which is another one if it is open in the editor. An empty one is as good as none.
    pub fn text(&self, name: &str, open: &[(String, String)]) -> Result<Option<String>, Trouble> {
        let text = match open.iter().find(|(other, _)| other == name) {
            Some((_, text)) => Some(text.clone()),
            None => self.bytes(name)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        };
        Ok(text.filter(|text| !text.trim().is_empty()))
    }

    /// The files that a structure can be taken from.
    pub fn structures(&self) -> Vec<String> {
        const MOST: usize = 8;
        self.names().into_iter().filter(|name| Kind::of(name).is_some()).take(MOST).collect()
    }

    /// The structure in one of these files.
    pub fn structure(&self, name: &str) -> Result<Structure, Trouble> {
        let text = self.text(name, &[])?.unwrap_or_default();
        let failed = |reason: String| Trouble::Failed(format!("{name}: {}", reason.trim_end_matches('.')));
        let kind = Kind::of(name).ok_or_else(|| failed("this is no structure".into()))?;
        let mut structure = Structure::default();
        let read = match kind {
            Kind::Poscar => poscar::read(&text, &mut structure),
            Kind::Cif => cif::read(&text, &mut structure).map(drop),
            Kind::Xyz => xyz::read(&text, &mut structure),
            Kind::Xsf => read_simulation_format(&text, "xsf").map(|read| structure = read),
        };
        read.map_err(failed)?;
        let fits = structure.has_unit_cell
            && !structure.atoms.is_empty()
            && structure
                .atoms
                .iter()
                .all(|atom| atom.atomic_number > 0 && atom.position().iter().all(|value| value.is_finite()));
        if fits { Ok(structure) } else { Err(failed("it needs atoms and a cell".into())) }
    }
}

enum Kind {
    Poscar,
    Cif,
    Xyz,
    Xsf,
}

impl Kind {
    fn of(name: &str) -> Option<Kind> {
        let name = name.to_ascii_lowercase();
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        match ending {
            "cif" => Some(Kind::Cif),
            "xyz" | "extxyz" => Some(Kind::Xyz),
            "xsf" => Some(Kind::Xsf),
            "vasp" => Some(Kind::Poscar),
            _ if name.starts_with("poscar") || name.starts_with("contcar") => Some(Kind::Poscar),
            _ => None,
        }
    }
}

/// All atoms of one element.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Atoms {
    pub symbol: String,
    /// In parts of the edges.
    pub places: Vec<[f64; 3]>,
    /// Which directions are held, as in `AtomSite::fixed`.
    pub fixed: Vec<u8>,
}

/// The atoms of each element, in the order in which the elements come first.
pub fn sorted(structure: &Structure) -> Vec<Atoms> {
    let cell = glam::DMat3::from_cols_array_2d(&structure.cell_vectors).inverse();
    let mut all: Vec<Atoms> = vec![];
    for atom in &structure.atoms {
        let place = (cell * glam::DVec3::from(atom.position())).to_array();
        // -0 would look odd.
        let place = place.map(|v| if v.abs() < 5e-11 { 0. } else { v });
        let index = all.iter().position(|atoms| atoms.symbol == atom.symbol).unwrap_or_else(|| {
            all.push(Atoms { symbol: atom.symbol.clone(), ..Default::default() });
            all.len() - 1
        });
        all[index].places.push(place);
        all[index].fixed.push(atom.fixed);
    }
    all
}
