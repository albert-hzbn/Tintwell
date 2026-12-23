//! What a file of a simulation has: points, cells between them, and numbers on both.

use space::{Vec3, vec3};

use crate::data::{Array, Result};

#[derive(Clone, Debug)]
pub enum Points {
    List(Vec<Vec3>),
    /// All combinations of these places along x, y and z.
    Axes([Vec<f32>; 3]),
}

#[derive(Clone, Debug)]
pub enum Cells {
    /// Any cells. The points of cell `i` are in `connect` from `offsets[i]` to `offsets[i + 1]`.
    List {
        connect: Vec<u32>,
        offsets: Vec<u32>,
        kinds: Vec<u8>,
        /// The sides of those cells that have any shape.
        sides: std::collections::HashMap<u32, Vec<Vec<u32>>>,
    },
    /// The points are in rows, and the cells between them. Counts the points along each axis.
    Grid([usize; 3]),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    /// On cells, and not on points.
    pub is_cells: bool,
    /// How many numbers there are for each.
    pub width: usize,
    pub array: Array,
}

#[derive(Clone, Debug)]
pub struct Mesh {
    pub points: Points,
    pub cells: Cells,
    pub fields: Vec<Field>,
    /// Cells that are only there because their neighbors are in another file.
    pub hidden: Vec<bool>,
}

/// The time of a file and its parts.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub parts: Vec<Mesh>,
    pub time: Option<f64>,
    /// What is subtracted from all places, since large ones lose their last digits.
    pub origin: Option<[f64; 3]>,
}

impl Points {
    pub fn count(&self) -> usize {
        match self {
            Points::List(all) => all.len(),
            Points::Axes(axes) => axes.iter().map(Vec::len).product(),
        }
    }

    #[inline]
    pub fn at(&self, index: usize) -> Vec3 {
        match self {
            Points::List(all) => all[index],
            Points::Axes([x, y, z]) => {
                let row = index / x.len();
                vec3(x[index % x.len()], y[row % y.len()], z[row / y.len()])
            }
        }
    }
}

impl Model {
    /// Points from numbers, three for each.
    pub fn places(&mut self, array: &Array) -> Result<Points> {
        let mut all = Vec::with_capacity((array.count / 3).min(1 << 24));
        let mut place = [0.; 3];
        let mut count = 0;
        let origin = &mut self.origin;
        array.each(|value| {
            place[count] = value;
            count += 1;
            if count == 3 {
                count = 0;
                let origin = origin.get_or_insert(place.map(|v| if v.is_finite() { v } else { 0. }));
                let at = std::array::from_fn(|i| (place[i] - origin[i]) as f32);
                all.push(Vec3::from_array(at));
            }
        })?;
        Ok(Points::List(all))
    }

    pub fn axes(&mut self, axes: [Vec<f64>; 3]) -> Points {
        let first = std::array::from_fn(|i| axes[i].first().copied().unwrap_or(0.));
        let origin = *self.origin.get_or_insert(first);
        let mut index = 0;
        Points::Axes(axes.map(|axis| {
            index += 1;
            axis.into_iter().map(|v| (v - origin[index - 1]) as f32).collect()
        }))
    }
}

impl Mesh {
    /// Checks everything once, so that drawing does not have to.
    pub fn new(points: Points, cells: Cells, mut fields: Vec<Field>) -> Result<Mesh> {
        let count = points.count();
        match &cells {
            Cells::Grid(size) => {
                if size.iter().product::<usize>() != count || size.contains(&0) {
                    return Err("the grid has another size than its points".into());
                }
            }
            Cells::List { connect, offsets, kinds, sides } => {
                let is_fine = offsets.len() == kinds.len() + 1
                    && offsets.first() == Some(&0)
                    && offsets.is_sorted()
                    && offsets.last().is_some_and(|last| *last as usize <= connect.len())
                    && connect
                        .iter()
                        .chain(sides.values().flatten().flatten())
                        .all(|p| (*p as usize) < count);
                if !is_fine {
                    return Err("its cells use points that are not there".into());
                }
            }
        }
        let mut mesh = Mesh { points, cells, fields: vec![], hidden: vec![] };
        let cell_count = mesh.cell_count();
        fields.retain(|field| {
            let wanted = if field.is_cells { cell_count } else { count };
            field.width > 0 && field.array.count == wanted * field.width && wanted > 0
        });
        let ghosts =
            |field: &&Field| field.is_cells && field.width == 1 && field.name.starts_with("vtkGhost");
        if let Some(ghosts) = fields.iter().find(ghosts) {
            // 1 is a cell of another part, 32 one that is hidden. Older files count levels instead.
            mesh.hidden = ghosts.array.floats()?.iter().map(|flags| *flags as u32 & 33 != 0).collect();
        }
        fields.retain(|field| !field.name.starts_with("vtkGhost"));
        mesh.fields = fields;
        Ok(mesh)
    }

    pub fn cell_count(&self) -> usize {
        match &self.cells {
            Cells::List { kinds, .. } => kinds.len(),
            Cells::Grid(size) => size.iter().map(|count| (count - 1).max(1)).product(),
        }
    }

    pub fn is_hidden(&self, cell: usize) -> bool {
        self.hidden.get(cell).copied().unwrap_or(false)
    }
}
