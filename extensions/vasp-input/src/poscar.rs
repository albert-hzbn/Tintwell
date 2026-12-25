//! The text of a POSCAR: reading it, and making one from another file with a structure.

use atomforge::{Structure, poscar};
use calculation::{crystal::Crystal, folder::sorted};

pub fn read(text: &str) -> Result<Crystal, String> {
    let mut structure = Structure::default();
    poscar::read(text, &mut structure)?;
    Crystal::of(&structure)
}

/// A POSCAR with the atoms of each element next to each other, as POTCAR needs them.
pub fn write(structure: &Structure, from: &str) -> String {
    let kinds = sorted(structure);
    let mut text = format!("Made from {}\n1.0\n", from.replace(['\n', '\r'], " "));
    for [x, y, z] in structure.cell_vectors {
        text += &format!("{x:16.10} {y:16.10} {z:16.10}\n");
    }
    let names: Vec<_> = kinds.iter().map(|atoms| atoms.symbol.as_str()).collect();
    let counts: Vec<_> = kinds.iter().map(|atoms| atoms.places.len().to_string()).collect();
    text += &format!("{}\n{}\n", names.join(" "), counts.join(" "));
    let is_held = kinds.iter().any(|atoms| atoms.fixed.iter().any(|fixed| *fixed != 0));
    if is_held {
        text += "Selective dynamics\n";
    }
    text += "Direct\n";
    for atoms in &kinds {
        for ([x, y, z], fixed) in atoms.places.iter().zip(&atoms.fixed) {
            text += &format!("{x:14.10} {y:14.10} {z:14.10}");
            if is_held {
                let free = |axis: u8| if fixed & (1 << axis) == 0 { "T" } else { "F" };
                text += &format!("  {} {} {}", free(0), free(1), free(2));
            }
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poscar_says_what_there_is() {
        let text = "FeO\n4.3\n0 .5 .5\n.5 0 .5\n.5 .5 0\nFe O\n1 1\nDirect\n0 0 0\n.5 .5 .5\n";
        let crystal = read(text).unwrap();
        assert_eq!((crystal.formula().as_str(), crystal.atoms()), ("FeO", 2));
        assert!(crystal.may_be_magnetic() && !crystal.is_metal());
        // 2π √3 / 4.3 for each edge.
        assert_eq!(crystal.grid(0.25), [11; 3]);
    }

    #[test]
    fn atoms_are_sorted_and_stay_where_they_are() {
        let mixed = "x\n1\n4 0 0\n0 5 0\n0 0 6\nO Fe O\n1 1 1\nSelective dynamics\nDirect\n.1 .2 .3 T T F\n0 0 0 T T T\n.5 .5 .9 T T T\n";
        let mut before = Structure::default();
        poscar::read(mixed, &mut before).unwrap();
        let text = write(&before, "mixed.cif");
        assert!(text.contains("O Fe\n2 1\nSelective dynamics\nDirect\n"), "{text}");
        assert!(text.contains("T T F") && text.starts_with("Made from mixed.cif\n"), "{text}");
        let mut after = Structure::default();
        poscar::read(&text, &mut after).unwrap();
        for (old, new) in [(0, 0), (2, 1), (1, 2)] {
            let (a, b) = (&before.atoms[old], &after.atoms[new]);
            assert_eq!((&a.symbol, a.fixed), (&b.symbol, b.fixed));
            assert!(a.position().iter().zip(b.position()).all(|(a, b)| (a - b).abs() < 1e-8));
        }
    }
}
