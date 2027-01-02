//! Writes inputs for pw.x of Quantum ESPRESSO, with pictures of what each setting does.

mod atoms;
mod fields;
mod input;
mod kpoints;
mod pseudo;
mod settings;
mod shelf;

use atomforge::Structure;
use calculation::{
    folder::{Folder, Trouble},
    points::Points,
    task::{Quality, Task},
};
use extension::{
    Answer, Ask, Session, Text,
    form::{Fill, Form},
    serve,
};
use input::Input;
use pseudo::Library;
use settings::Setup;
use shelf::Shelf;

fn main() {
    serve(view);
}

/// Puts another structure in, and fits the settings to it if nobody has changed them.
fn take_structure(setup: &mut Setup, structure: &Structure, shelf: &mut Shelf) -> Result<(), Trouble> {
    if setup.is_untouched(shelf)? {
        let (task, quality) = (setup.task(), setup.quality().unwrap_or(Quality::Normal));
        *setup = Setup::suggested(Some(structure), shelf)?;
        setup.set_task(task);
        setup.set_quality(quality);
        return Ok(());
    }
    // The name and the k-points were for the old one.
    let (formula, spacing) = (setup.crystal.formula(), setup.spacing());
    atoms::set_structure(&mut setup.input, structure);
    *setup = Setup::read(std::mem::take(&mut setup.input), shelf)?;
    if setup.input.get("prefix").is_some_and(|name| name == formula || name == "Si2") {
        let formula = setup.crystal.formula();
        setup.set("prefix", formula);
    }
    match (spacing, setup.points()) {
        (Some(spacing), Points::Grid { has_gamma, shift, .. }) => {
            let counts = setup.crystal.grid(spacing);
            setup.set_points(&Points::Grid { has_gamma, counts, shift });
        }
        (None, _) if setup.task() == Task::Bands => setup.set_points(&Points::Lines { count: 30 }),
        _ => {}
    }
    setup.choose_files(shelf)
}

/// An input for a folder without one. A single structure there can only be meant.
fn fresh(shelf: &mut Shelf) -> Result<Setup, Trouble> {
    let found = shelf.folder.structures();
    if let [name] = &found[..] {
        match shelf.folder.structure(name) {
            Ok(structure) => return Setup::suggested(Some(&structure), shelf),
            Err(Trouble::Needs(name)) => return Err(Trouble::Needs(name)),
            // Its reason comes when it is chosen.
            Err(Trouble::Failed(_)) => {}
        }
    }
    Setup::suggested(None, shelf)
}

/// Does one change, or says why it makes no sense.
fn change(setup: &mut Setup, id: &str, value: &str, shelf: &mut Shelf) -> Result<(), Trouble> {
    if id == "structure" {
        if setup.found.iter().any(|name| name == value) {
            let structure = shelf.folder.structure(value)?;
            take_structure(setup, &structure, shelf)?;
        }
        return Ok(());
    }
    let is_file = id == "pseudo_dir" || id.starts_with("file-") || id == "lspinorb";
    // The cutoffs and the bands follow the files and the electrons if they did before.
    let quality = setup.quality().filter(|_| is_file);
    let has_usual_bands = setup.usual_bands().is_some_and(|n| setup.input.number("nbnd") == Some(n as f64));
    fields::apply(setup, id, value).map_err(Trouble::Failed)?;
    if id == "pseudo_dir" {
        setup.choose_files(shelf)?;
    } else if is_file || id == "order" {
        setup.refresh(shelf)?;
    }
    if id == "lspinorb" {
        setup.fit_files_to_orbit(shelf)?;
    }
    if let Some(quality) = quality {
        setup.set_quality(quality);
    }
    if let Some(bands) = setup.usual_bands().filter(|_| has_usual_bands && (is_file || id == "tot_charge")) {
        setup.set("nbnd", bands.to_string());
    }
    Ok(())
}

fn fill(folder: &Folder, name: &str, library: &mut Library, fill: Fill) -> Result<Form, Trouble> {
    let mut shelf = Shelf { folder, library };
    let before = folder.text(name, &fill.texts)?;
    let mut setup = match &before {
        Some(text) => Setup::read(Input::new(text), &mut shelf)?,
        None => fresh(&mut shelf)?,
    };
    if setup.crystal.is_example {
        setup.found = folder.structures();
    }
    let mut wrong = None;
    if let Some((id, value)) = &fill.set {
        let mut changed = setup.clone();
        match change(&mut changed, id, value, &mut shelf) {
            Ok(()) => setup = changed,
            Err(Trouble::Failed(why)) => wrong = Some((id.clone(), value.clone(), why)),
            Err(needs) => return Err(needs),
        }
    }
    let mut form = fields::form(&setup, name, &fill.chosen, wrong);
    let text = setup.input.text();
    if before.as_deref() != Some(text) {
        form.files.push((name.to_owned(), text.to_owned()));
    }
    Ok(form)
}

fn view(session: Session) {
    let path = session.path.to_owned();
    let beside = session.beside.map(<[String]>::to_vec);
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut library = Library::default();
    session.show_form(vec![name.clone()], move |ask| match ask {
        Ask::Fill(ask) => {
            let folder = Folder { path: &path, beside: beside.as_deref() };
            match fill(&folder, &name, &mut library, ask) {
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
