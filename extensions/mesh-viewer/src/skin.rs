//! What can be seen of a mesh: its outside, its edges, and cuts through it.

use std::{collections::HashMap, thread};

use space::Vec3;

use crate::{
    cells::{self, Shape, shape},
    mesh::{Cells, Mesh},
};

/// Flat pieces with the points around them, and lines and single points.
#[derive(Clone, Debug, Default)]
pub struct Skin {
    pub points: Vec<u32>,
    pub ends: Vec<u32>,
    /// The cell of each piece.
    pub cells: Vec<u32>,
    pub lines: Vec<([u32; 2], u32)>,
    pub dots: Vec<(u32, u32)>,
    /// Cells of a kind that is not known.
    pub unknown: usize,
}

/// The points of a cell, in a place for those that have to be worked out.
struct Cell<'a> {
    kind: u8,
    points: &'a [u32],
}

/// Calls for a part of the cells, without the hidden ones.
fn each_cell(mesh: &Mesh, range: std::ops::Range<usize>, mut each: impl FnMut(usize, Cell)) {
    let shown = range.filter(|cell| !mesh.is_hidden(*cell));
    match &mesh.cells {
        Cells::List { connect, offsets, kinds, .. } => shown.for_each(|cell| {
            let points = &connect[offsets[cell] as usize..offsets[cell + 1] as usize];
            each(cell, Cell { kind: kinds[cell], points });
        }),
        Cells::Grid(size) => {
            let count = size.map(|count| (count - 1).max(1));
            let steps = [1, size[0], size[0] * size[1]];
            let wide: Vec<usize> = (0..3).filter(|axis| size[*axis] > 1).map(|axis| steps[axis]).collect();
            shown.for_each(|cell| {
                let place = [cell % count[0], cell / count[0] % count[1], cell / count[0] / count[1]];
                let first = place[0] + place[1] * steps[1] + place[2] * steps[2];
                let mut points = [first as u32; 8];
                let (kind, used) = match wide[..] {
                    [] => (1, 1),
                    [a] => {
                        points[1] += a as u32;
                        (3, 2)
                    }
                    [a, b] => {
                        for (point, more) in points.iter_mut().zip([0, a, a + b, b]) {
                            *point += more as u32;
                        }
                        (9, 4)
                    }
                    _ => {
                        let [a, b, c] = steps;
                        let all = [0, a, a + b, b, c, a + c, a + b + c, b + c];
                        points.iter_mut().zip(all).for_each(|(point, more)| *point += more as u32);
                        (12, 8)
                    }
                };
                each(cell, Cell { kind, points: &points[..used] });
            });
        }
    }
}

impl Skin {
    fn face(&mut self, points: impl IntoIterator<Item = u32>, cell: usize) {
        let before = self.points.len();
        self.points.extend(points);
        if self.points.len() - before < 3 {
            return self.points.truncate(before);
        }
        self.ends.push(self.points.len() as u32);
        self.cells.push(cell as u32);
    }

    pub fn faces(&self) -> impl Iterator<Item = (&[u32], u32)> {
        self.ends.iter().enumerate().map(|(index, end)| {
            let start = if index == 0 { 0 } else { self.ends[index - 1] };
            (&self.points[start as usize..*end as usize], self.cells[index])
        })
    }

    pub fn is_flat(&self) -> bool {
        self.ends.is_empty()
    }

