//! What a calculation is for, and how good it should be.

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
