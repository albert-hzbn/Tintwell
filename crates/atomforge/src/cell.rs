//! Cell matrices, fractional coordinates and minimum images (the C++
//! math/StructureMath.h, in double precision).

use glam::{DMat3, DVec3};

use super::Structure;

/// The cell as a matrix whose columns are a, b and c.
pub fn cell_matrix(s: &Structure) -> DMat3 {
    let [a, b, c] = s.cell_vectors;
    DMat3::from_cols(DVec3::from(a), DVec3::from(b), DVec3::from(c))
}

/// Cell and inverse when the structure has a cell with volume.
pub fn cell_matrices(s: &Structure) -> Option<(DMat3, DMat3)> {
    if !s.has_unit_cell {
        return None;
    }
    let cell = cell_matrix(s);
    let det = cell.determinant();
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    Some((cell, cell.inverse()))
}