    pub fn new(mesh: &Mesh) -> Skin {
        let mut skin = Skin::default();
        if let Cells::Grid(size) = &mesh.cells
            && mesh.hidden.is_empty()
            && size.iter().all(|count| *count > 1)
        {
            skin.box_sides(*size);
            return skin;
        }
        // Sides that two cells share are inside. The points of a side in order tell it from the others.
        let mut sides: Vec<([u32; 4], u32, u8)> = vec![];
        each_cell(mesh, 0..mesh.cell_count(), |cell, Cell { kind, points }| {
            let has = |count: usize| points.len() >= count;
            let mut side = |points: &mut dyn Iterator<Item = u32>, index: usize| {
                let mut key = [u32::MAX; 3];
                let mut most = 0;
                for point in points {
                    most = most.max(point);
                    if let Some(at) = key.iter().position(|old| point < *old) {
                        key.copy_within(at..2, at + 1);
                        key[at] = point;
                    }
                }
                sides.push(([key[0], key[1], key[2], most], cell as u32, index as u8));
            };
            match shape(kind) {
                Shape::Vertices => skin.dots.extend(points.iter().map(|point| (*point, cell as u32))),
                Shape::Lines => {
                    let order = cells::line_order(kind, points);
                    skin.lines.extend(order.windows(2).map(|pair| ([pair[0], pair[1]], cell as u32)));
                }
                Shape::Face(order) if has(order.len()) => {
                    skin.face(order.iter().map(|i| points[*i as usize]), cell);
                }
                Shape::Polygon => skin.face(points.iter().copied(), cell),
                Shape::Strip => points.windows(3).for_each(|three| skin.face(three.iter().copied(), cell)),
                Shape::Solid(all, count) if has(count) => {
                    for (index, corners) in all.iter().enumerate() {
                        side(&mut corners.iter().map(|i| points[*i as usize]), index);
                    }
                }
                Shape::Polyhedron => {
                    let all = own_sides(mesh, cell);
                    all.iter().take(255).enumerate().for_each(|(i, s)| side(&mut s.iter().copied(), i));
                }
                _ => skin.unknown += 1,
            }
        });
        sides.sort_unstable();
        for group in sides.chunk_by(|a, b| a.0 == b.0) {
            let [(_, cell, index)] = group else { continue };
            let cell = *cell as usize;
            each_cell(mesh, cell..cell + 1, |_, Cell { kind, points }| match shape(kind) {
                Shape::Solid(all, _) => {
                    skin.face(all[*index as usize].iter().map(|i| points[*i as usize]), cell);
                }
                _ => skin.face(own_sides(mesh, cell)[*index as usize].iter().copied(), cell),
            });
        }
        // Particles often come without any cells.
        if mesh.cell_count() == 0 {
            skin.dots = (0..mesh.points.count() as u32).map(|point| (point, u32::MAX)).collect();
        }
        skin
    }

    /// The six sides of a full grid.
    fn box_sides(&mut self, size: [usize; 3]) {
        let steps = [1, size[0], size[0] * size[1]];
        let cells = size.map(|count| count - 1);
        let cell_steps = [1, cells[0], cells[0] * cells[1]];
        for axis in 0..3 {
            let (one, two) = ((axis + 1) % 3, (axis + 2) % 3);
            for end in [0, cells[axis]] {
                for i in 0..cells[one] {
                    for j in 0..cells[two] {
                        let first = end * steps[axis] + i * steps[one] + j * steps[two];
                        let corners = [0, steps[one], steps[one] + steps[two], steps[two]];
                        let cell = end.min(cells[axis] - 1) * cell_steps[axis]
                            + i * cell_steps[one]
                            + j * cell_steps[two];
                        let mut corners = corners.map(|more| (first + more) as u32);
                        if end == 0 {
                            corners.reverse();
                        }
                        self.face(corners, cell);
                    }
                }
            }
        }
    }

    /// Each edge once, with one of its cells.
    pub fn edges(&self) -> Vec<([u32; 2], u32)> {
        let mut all = Vec::with_capacity(self.points.len());
        for (points, cell) in self.faces() {
            for (index, from) in points.iter().enumerate() {
                let to = points[(index + 1) % points.len()];
                all.push(([*from.min(&to), *from.max(&to)], cell));
            }
        }
        all.sort_unstable();
        all.dedup_by_key(|(edge, _)| *edge);
        all
    }
}

