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
    Vibrations,
    Optics,
}

/// A task, its name in the form, and what people call it.
pub type Named = (Task, &'static str, &'static str);

/// Those that every program can do in one step.
pub const TASKS: [Named; 6] = [
    (Task::Relax, "relax", "Relax atoms"),
    (Task::Cell, "cell", "Relax atoms and cell"),
    (Task::Energy, "energy", "Single energy"),
    (Task::Dos, "dos", "Density of states"),
    (Task::Bands, "bands", "Band structure"),
    (Task::Heat, "md", "Molecular dynamics"),
];

/// The tasks to choose from, each with a small picture and what one gets from it.
pub fn cards(tasks: &[Named]) -> Control {
    let card = |(task, id, name): &Named| Card {
        value: id.to_string(),
        name: name.to_string(),
        hint: match task {
            Task::Relax => "Where the atoms rest",
            Task::Cell => "And the size of the cell",
            Task::Energy => "Nothing moves",
            Task::Dos => "Levels at each energy",
            Task::Bands => "The gap, and its kind",
            Task::Heat => "Atoms at a temperature",
            Task::Vibrations => "Frequencies, and stiffness",
            Task::Optics => "How light is taken up",
        }
        .into(),
        picture: draw::icon(*task),
    };
    Control::Cards(tasks.iter().map(card).collect())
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

/// What a calculation does in one sentence. `with` is how, such as `520 eV`.
pub fn summary(task: Task, material: &str, with: &[String]) -> String {
    let does = match task {
        Task::Relax => "Relaxes the atoms of",
        Task::Cell => "Relaxes the atoms and the cell of",
        Task::Energy => "Works out the energy of",
        Task::Dos => "Works out the density of states of",
        Task::Bands => "Works out the band structure of",
        Task::Heat => "Lets the atoms move in",
        Task::Vibrations => "Works out the vibrations of",
        Task::Optics => "Works out the optical properties of",
    };
    match with {
        [] => format!("{does} {material}."),
        [only] => format!("{does} {material} with {only}."),
        [all @ .., last] => format!("{does} {material} with {} and {last}.", all.join(", ")),
    }
}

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
        Task::Dos | Task::Optics => spacing / 1.6,
        Task::Heat => spacing * 1.8,
        _ => spacing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_calculation_is_told_in_a_sentence() {
        let with = ["PBE", "520 eV", "4×4×4 k-points"].map(str::to_owned);
        let wanted = "Relaxes the atoms of NiO with PBE, 520 eV and 4×4×4 k-points.";
        assert_eq!(summary(Task::Relax, "NiO", &with), wanted);
        assert_eq!(summary(Task::Energy, "Si2", &with[..1]), "Works out the energy of Si2 with PBE.");
        assert_eq!(summary(Task::Energy, "Si2", &[]), "Works out the energy of Si2.");
    }
}
