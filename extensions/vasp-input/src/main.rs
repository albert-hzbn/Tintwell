//! Writes the input files of VASP, INCAR and KPOINTS, with pictures of what each setting does.

mod fields;
mod incar;
mod kpoints;
mod poscar;
mod potcar;
mod settings;

use std::{path::Path, time::SystemTime};

use calculation::{
    crystal::Crystal,
    folder::{Folder, Trouble},
    points::Points,
    task::Quality,
};
use extension::{
    Answer, Ask, Session, Text,
    form::{Fill, Form, Note},
    serve,
};
use incar::Incar;
use potcar::Potential;
use settings::Setup;

fn main() {
    serve(view);
}

/// The names of the INCAR and the KPOINTS. The one that was opened may be called `INCAR.relax`.
fn names(path: &Path) -> [String; 2] {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match name.to_ascii_lowercase().contains("kpoints") {
        true => ["INCAR".into(), name],
        false => [name, "KPOINTS".into()],
    }
}

/// POTCAR is large, so it is only read when it has changed.
#[derive(Default)]
struct Kept(Option<(Option<SystemTime>, Vec<Potential>)>);

impl Kept {
    fn get(&mut self, folder: &Folder) -> Result<Vec<Potential>, Trouble> {
        let time = std::fs::metadata(folder.beside("POTCAR")).and_then(|m| m.modified()).ok();
        if let Some((old, all)) = &self.0
            && *old == time
            && time.is_some()
        {
            return Ok(all.clone());
        }
        let text = folder.text("POTCAR", &[])?;
        let all = text.map_or(vec![], |text| potcar::potentials(&text));
        self.0 = Some((time, all.clone()));
        Ok(all)
    }
}

/// Makes a POSCAR from another file, and fits the settings to it if nobody has changed them.
fn take_structure(setup: &mut Setup, folder: &Folder, name: &str) -> Result<Option<String>, Trouble> {
    if !setup.found.iter().any(|found| found == name) {
        return Ok(None);
    }
    let text = poscar::write(&folder.structure(name)?, name);
    let crystal = poscar::read(&text).map_err(Trouble::Failed)?;
    if setup.is_untouched() {
        let (task, quality) = (setup.task(), setup.quality().unwrap_or(Quality::Normal));
        *setup = Setup::suggested(crystal, setup.potentials.clone());
        setup.set_task(task);
        setup.set_quality(quality);
    } else {
        setup.crystal = crystal;
    }
    Ok(Some(text))
}

fn fill(folder: &Folder, names: &[String; 2], kept: &mut Kept, fill: Fill) -> Result<Form, Trouble> {
    let read = |name: &str| folder.text(name, &fill.texts);
    let (incar, points, poscar) = (read(&names[0])?, read(&names[1])?, read("POSCAR")?);
    let mut trouble = None;
    let crystal = match &poscar {
        None => Crystal::example(),
        Some(text) => poscar::read(text).unwrap_or_else(|reason| {
            trouble = Some(format!("POSCAR cannot be read: {}.", reason.trim_end_matches('.')));
            Crystal::example()
        }),
    };
    let potentials = kept.get(folder)?;
    let mut setup = match &incar {
        None => {
            let mut setup = Setup::suggested(crystal, potentials);
            // What is there already stays.
            if let Some(text) = &points {
                setup.points = kpoints::read(text);
            }
            setup
        }
        Some(text) => {
            let incar = Incar::new(text);
            let has_points = points.is_some();
            let spacing = incar.number("KSPACING").filter(|v| *v > 0.).unwrap_or(0.5);
            let has_gamma = incar.is_on("KGAMMA").unwrap_or(true);
            let points = match &points {
                Some(text) => kpoints::read(text),
                // What VASP does without the file.
                None => Points::Grid { has_gamma, counts: crystal.grid(spacing), shift: [0.; 3] },
            };
            Setup { incar, points, has_points, crystal, potentials, found: vec![] }
        }
    };
    if poscar.is_none() {
        setup.found = folder.structures();
    }
    let before = setup.points.clone();
    let mut wrong = None;
    let mut new_poscar = None;
    if let Some((id, value)) = &fill.set {
        let mut changed = setup.clone();
        let done = match id.as_str() {
            "structure" => match take_structure(&mut changed, folder, value) {
                Ok(text) => {
                    new_poscar = text;
                    Ok(())
                }
                Err(Trouble::Failed(why)) => Err(why),
                Err(needs) => return Err(needs),
            },
            _ => fields::apply(&mut changed, id, value),
        };
        match done {
            Ok(()) => setup = changed,
            Err(why) => wrong = Some((id.clone(), value.clone(), why)),
        }
    }
    let mut form = fields::form(&setup, &fill.chosen, wrong);
    if let Some(text) = trouble {
        form.notes.insert(0, Note { text, is_problem: true });
    }
    form.files.extend(new_poscar.map(|text| ("POSCAR".to_owned(), text)));
    let text = setup.incar.text();
    // Line ends and the like do not make it another text.
    let is_same = incar.as_deref().is_some_and(|old| Incar::new(old) == setup.incar);
    if !is_same {
        form.files.push((names[0].clone(), text));
    }
    if setup.has_points
        && (points.is_none() || setup.points != before)
        && let Some(text) = setup.points_text()
    {
        form.files.push((names[1].clone(), text));
    }
    Ok(form)
}

fn view(session: Session) {
    let path = session.path.to_owned();
    let beside = session.beside.map(<[String]>::to_vec);
    let names = names(&path);
    let mut kept = Kept::default();
    let mut files = names.to_vec();
    let folder = Folder { path: &path, beside: beside.as_deref() };
    // It can be made from one of these, and then its text belongs to the form too.
    if !folder.names().iter().any(|name| name == "POSCAR") && !folder.structures().is_empty() {
        files.push("POSCAR".into());
    }
    session.show_form(files, move |ask| match ask {
        Ask::Fill(ask) => {
            let folder = Folder { path: &path, beside: beside.as_deref() };
            match fill(&folder, &names, &mut kept, ask) {
                Ok(form) => Answer::Form(Box::new(form)),
                Err(Trouble::Needs(name)) => Answer::Needs { name },
                Err(Trouble::Failed(reason)) => Answer::failed(reason),
            }
        }
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}

#[cfg(test)]
mod tests;