fn own_sides(mesh: &Mesh, cell: usize) -> &[Vec<u32>] {
    match &mesh.cells {
        Cells::List { sides, .. } => sides.get(&(cell as u32)).map_or(&[], |all| all),
        Cells::Grid(_) => &[],
    }
}

/// Where something has a certain value: places between two points each, and what joins them.
#[derive(Clone, Debug, Default)]
pub struct Cut {
    /// Two points of the mesh, and how far it is from the first to the second.
    pub places: Vec<(u32, u32, f32)>,
    pub triangles: Vec<[u32; 3]>,
    pub triangle_cells: Vec<u32>,
    pub lines: Vec<[u32; 2]>,
}

/// Cuts all cells where `value` is `level`. Solid ones give triangles, and flat ones lines.
pub fn cut(mesh: &Mesh, value: &(impl Fn(u32) -> f32 + Sync), level: f32) -> Cut {
    let count = mesh.cell_count();
    let cores = thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    let each = count.div_ceil(cores).max(1000);
    let parts: Vec<Cut> = thread::scope(|scope| {
        let starts = (0..count).step_by(each);
        let work = |start: usize| move || cut_some(mesh, start..(start + each).min(count), value, level);
        let running: Vec<_> = starts.map(|start| scope.spawn(work(start))).collect();
        running.into_iter().filter_map(|part| part.join().ok()).collect()
    });
    let mut all = Cut::default();
    for part in parts {
        let base = all.places.len() as u32;
        all.places.extend(part.places);
        all.triangles.extend(part.triangles.iter().map(|three| three.map(|i| i + base)));
        all.triangle_cells.extend(part.triangle_cells);
        all.lines.extend(part.lines.iter().map(|two| two.map(|i| i + base)));
    }
    all
}

fn cut_some(mesh: &Mesh, range: std::ops::Range<usize>, value: &impl Fn(u32) -> f32, level: f32) -> Cut {
    let mut cut = Cut::default();
    let mut known: HashMap<(u32, u32), u32> = HashMap::new();
    let mut local: Vec<u8> = vec![];
    let mut ups: Vec<Vec3> = vec![];
    each_cell(mesh, range, |cell, Cell { kind, points }| {
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        for point in points {
            let value = value(*point);
            if value.is_nan() {
                return;
            }
            (low, high) = (low.min(value), high.max(value));
        }
        if !(low <= level && high > level) {
            return;
        }
        let Cut { places, triangles, triangle_cells, lines } = &mut cut;
        let mut between = |a: u32, b: u32| {
            let (a, b) = (a.min(b), a.max(b));
            *known.entry((a, b)).or_insert_with(|| {
                let (from, to) = (value(a), value(b));
                let part = if from == to { 0.5 } else { ((level - from) / (to - from)).clamp(0., 1.) };
                places.push((a, b, part));
                places.len() as u32 - 1
            })
        };
        let mut tetra = |corners: [u32; 4]| {
            let (above, below): (Vec<u32>, Vec<u32>) = corners.iter().partition(|p| value(**p) > level);
            // Where the value is larger, seen from where it is not.
            let middle = |points: &[u32]| {
                points.iter().map(|p| mesh.points.at(*p as usize)).sum::<Vec3>() / points.len().max(1) as f32
            };
            let up = middle(&above) - middle(&below);
            let mut add = |three: [u32; 3]| {
                if three[0] != three[1] && three[1] != three[2] && three[0] != three[2] {
                    triangles.push(three);
                    triangle_cells.push(cell as u32);
                    ups.push(up);
                }
            };
            match (&above[..], &below[..]) {
                ([one], [a, b, c]) | ([a, b, c], [one]) => {
                    add([between(*one, *a), between(*one, *b), between(*one, *c)]);
                }
                ([a, b], [c, d]) => {
                    let four = [between(*a, *c), between(*a, *d), between(*b, *d), between(*b, *c)];
                    add([four[0], four[1], four[2]]);
                    add([four[0], four[2], four[3]]);
                }
                _ => {}
            }
        };
        match shape(kind) {
            Shape::Solid(sides, count) if points.len() >= count => {
                cells::tetrahedra(kind, sides, |corners| tetra(corners.map(|i| points[i as usize])));
            }
            Shape::Polyhedron => {
                // From its first point to every side that does not have it.
                let first = points[0];
                for side in own_sides(mesh, cell).iter().filter(|side| !side.contains(&first)) {
                    (2..side.len()).for_each(|i| tetra([first, side[0], side[i - 1], side[i]]));
                }
            }
            flat @ (Shape::Face(_) | Shape::Polygon | Shape::Strip) => {
                local.clear();
                match flat {
                    Shape::Face(order) if points.len() >= order.len() => local.extend(order),
                    _ => local.extend(0..points.len().min(255) as u8),
                }
                for i in 2..local.len() {
                    let first = if flat == Shape::Strip { i - 2 } else { 0 };
                    let three = [local[first], local[i - 1], local[i]].map(|i| points[i as usize]);
                    let mut ends = vec![];
                    for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                        if (value(three[a]) > level) != (value(three[b]) > level) {
                            ends.push(between(three[a], three[b]));
                        }
                    }
                    if let [a, b] = ends[..] {
                        lines.push([a, b]);
                    }
                }
            }
            _ => {}
        }
    });
    // All look to the side where the value is larger.
    for (three, up) in cut.triangles.iter_mut().zip(ups) {
        let [a, b, c] = three.map(|place| {
            let (a, b, part) = cut.places[place as usize];
            mesh.points.at(a as usize).lerp(mesh.points.at(b as usize), part)
        });
        if (b - a).cross(c - a).dot(up) < 0. {
            three.swap(1, 2);
        }
    }
    cut
}

