//! The atomic structure (the C++ model/Structure.h): atoms with per-atom
//! metadata, an optional unit cell with periodicity, and optional per-atom
//! arrays from builders and analyses.

use super::elements;

#[derive(Clone, Debug, PartialEq)]
pub struct AtomSite {
    pub symbol: String,
    pub atomic_number: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    /// Coordinates held fixed in a relaxation: bit 0 x, bit 1 y, bit 2 z.
    pub fixed: u8,
    /// Initial magnetic moment (Bohr magnetons).
    pub magmom: f64,
    /// Charge (e).
    pub charge: f64,
    /// Velocity (Angstrom/fs).
    pub velocity: [f64; 3],
}

impl Default for AtomSite {
    fn default() -> Self {
        Self {
            symbol: String::new(),
            atomic_number: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            r: 1.0,
            g: 1.0,
            b: 1.0,
            fixed: 0,
            magmom: 0.0,
            charge: 0.0,
            velocity: [0.0; 3],
        }
    }
}

impl AtomSite {
    /// An atom of an element at a position, in the element's default colour.
    pub fn new(symbol: &str, position: [f64; 3]) -> Self {
        let z = elements::atomic_number(symbol);
        let [r, g, b] = elements::default_colour(z);
        Self {
            symbol: symbol.to_string(),
            atomic_number: z,
            x: position[0],
            y: position[1],
            z: position[2],
            r,
            g,
            b,
            ..Default::default()
        }
    }

    pub fn position(&self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }

    pub fn set_position(&mut self, p: [f64; 3]) {
        self.x = p[0];
        self.y = p[1];
        self.z = p[2];
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Structure {
    pub atoms: Vec<AtomSite>,
    pub has_unit_cell: bool,
    /// Rows are the cell vectors a, b and c.
    pub cell_vectors: [[f64; 3]; 3],
    /// Periodic along a, b and c (with a cell).
    pub pbc: [bool; 3],
    pub cell_offset: [f64; 3],
    pub load_note: String,
}

impl Default for Structure {
    fn default() -> Self {
        Self {
            atoms: Vec::new(),
            has_unit_cell: false,
            cell_vectors: [[0.0; 3]; 3],
            pbc: [true, true, true],
            cell_offset: [0.0; 3],
            load_note: String::new(),
        }
    }
}

impl Structure {
    /// Periodic along at least one cell vector (with a cell).
    pub fn is_periodic(&self) -> bool {
        self.has_unit_cell && self.pbc.iter().any(|&p| p)
    }
}
