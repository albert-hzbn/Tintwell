//! The shapes that cells have: their sides, and the tetrahedra that they can be cut into.

use std::collections::HashMap;

use crate::{data::Result, mesh::Cells};

/// Some cells: how many corners each has, and which.
pub type Part = (Table, (Vec<u32>, Vec<u32>));

/// The lists in which files for surfaces keep their cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Table {
    /// With a list of what each cell is.
    Any,
    Vertices,
    Lines,
    Strips,
    Polygons,
}

pub const POLYHEDRON: u8 = 42;

/// Puts the lists of a file behind each other, as its numbers on cells are.
pub fn join(lists: Vec<Part>, kinds: &[u32], sides: HashMap<u32, Vec<Vec<u32>>>) -> Result<Cells> {
    let (mut connect, mut offsets, mut all) = (vec![], vec![0], vec![]);
    let mut order = lists;
    let rank = |table: Table| match table {
        Table::Any | Table::Vertices => 0,
        Table::Lines => 1,
        Table::Polygons => 2,
        Table::Strips => 3,
    };
    order.sort_by_key(|(table, _)| rank(*table));
    for (table, (points, ends)) in order {
        let base = connect.len() as u32;
        let count = ends.len().max(1) - 1;
        if ends.last().is_some_and(|last| *last as usize > points.len()) || !ends.is_sorted() {
            return Err("a list of cells is too short".into());
        }
        connect.extend(points);
        offsets.extend(ends.iter().skip(1).map(|end| base + end));
        match table {
            Table::Any if kinds.len() < count => return Err("it does not say what all cells are".into()),
            Table::Any => all.extend(kinds[..count].iter().map(|kind| *kind as u8)),
            Table::Vertices => all.extend(std::iter::repeat_n(2, count)),
            Table::Lines => all.extend(std::iter::repeat_n(4, count)),
            Table::Polygons => all.extend(std::iter::repeat_n(7, count)),
            Table::Strips => all.extend(std::iter::repeat_n(6, count)),
        }
    }
    Ok(Cells::List { connect, offsets, kinds: all, sides })
}

/// Old files write cells of any shape as their sides: how many, and each with its number of points. Takes
/// these out, so that such cells also only have points.
pub fn take_sides(
    connect: &mut Vec<u32>,
    offsets: &mut [u32],
    kinds: &[u32],
) -> Result<HashMap<u32, Vec<Vec<u32>>>> {
    let mut sides = HashMap::new();
    if !kinds.contains(&(POLYHEDRON as u32)) {
        return Ok(sides);
    }
    let old = std::mem::take(connect);
    let ends = offsets.to_vec();
    for (cell, pair) in ends.windows(2).enumerate() {
        let points = old.get(pair[0] as usize..pair[1] as usize).ok_or("a list of cells is too short")?;
        if kinds.get(cell) == Some(&(POLYHEDRON as u32)) {
            let all = read_sides(points).ok_or("a cell has broken sides")?;
            let mut points: Vec<u32> = all.iter().flatten().copied().collect();
            points.sort_unstable();
            points.dedup();
            connect.extend(points);
            sides.insert(cell as u32, all);
        } else {
            connect.extend(points);
        }
        offsets[cell + 1] = connect.len() as u32;
    }
    Ok(sides)
}

/// The number of sides, and then the number of points and the points of each.
pub fn read_sides(stream: &[u32]) -> Option<Vec<Vec<u32>>> {
    let (count, mut rest) = stream.split_first()?;
    let mut sides = vec![];
    for _ in 0..*count {
        let (size, after) = rest.split_first()?;
        let (side, after) = after.split_at_checked(*size as usize)?;
        sides.push(side.to_vec());
        rest = after;
    }
    Some(sides)
}

const TETRA: &[&[u8]] = &[&[0, 1, 3], &[1, 2, 3], &[2, 0, 3], &[0, 2, 1]];
const HEXA: &[&[u8]] =
    &[&[0, 4, 7, 3], &[1, 2, 6, 5], &[0, 1, 5, 4], &[3, 7, 6, 2], &[0, 3, 2, 1], &[4, 5, 6, 7]];
const VOXEL: &[&[u8]] =
    &[&[0, 4, 6, 2], &[1, 3, 7, 5], &[0, 1, 5, 4], &[2, 6, 7, 3], &[0, 2, 3, 1], &[4, 5, 7, 6]];