/// Which way a surface looks at each point, so that round things look round. Where it has an edge, the
/// point is doubled. Calls `copy` with the point that a new one is a copy of.
pub fn smooth(points: &mut Vec<Vec3>, triangles: &mut [[u32; 3]], mut copy: impl FnMut(u32)) -> Vec<Vec3> {
    const EDGE: f32 = 0.8;
    let flat = |points: &[Vec3], [a, b, c]: [u32; 3]| {
        let [a, b, c] = [a, b, c].map(|i| points[i as usize]);
        (b - a).cross(c - a)
    };
    let mut normals = vec![Vec3::ZERO; points.len()];
    for three in triangles.iter() {
        let normal = flat(points, *three);
        for corner in three {
            normals[*corner as usize] += normal;
        }
    }
    normals.iter_mut().for_each(|normal| *normal = normal.normalize_or_zero());
    let mut doubled: HashMap<(u32, [i32; 3]), u32> = HashMap::new();
    for three in triangles.iter_mut() {
        let normal = flat(points, *three).normalize_or_zero();
        if normal == Vec3::ZERO {
            continue;
        }
        for corner in three {
            // Also where neighbors go around the other way.
            if normals[*corner as usize].dot(normal) < EDGE {
                let side = (normal * 4.).round().as_ivec3().to_array();
                *corner = *doubled.entry((*corner, side)).or_insert_with(|| {
                    points.push(points[*corner as usize]);
                    normals.push(normal);
                    copy(*corner);
                    points.len() as u32 - 1
                });
            }
        }
    }
    normals
}

/// Gives the middle of the points of each cell.
pub fn each_middle(mesh: &Mesh, mut each: impl FnMut(usize, Vec3)) {
    each_cell(mesh, 0..mesh.cell_count(), |cell, Cell { points, .. }| {
        let sum: Vec3 = points.iter().map(|point| mesh.points.at(*point as usize)).sum();
        each(cell, sum / points.len().max(1) as f32);
    });
}
