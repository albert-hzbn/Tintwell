//! What programs for quantum chemistry and molecular dynamics write and read, besides the formats that
//! AtomForge knows. Each reader gives all steps that the file has.

mod molecules;
mod solids;
mod vasp;

pub use molecules::{
    cube, gamess_input, gamess_output, gaussian_output, molden, nwchem_input, nwchem_output, orca_input,
    orca_output, qchem_input, qchem_output, turbomole,
};
pub use solids::{abinit, aims, cp2k, espresso_output, gromacs, siesta};
pub use vasp::{outcar, vasp_head, vasprun, xdatcar};

use atomforge::{AtomSite, Structure};

use crate::rows::*;

type Steps = Result<Vec<Structure>>;

fn molecule_of(atoms: Vec<AtomSite>) -> Structure {
    Structure { atoms, ..Default::default() }
}

fn crystal(cell: [Point; 3], atoms: Vec<AtomSite>) -> Structure {
    Structure { atoms, has_unit_cell: true, cell_vectors: cell, ..Default::default() }
}

fn three(lines: &[&str], from: usize) -> Option<[Point; 3]> {
    Some([point(lines.get(from)?)?, point(lines.get(from + 1)?)?, point(lines.get(from + 2)?)?])
}

fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// What is behind the last `=` or `:`.
fn after<'a>(line: &'a str, mark: &str) -> &'a str {
    line.split_once(mark).map_or("", |(_, rest)| rest.trim())
}

// VASP

// Quantum ESPRESSO

// Molecules in outputs

// Molecules in inputs

// Crystals in inputs

trait With {
    fn with(self, atoms: Vec<AtomSite>) -> Self;
}

impl With for Structure {
    fn with(mut self, atoms: Vec<AtomSite>) -> Structure {
        self.atoms = atoms;
        self
    }
}
