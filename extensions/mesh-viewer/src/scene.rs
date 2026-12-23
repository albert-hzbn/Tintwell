//! What of a mesh is drawn: which numbers give its colors, in which style, and how far its points are moved.

mod drawing;
mod shape;

use space::{Scene, Vec3};

use crate::{
    data::Result,
    mesh::{Field, Mesh, Model, Points},
};

pub use drawing::draw;

/// Which number of a field gives the color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Only,
    Length,
    /// The stress that counts for whether a metal starts to flow.
    Mises,
    One(usize),
}

/// A field by its name, since each step has it at another place.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: String,
    pub is_cells: bool,
    pub width: usize,
    pub part: Part,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Surface,
    Edges,
    Wires,
    /// Across x, y or z.
    Slice(usize),
    Contour,
    Arrows,
}

#[derive(Clone, Debug)]
pub struct Wish {
    pub color: Option<Shown>,
    pub style: Style,
    pub palette: usize,
    /// A field on points that says how far each has moved.
    pub moved_by: Option<String>,
    /// From 0 to 1.
    pub slider: f32,
    /// The lowest and highest number for the colors, if not those of this step.
    pub range: Option<(f32, f32)>,
}

pub struct Drawn {
    pub scene: Scene,
    pub range: Option<(f32, f32)>,
    /// What the slider does, and where it is.
    pub slider: Option<String>,
    pub note: Option<String>,
}

impl Shown {
    pub fn label(&self) -> String {
        const TWICE: [&str; 9] = ["XX", "XY", "XZ", "YX", "YY", "YZ", "ZX", "ZY", "ZZ"];
        const SIX: [&str; 6] = ["XX", "YY", "ZZ", "XY", "YZ", "XZ"];
        let name = if self.name.is_empty() { "?" } else { &self.name };
        match (self.part, self.width) {
            (Part::Only, _) => name.to_owned(),
            (Part::Length, _) => format!("{name}, length"),
            (Part::Mises, _) => format!("{name}, von Mises"),
            (Part::One(i), 2 | 3) => format!("{name} {}", ["X", "Y", "Z"][i]),
            (Part::One(i), 6) => format!("{name} {}", SIX[i]),
            (Part::One(i), 9) => format!("{name} {}", TWICE[i]),
            (Part::One(i), _) => format!("{name} {}", i + 1),
        }
    }

    fn of(&self, numbers: &[f32]) -> f32 {
        match (self.part, numbers) {
            (Part::Only, all) => all[0],
            (Part::One(i), all) => all[i],
            (Part::Length, all) => all.iter().map(|v| v * v).sum::<f32>().sqrt(),
            (Part::Mises, &[xx, yy, zz, xy, yz, xz] | &[xx, xy, xz, _, yy, yz, _, _, zz]) => {
                let pull = (xx - yy).powi(2) + (yy - zz).powi(2) + (zz - xx).powi(2);
                (pull / 2. + 3. * (xy * xy + yz * yz + xz * xz)).sqrt()
            }
            (Part::Mises, _) => f32::NAN,
        }
    }

    fn find<'a>(&self, mesh: &'a Mesh) -> Option<&'a Field> {
        let same = |f: &&Field| f.name == self.name && f.is_cells == self.is_cells && f.width == self.width;
        mesh.fields.iter().find(same)
    }

    fn values(&self, mesh: &Mesh) -> Result<Option<Vec<f32>>> {
        let Some(field) = self.find(mesh) else { return Ok(None) };
        let all = field.array.floats()?;
        Ok(Some(match self.width {
            1 => all,
            width => all.chunks_exact(width).map(|numbers| self.of(numbers)).collect(),
        }))
    }
}

/// Everything that can give a color.
pub fn colors(model: &Model) -> Vec<Shown> {
    const MOST: usize = 80;
    let mut all: Vec<Shown> = vec![];
    for field in model.parts.iter().flat_map(|mesh| &mesh.fields) {
        let shown =
            |part| Shown { name: field.name.clone(), is_cells: field.is_cells, width: field.width, part };
        if all.contains(&shown(Part::Only)) || all.contains(&shown(Part::One(0))) {
            continue;
        }
        let first = match field.width {
            1 => Part::Only,
            2 | 3 => Part::Length,
            6 | 9 => Part::Mises,
            _ => Part::One(0),
        };
        all.push(shown(first));
        let start = if first == Part::One(0) { 1 } else { 0 };
        if field.width > 1 {
            all.extend((start..field.width.min(9)).map(|i| shown(Part::One(i))));
        }
    }
    // Those on points can do more.
    all.sort_by_key(|color| color.is_cells);
    all.truncate(MOST);
    all
}

/// Fields that can move the points, and those that can be drawn as arrows.
pub fn directions(model: &Model) -> Vec<&Field> {
    let mut all: Vec<&Field> = vec![];
    for field in model.parts.iter().flat_map(|mesh| &mesh.fields).filter(|field| field.width == 3) {
        if !all.iter().any(|other| other.name == field.name && other.is_cells == field.is_cells) {
            all.push(field);
        }
    }
    all
}

fn range_of(values: &[f32], range: &mut (f32, f32)) {
    for value in values.iter().filter(|value| value.is_finite()) {
        *range = (range.0.min(*value), range.1.max(*value));
    }
}

/// The lowest and highest number of a field.
pub fn range(model: &Model, color: &Shown) -> Result<Option<(f32, f32)>> {
    let mut range = (f32::INFINITY, f32::NEG_INFINITY);
    for mesh in &model.parts {
        range_of(&color.values(mesh)?.unwrap_or_default(), &mut range);
    }
    Ok(Some(range).filter(|(low, high)| low <= high))
}

/// The corners of the box around everything.
pub fn bounds(model: &Model) -> (Vec3, Vec3) {
    let mut all = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let mut add = |place: Vec3| {
        if place.is_finite() {
            all = (all.0.min(place), all.1.max(place));
        }
    };
    for mesh in &model.parts {
        match &mesh.points {
            Points::List(places) => places.iter().for_each(|place| add(*place)),
            Points::Axes(axes) => {
                for end in [f32::min as fn(f32, f32) -> f32, f32::max] {
                    add(Vec3::from_array(std::array::from_fn(|i| {
                        axes[i].iter().copied().reduce(end).unwrap_or(0.)
                    })));
                }
            }
        }
    }
    if all.0.x > all.1.x { (Vec3::ZERO, Vec3::ZERO) } else { all }
}
