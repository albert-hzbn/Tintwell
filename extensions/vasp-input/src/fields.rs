//! The form: its fields, what happens when one changes, and what each one does in plain words.

mod changes;
mod controls;
mod effort;
mod explanations;
mod groups;
mod problems;

pub use changes::apply;
pub use explanations::details;
pub use groups::groups;
use problems::{fix, notes};

use calculation::{
    controls::{self as shared, written},
    points::Points,
    task::{self, Quality},
};
use extension::form::{Form, Group};

use crate::settings::Setup;

/// What happens when a value was typed that makes no sense: the field, the value, and why.
pub type Wrong = (String, String, String);

fn algorithm(setup: &Setup) -> String {
    let word = setup.incar.get("ALGO").unwrap_or("Normal");
    let lower = word.to_ascii_lowercase();
    let known = [("n", "Normal"), ("v", "VeryFast"), ("f", "Fast"), ("a", "All"), ("d", "Damped")];
    let found = known.iter().find(|(first, _)| lower.starts_with(first));
    found.map_or(word.to_owned(), |(_, name)| name.to_string())
}

fn precision(setup: &Setup) -> String {
    let word = setup.incar.get("PREC").unwrap_or("Normal");
    match word.to_ascii_lowercase().chars().next() {
        Some('a') => "Accurate".into(),
        Some('n') => "Normal".into(),
        _ => word.to_owned(),
    }
}

/// Whether projectors only count near the atoms.
fn is_near(setup: &Setup) -> Option<bool> {
    match setup.incar.get("LREAL").unwrap_or("F").trim_start_matches('.').chars().next()? {
        'F' | 'f' => Some(false),
        'A' | 'a' => Some(true),
        _ => None,
    }
}

/// What happens with these files, in one sentence.
fn summary(setup: &Setup) -> String {
    let name = match setup.functional() {
        "pbe" => "PBE",
        "pbesol" => "PBEsol",
        "r2scan" => "r²SCAN",
        "mbj" => "mBJ",
        "hse" => "HSE06",
        _ => "its own functional",
    };
    let mut functional = name.to_owned();
    if setup.hubbard().is_some() {
        functional += " + U";
    }
    if setup.number("IVDW", 0.) != 0. {
        functional += " + van der Waals";
    }
    let mut with = vec![functional, format!("{} eV", written(setup.cutoff())), setup.points.about()];
    if setup.has_orbit() {
        with.push("spin-orbit coupling".into());
    } else if setup.has_spins() {
        with.push("spins".into());
    }
    if setup.task() == task::Task::Heat {
        with.push(format!("{} K", written(setup.number("TEBEG", 0.))));
    }
    if let Some(charge) = setup.charge().filter(|charge| *charge != 0.) {
        with.push(format!("a charge of {} e", written(charge)));
    }
    task::summary(setup.task(), &setup.crystal.formula(), &with)
}

/// Adds what would be better to each field.
fn suggest(setup: &Setup, groups: &mut [Group]) {
    // These are a choice of the user, or have controls that say it better.
    const FREE: [&str; 16] = [
        "task",
        "quality",
        "spacing",
        "TEBEG",
        "TEEND",
        "thermostat",
        "NSW",
        "ISIF",
        "IBRION",
        "center",
        "structure",
        "PSTRESS",
        "elastic",
        "NFREE",
        "CSHIFT",
        "mixing",
    ];
    let quality = setup.quality().unwrap_or(Quality::Normal);
    let mut usual = setup.usual();
    usual.set_quality(quality);
    shared::suggest(groups, &self::groups(&usual), &FREE, |id| fix(setup, id));
    let mut fields = groups.iter_mut().flat_map(|group| &mut group.fields);
    if let (Points::Grid { counts, .. }, Some(field)) =
        (&setup.points, fields.find(|field| field.id == "spacing"))
    {
        // The exact distance depends on the cell, so the number of points counts.
        let spacing = setup.spacing_for(setup.task(), quality);
        field.suggested = (setup.crystal.grid(spacing) != *counts).then(|| written(spacing));
    }
}

pub fn form(setup: &Setup, chosen: &str, wrong: Option<Wrong>) -> Form {
    let mut groups = groups(setup);
    suggest(setup, &mut groups);
    let mut fields = groups.iter_mut().flat_map(|group| &mut group.fields);
    if let Some((id, value, why)) = wrong
        && let Some(field) = fields.find(|field| field.id == id)
    {
        field.value = value;
        field.problem = why;
    }
    // A field may be gone after another task was chosen.
    let is_there = groups.iter().flat_map(|group| &group.fields).any(|field| field.id == chosen);
    let chosen = if is_there { chosen } else { "task" };
    let crystal = &setup.crystal;
    let (title, about) = match crystal.is_example {
        true => ("No structure yet".into(), "INCAR and KPOINTS, with silicon as an example".into()),
        false => (crystal.formula(), format!("{} · INCAR and KPOINTS", crystal.about())),
    };
    Form {
        title,
        about,
        summary: summary(setup),
        meters: effort::meters(setup),
        groups,
        chosen: chosen.into(),
        details: details(setup, chosen),
        notes: notes(setup),
        files: vec![],
    }
}
