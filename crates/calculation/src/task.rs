//! What a calculation is for, and how good it should be.

use extension::form::{Card, Control};

use crate::draw;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    Relax,
    Cell,
    Energy,
    Dos,
    Bands,
    Heat,
}

pub const TASKS: [(Task, &str, &str); 6] = [
    (Task::Relax, "relax", "Relax atoms"),
    (Task::Cell, "cell", "Relax atoms and cell"),
    (Task::Energy, "energy", "Single energy"),
    (Task::Dos, "dos", "Density of states"),
    (Task::Bands, "bands", "Band structure"),
    (Task::Heat, "md", "Molecular dynamics"),
];

/// The tasks to choose from, each with a small picture and what one gets from it.
pub fn cards() -> Control {
    let card = |(task, id, name): (Task, &str, &str)| Card {
        value: id.into(),
        name: name.into(),
        hint: match task {
            Task::Relax => "Where the atoms rest",
            Task::Cell => "And the size of the cell",
            Task::Energy => "Nothing moves",
            Task::Dos => "Levels at each energy",
            Task::Bands => "The gap, and its kind",
            Task::Heat => "Atoms at a temperature",
        }
        .into(),
        picture: draw::icon(task),
    };
    Control::Cards(TASKS.map(card).into())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    Quick,
    Normal,
    Precise,
}

pub const QUALITIES: [(Quality, &str, &str); 3] = [
    (Quality::Quick, "quick", "Quick test"),
    (Quality::Normal, "normal", "Normal"),
    (Quality::Precise, "precise", "Precise"),
];

/// The distance of the k-points that is suggested, in 1/Å.
pub fn spacing(task: Task, quality: Quality, is_metal: bool) -> f64 {
    let spacing = match (quality, is_metal) {
        (Quality::Quick, true) => 0.3,
        (Quality::Normal, true) => 0.2,
        (Quality::Precise, true) => 0.14,
        (Quality::Quick, false) => 0.45,
        (Quality::Normal, false) => 0.3,
        (Quality::Precise, false) => 0.22,
    };
    match task {
        Task::Dos => spacing / 1.6,
        Task::Heat => spacing * 1.8,
        _ => spacing,
    }
}
