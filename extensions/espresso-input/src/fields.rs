//! The form: its fields, what happens when one changes, and what each one does in plain words.

mod changes;
mod controls;
mod effort;
mod explanations;
mod groups;
mod problems;

pub use changes::apply;
pub use groups::groups;

use calculation::{
    controls::{self as shared, written},
    points::Points,
    task::{self, Quality, Task},
};
use extension::form::{Form, Group};

use crate::settings::Setup;

/// What happens when a value was typed that makes no sense: the field, the value, and why.
pub type Wrong = (String, String, String);

/// Which kind of atoms a field such as `file-0` is about.
fn index_of(id: &str, start: &str) -> Option<usize> {
    id.strip_prefix(start)?.parse().ok()
}

/// How the van der Waals correction is called in the form.
fn attraction(setup: &Setup) -> String {
    match setup.word("vdw_corr").as_str() {
        "" | "none" => "none".into(),
        "grimme-d3" | "dft-d3" | "d3" => match setup.number("dftd3_version", 3.) as i32 {
            3 => "d3".into(),
            4 => "d3bj".into(),
            other => format!("d3, version {other}"),
        },
        other => other.into(),
    }
}

/// What happens with this input, in one sentence.
fn summary(setup: &Setup) -> String {
    let mut functional = match setup.functional().as_str() {
        "files" => setup.files_functional().unwrap_or("the functional of the files").to_owned(),
        "hse" => "HSE06".into(),
        "pbesol" => "PBEsol".into(),
        other => other.to_uppercase(),
    };
    if (0..setup.species.len()).any(|index| setup.hubbard(index) != 0.) {
        functional += " + U";
    }
    if attraction(setup) != "none" {
        functional += " + van der Waals";
    }
    let mut with = vec![functional, format!("{} Ry", written(setup.cutoff())), setup.points().about()];
    if setup.has_orbit() {
        with.push("spin-orbit coupling".into());
    } else if setup.has_spins() {
        with.push("spins".into());
    }
    if setup.task() == Task::Heat {
        with.push(format!("{} K", written(setup.number("tempw", 300.))));
    }
    match setup.number("tot_charge", 0.) {
        0. => {}
        charge => with.push(format!("a charge of {} e", written(charge))),
    }
    task::summary(setup.task(), &setup.crystal.formula(), &with)
}

/// Adds what would be better to each field.
fn suggest(setup: &Setup, groups: &mut [Group]) {
    // These are a choice of the user, or have controls that say it better.
    const FREE: [&str; 15] = [
        "task",
        "quality",
        "spacing",
        "structure",
        "shift",
        "tempw",
        "nstep",
        "cell_dofree",
        "ion_dynamics",
        "ion_temperature",
        "press",
        "mixing",
        "order",
        "restart_mode",
        "hours",
    ];
    let quality = setup.quality().unwrap_or(Quality::Normal);
    let usual = setup.usual(quality);
    shared::suggest(groups, &self::groups(&usual), &FREE, |id| problems::fix(setup, id));
    let mut fields = groups.iter_mut().flat_map(|group| &mut group.fields);
    if let (Points::Grid { counts, .. }, Some(field)) =
        (setup.points(), fields.find(|field| field.id == "spacing"))
    {
        // The exact distance depends on the cell, so the number of points counts.
        let spacing = setup.spacing_for(setup.task(), quality);
        field.suggested = (setup.crystal.grid(spacing) != counts).then(|| written(spacing));
    }
}

/// `file` is the name of the input.
pub fn form(setup: &Setup, file: &str, chosen: &str, wrong: Option<Wrong>) -> Form {
    let mut groups = groups(setup);
    suggest(setup, &mut groups);
    let mut fields = groups.iter_mut().flat_map(|group| &mut group.fields);
    if let Some((id, value, why)) = wrong
        && let Some(field) = fields.find(|field| field.id == id)
    {
        field.value = value;
        field.problem = why;
        field.suggested = None;
    }
    // A field may be gone after another task was chosen.
    let is_there = groups.iter().flat_map(|group| &group.fields).any(|field| field.id == chosen);
    let chosen = if is_there { chosen } else { "task" };
    let crystal = &setup.crystal;
    let (title, about) = match (&setup.trouble, crystal.is_example) {
        (Some(_), _) => ("Unknown structure".into(), format!("{file}, with a structure that cannot be read")),
        (_, true) => ("No structure yet".into(), format!("{file}, with silicon as an example")),
        _ => (crystal.formula(), format!("{} · {file}", crystal.about())),
    };
    Form {
        title,
        about,
        summary: if setup.trouble.is_none() { summary(setup) } else { String::new() },
        meters: effort::meters(setup),
        groups,
        chosen: chosen.into(),
        details: explanations::details(setup, chosen),
        notes: problems::notes(setup, file),
        files: vec![],
    }
}
