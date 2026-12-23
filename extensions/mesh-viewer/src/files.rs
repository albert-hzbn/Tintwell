//! Which files belong to the one that was opened: its parts, and the other steps of the simulation.

use std::{path::Path, sync::Arc};

use crate::{
    legacy,
    mesh::Model,
    xml::{self, Others},
};

/// Why a file cannot be shown.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// The editor has to get this one from the host first.
    Needs(String),
    Bad(String),
}

impl From<String> for Trouble {
    fn from(reason: String) -> Trouble {
        Trouble::Bad(reason)
    }
}

pub struct Folder<'a> {
    pub path: &'a Path,
    /// The files on the host, if it is there.
    pub beside: Option<&'a [String]>,
}

/// One step of a simulation.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub names: Vec<String>,
    pub time: Option<f64>,
}

/// Parts of parts. More are a circle.
const DEEPEST: usize = 6;

impl Folder<'_> {
    fn read(&self, name: &str) -> Result<Arc<Vec<u8>>, Trouble> {
        let path = self.path.parent().unwrap_or(Path::new("")).join(name);
        match std::fs::read(&path) {
            Ok(content) => Ok(Arc::new(content)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && self.beside.is_some() => {
                Err(Trouble::Needs(name.to_owned()))
            }
            Err(error) => Err(Trouble::Bad(format!("{name} cannot be read: {error}"))),
        }
    }

    fn own_name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn add(&self, name: &str, model: &mut Model, depth: usize) -> Result<Others, Trouble> {
        let content = self.read(name)?;
        let start = content.iter().position(|byte| !byte.is_ascii_whitespace()).unwrap_or(0);
        if content.get(start) != Some(&b'<') {
            legacy::read(content, model)?;
            return Ok(Others::default());
        }
        let others = xml::read(content, model)?;
        if depth < DEEPEST {
            for part in &others.parts {
                self.add(&beside(name, part), model, depth + 1)?;
            }
        }
        Ok(others)
    }

    /// The steps that belong to the file, and which one it is.
    pub fn steps(&self) -> Result<(Vec<Step>, usize), Trouble> {
        let own = self.own_name();
        if own.to_ascii_lowercase().ends_with(".pvd") {
            let others = xml::read(self.read(&own)?, &mut Model::default())?;
            // Parts of the same time are together.
            let mut steps: Vec<Step> = vec![];
            for (time, name) in others.times {
                match steps.iter_mut().find(|step| step.time == Some(time)) {
                    Some(step) => step.names.push(name),
                    None => steps.push(Step { names: vec![name], time: Some(time) }),
                }
            }
            if steps.is_empty() {
                return Err(Trouble::Bad("it lists no files".into()));
            }
            return Ok((steps, 0));
        }
        let names: Vec<String> = match self.beside {
            Some(names) => names.to_vec(),
            None => {
                let folder = self.path.parent().filter(|folder| !folder.as_os_str().is_empty());
                let entries = std::fs::read_dir(folder.unwrap_or(Path::new("."))).into_iter().flatten();
                entries.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
            }
        };
        let steps = numbered(&own, names);
        let at = steps.iter().position(|step| *step == own).unwrap_or(0);
        Ok((steps.into_iter().map(|name| Step { names: vec![name], time: None }).collect(), at))
    }

    pub fn load(&self, steps: &[Step], step: usize) -> Result<Model, Trouble> {
        let mut model = Model::default();
        let step = &steps[step];
        for name in &step.names {
            self.add(name, &mut model, 0)?;
        }
        model.time = step.time.or(model.time);
        if model.parts.is_empty() {
            return Err(Trouble::Bad("it has nothing to show".into()));
        }
        Ok(model)
    }
}

/// A name in a file, as seen from the folder of the first one.
fn beside(file: &str, name: &str) -> String {
    let name = name.replace('\\', "/");
    match file.rsplit_once('/') {
        Some((folder, _)) if !name.starts_with('/') => format!("{folder}/{name}"),
        _ => name,
    }
}

/// The files whose names only differ in their last number, in the order of these.
fn numbered(own: &str, names: Vec<String>) -> Vec<String> {
    // `run_0010.vtu` and `run.0010.vtk` have it before the ending.
    let split = |name: &str| -> Option<(String, u64, String)> {
        let stem = name.rfind('.').unwrap_or(name.len());
        let end = name[..stem].rfind(|c: char| c.is_ascii_digit())? + 1;
        let start = name[..end]
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |at| at + name[at..].chars().next().map_or(1, char::len_utf8));
        Some((name[..start].to_owned(), name[start..end].parse().ok()?, name[end..].to_owned()))
    };
    let Some((before, _, after)) = split(own) else { return vec![own.to_owned()] };
    let mut all: Vec<(u64, String)> = names
        .into_iter()
        .filter_map(|name| {
            let (b, number, a) = split(&name)?;
            (b == before && a == after).then_some((number, name))
        })
        .collect();
    if !all.iter().any(|(_, name)| name == own) {
        return vec![own.to_owned()];
    }
    all.sort();
    all.into_iter().map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_in_the_order_of_their_numbers() {
        let names =
            ["phase_10.vtk", "phase_2.vtk", "phase_2.vtu", "other_3.vtk", "phase.vtk", "phase_2b.vtk"];
        let names: Vec<String> = names.map(String::from).to_vec();
        assert_eq!(numbered("phase_2.vtk", names.clone()), ["phase_2.vtk", "phase_10.vtk"]);
        assert_eq!(numbered("phase.vtk", names.clone()), ["phase.vtk"]);
        assert_eq!(numbered("é7.vtk", vec!["é7.vtk".into(), "é8.vtk".into()]), ["é7.vtk", "é8.vtk"]);
        assert_eq!(beside("a/b.pvtu", "c.vtu"), "a/c.vtu");
        assert_eq!(beside("b.pvtu", "c\\d.vtu"), "c/d.vtu");
    }
}