const WEDGE: &[&[u8]] = &[&[0, 1, 2], &[3, 5, 4], &[0, 3, 4, 1], &[1, 4, 5, 2], &[2, 5, 3, 0]];
const PYRAMID: &[&[u8]] = &[&[0, 3, 2, 1], &[0, 1, 4], &[1, 2, 4], &[2, 3, 4], &[3, 0, 4]];
const PENTA: &[&[u8]] = &[
    &[0, 4, 3, 2, 1],
    &[5, 6, 7, 8, 9],
    &[0, 1, 6, 5],
    &[1, 2, 7, 6],
    &[2, 3, 8, 7],
    &[3, 4, 9, 8],
    &[4, 0, 5, 9],
];
const HEXAGONAL: &[&[u8]] = &[
    &[0, 5, 4, 3, 2, 1],
    &[6, 7, 8, 9, 10, 11],
    &[0, 1, 7, 6],
    &[1, 2, 8, 7],
    &[2, 3, 9, 8],
    &[3, 4, 10, 9],
    &[4, 5, 11, 10],
    &[5, 0, 6, 11],
];

/// What a cell is. Curved ones are drawn between their corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Vertices,
    Lines,
    /// A flat cell, with the points around it.
    Face(&'static [u8]),
    /// The same with all of its points.
    Polygon,
    Strip,
    /// Its sides, and how many corners it has.
    Solid(&'static [&'static [u8]], usize),
    Polyhedron,
    Unknown,
}

pub fn shape(kind: u8) -> Shape {
    match kind {
        1 | 2 => Shape::Vertices,
        3 | 4 => Shape::Lines,
        21 | 35 | 68 | 75 => Shape::Lines,
        5 | 22 | 34 | 69 | 76 => Shape::Face(&[0, 1, 2]),
        8 => Shape::Face(&[0, 1, 3, 2]),
        9 | 23 | 28 | 30 | 70 | 77 => Shape::Face(&[0, 1, 2, 3]),
        6 => Shape::Strip,
        7 => Shape::Polygon,
        10 | 24 | 71 | 78 => Shape::Solid(TETRA, 4),
        11 => Shape::Solid(VOXEL, 8),
        12 | 25 | 29 | 33 | 72 | 79 => Shape::Solid(HEXA, 8),
        13 | 26 | 31 | 32 | 73 | 80 => Shape::Solid(WEDGE, 6),
        14 | 27 | 37 | 74 | 81 => Shape::Solid(PYRAMID, 5),
        15 => Shape::Solid(PENTA, 10),
        16 => Shape::Solid(HEXAGONAL, 12),
        POLYHEDRON => Shape::Polyhedron,
        _ => Shape::Unknown,
    }
}

/// The two ends of a curved line come first, and what is between them after.
pub fn line_order(kind: u8, points: &[u32]) -> Vec<u32> {
    if matches!(kind, 3 | 4) || points.len() < 3 {
        return points.to_vec();
    }
    let mut order = vec![points[0]];
    order.extend(&points[2..]);
    order.push(points[1]);
    order
}

/// Cuts a solid cell into tetrahedra, and gives their corners as places in the list of its points.
pub fn tetrahedra(kind: u8, sides: &[&[u8]], mut each: impl FnMut([u8; 4])) {
    // All along the same diagonal, so that neighbors in a grid fit.
    const CUBE: [[u8; 4]; 6] =
        [[0, 1, 2, 6], [0, 2, 3, 6], [0, 3, 7, 6], [0, 7, 4, 6], [0, 4, 5, 6], [0, 5, 1, 6]];
    match shape(kind) {
        Shape::Solid(_, 4) => each([0, 1, 2, 3]),
        Shape::Solid(_, 8) => {
            // Voxels count their points in another order.
            let place = |v: u8| if kind == 11 { [0, 1, 3, 2, 4, 5, 7, 6][v as usize] } else { v };
            CUBE.into_iter().for_each(|tetra| each(tetra.map(place)));
        }
        Shape::Solid(_, 6) => [[0, 1, 2, 3], [1, 2, 3, 4], [2, 3, 4, 5]].into_iter().for_each(each),
        Shape::Solid(_, 5) => [[0, 1, 2, 4], [0, 2, 3, 4]].into_iter().for_each(each),
        _ => {
            // From the first point to all sides that do not have it.
            for side in sides.iter().filter(|side| !side.contains(&0)) {
                (2..side.len()).for_each(|i| each([0, side[0], side[i - 1], side[i]]));
            }
        }
    }
}
