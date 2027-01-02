//! The kinds of atoms in an input, and putting another structure into it.

use atomforge::{Structure, elements, simulation::read_simulation_format};
use calculation::{crystal::Crystal, folder::sorted};

use crate::{input::Input, settings::about, shelf::Look};

/// What marks an input whose atoms only stand in for others.
pub const EXAMPLE: &str =
    "! Silicon as an example. Choose a structure, or change the cell and the atoms below.";

/// A row of ATOMIC_SPECIES.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Species {
    /// Such as `Ni`, or `Ni1` and `Ni2` for two kinds of the same element.
    pub label: String,
    pub element: String,
    pub mass: f64,
    pub file: String,
    /// How many atoms are of this kind.
    pub count: usize,
    pub look: Look,
}

fn element(label: &str) -> String {
    let letters: String = label.chars().take_while(char::is_ascii_alphabetic).take(2).collect();
    let mut letters = letters.to_ascii_lowercase();
    if let Some(first) = letters.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    if elements::atomic_number(&letters) == 0 {
        letters.truncate(1);
    }
    letters
}

pub fn species(input: &Input) -> Vec<Species> {
    let atoms: Vec<&str> = labels(input);
    let rows = input.rows("ATOMIC_SPECIES").map_or(&[][..], |(_, rows)| rows);
    let read = |row: &String| {
        let mut words = row.split_whitespace();
        let label = words.next()?.to_owned();
        let mass = words.next()?.replace(['d', 'D'], "e").parse().ok()?;
        let count = atoms.iter().filter(|atom| atom.eq_ignore_ascii_case(&label)).count();
        let file = words.next().unwrap_or_default().to_owned();
        Some(Species { element: element(&label), label, mass, file, count, look: Look::Unknown })
    };
    rows.iter().filter_map(read).collect()
}

/// The kind of each atom.
pub fn labels(input: &Input) -> Vec<&str> {
    let rows = input.rows("ATOMIC_POSITIONS").map_or(&[][..], |(_, rows)| rows);
    rows.iter().filter_map(|row| row.split_whitespace().next()).collect()
}

pub fn write_species(input: &mut Input, all: &[Species]) {
    let row =
        |one: &Species| format!("  {:<4} {:>9.4}  {}", one.label, one.mass, one.file).trim_end().to_owned();
    input.set_card("ATOMIC_SPECIES", "", &all.iter().map(row).collect::<Vec<_>>());
}

pub fn crystal(input: &Input) -> Result<Crystal, String> {
    let mut crystal = Crystal::of(&read_simulation_format(&input.plain(), "pwi")?)?;
    crystal.is_example = input.text().contains(EXAMPLE);
    Ok(crystal)
}

/// Replaces the cell and the atoms. The files of the pseudopotentials stay if their element does.
pub fn set_structure(input: &mut Input, structure: &Structure) {
    let old = species(input);
    let kinds = sorted(structure);
    for key in ["a", "b", "c", "cosab", "cosac", "cosbc"] {
        input.remove(key);
    }
    for start in ["celldm(", "starting_magnetization(", "hubbard_"] {
        input.keys(start).iter().for_each(|key| input.remove(key));
    }
    let same = kinds.len() == old.len() && kinds.iter().zip(&old).all(|(kind, old)| kind.symbol == old.label);
    if !same {
        input.remove_card("HUBBARD");
    }
    for card in ["OCCUPATIONS", "CONSTRAINTS", "ATOMIC_VELOCITIES", "ATOMIC_FORCES"] {
        input.remove_card(card);
    }
    for (key, value) in [("ibrav", 0), ("nat", structure.atoms.len()), ("ntyp", kinds.len())] {
        input.set("SYSTEM", key, &value.to_string(), about(key).1);
    }
    let new = kinds.iter().map(|atoms| Species {
        label: atoms.symbol.clone(),
        element: atoms.symbol.clone(),
        mass: elements::atomic_mass(elements::atomic_number(&atoms.symbol)),
        file: old
            .iter()
            .find(|old| old.element == atoms.symbol)
            .map(|old| old.file.clone())
            .unwrap_or_default(),
        ..Default::default()
    });
    write_species(input, &new.collect::<Vec<_>>());
    let row = |[x, y, z]: [f64; 3]| format!("{x:15.10} {y:15.10} {z:15.10}");
    input.set_card("CELL_PARAMETERS", "angstrom", &structure.cell_vectors.map(row));
    let mut atoms = vec![];
    for kind in &kinds {
        for (place, fixed) in kind.places.iter().zip(&kind.fixed) {
            let free = |axis: u8| if fixed & (1 << axis) == 0 { 1 } else { 0 };
            let held = if *fixed == 0 { "".into() } else { format!("  {} {} {}", free(0), free(1), free(2)) };
            atoms.push(format!("  {:<4} {}{held}", kind.symbol, row(*place)));
        }
    }
    input.set_card("ATOMIC_POSITIONS", "crystal", &atoms);
    // It is the user's own now.
    if let Some(at) = input.text().find(EXAMPLE) {
        let mut text = input.text().to_owned();
        let end = (at + EXAMPLE.len() + 1).min(text.len());
        text.replace_range(at..end, "");
        *input = Input::new(&text);
    }
}

/// Two atoms of silicon.
pub fn example() -> Structure {
    let half = 5.43 / 2.;
    Structure {
        has_unit_cell: true,
        cell_vectors: [[0., half, half], [half, 0., half], [half, half, 0.]],
        atoms: [0., half / 2.].map(|at| atomforge::AtomSite::new("Si", [at; 3])).into_iter().collect(),
        ..Default::default()
    }
}
