//! The triangles of one part of a mesh, and what gives their colors.

use std::collections::HashMap;

use space::{Color, Line, Palette, Surface, Vec3};

use crate::{
    mesh::Mesh,
    skin::{Cut, Skin, smooth},
};

/// The color of what has no number.
pub(super) const PLAIN: Color = [150, 156, 168];

pub(super) struct Painter {
    pub(super) palette: Palette,
    pub(super) range: Option<(f32, f32)>,
}

impl Painter {
    /// The place on the palette.
    fn part(&self, value: f32) -> f32 {
        match self.range {
            Some((low, high)) if high > low => (value - low) / (high - low),
            _ => value * 0. + 0.5,
        }
    }

    pub(super) fn color(&self, value: Option<f32>) -> Color {
        match value.map(|value| self.part(value)) {
            Some(part) if part.is_finite() => self.palette[(part.clamp(0., 1.) * 255.) as usize],
            _ => PLAIN,
        }
    }
}

/// One mesh of the model, with the numbers for its colors and how far its points are moved.
pub(super) struct Part<'a> {
    pub(super) mesh: &'a Mesh,
    pub(super) skin: &'a Skin,
    pub(super) painter: &'a Painter,
    pub(super) values: Option<&'a [f32]>,
    /// Whether the values belong to cells and not to points.
    pub(super) is_cells: bool,
    pub(super) moves: Option<&'a [f32]>,
    pub(super) times: f32,
}

impl Part<'_> {
    /// Where a point is, after it was moved.
    pub(super) fn at(&self, point: u32) -> Vec3 {
        let point = point as usize;
        let place = self.mesh.points.at(point);
        match self.moves.and_then(|moves| moves.get(point * 3..point * 3 + 3)) {
            Some(more) => place + Vec3::from_slice(more) * self.times,
            None => place,
        }
    }

    fn on_cell(&self, cell: u32) -> Option<f32> {
        self.values.filter(|_| self.is_cells)?.get(cell as usize).copied()
    }

    fn on_point(&self, point: u32) -> Option<f32> {
        self.values.filter(|_| !self.is_cells)?.get(point as usize).copied()
    }

    pub(super) fn color(&self, point: u32, cell: u32) -> Color {
        self.painter.color(self.on_point(point).or(self.on_cell(cell)))
    }

    /// The place on the palette, which is not a number if there is none.
    fn paint(&self, value: Option<f32>) -> f32 {
        value.map_or(f32::NAN, |value| self.painter.part(value))
    }
}

/// Triangles between places.
#[derive(Default)]
pub(super) struct Shape {
    places: Vec<Vec3>,
    /// The place on the palette for each of them.
    paints: Vec<f32>,
    triangles: Vec<[u32; 3]>,
    /// The cell that each triangle belongs to.
    cells: Vec<u32>,
}

impl Shape {
    /// The outside of a part.
    pub(super) fn skin(part: &Part) -> Shape {
        let (mesh, skin) = (part.mesh, part.skin);
        let mut shape = Shape::default();
        // A table is faster, unless it would be nearly empty.
        let is_dense = skin.points.len() * 8 > mesh.points.count();
        let mut table = if is_dense { vec![u32::MAX; mesh.points.count()] } else { vec![] };
        let mut sparse = HashMap::new();
        for (points, cell) in skin.faces() {
            let mut place = |point: u32| {
                let found = match is_dense {
                    true => &mut table[point as usize],
                    false => sparse.entry(point).or_insert(u32::MAX),
                };
                if *found == u32::MAX {
                    *found = shape.places.len() as u32;
                    shape.places.push(part.at(point));
                    shape.paints.push(part.paint(part.on_point(point)));
                }
                *found
            };
            let first = place(points[0]);
            let mut before = place(points[1]);
            for point in &points[2..] {
                let next = place(*point);
                shape.triangles.push([first, before, next]);
                shape.cells.push(cell);
                before = next;
            }
        }
        shape
    }

    /// A cut through a part. Its lines go to `lines`, in this color or in that of their numbers.
    pub(super) fn cut(part: &Part, cut: Cut, color: Option<Color>, lines: &mut Vec<Line>) -> Shape {
        let mix =
            |(a, b, far): (u32, u32, f32)| Some(part.on_point(a)? * (1. - far) + part.on_point(b)? * far);
        let place = |(a, b, far): (u32, u32, f32)| part.at(a).lerp(part.at(b), far);
        for [from, to] in &cut.lines {
            let (from, to) = (cut.places[*from as usize], cut.places[*to as usize]);
            let color = color.unwrap_or_else(|| part.painter.color(mix(from)));
            lines.push(Line { from: place(from), to: place(to), color, width: 1.8 });
        }
        Shape {
            places: cut.places.iter().map(|p| place(*p)).collect(),
            paints: cut.places.iter().map(|p| part.paint(mix(*p))).collect(),
            triangles: cut.triangles,
            cells: cut.triangle_cells,
        }
    }

    /// Adds it to a surface, and returns the paint for its triangles or points.
    pub(super) fn join(mut self, part: &Part, surface: &mut Surface) -> Vec<f32> {
        let mut copies: Vec<u32> = vec![];
        let normals = smooth(&mut self.places, &mut self.triangles, |from| copies.push(from));
        copies.into_iter().for_each(|from| self.paints.push(self.paints[from as usize]));
        let base = surface.points.len() as u32;
        surface.points.append(&mut self.places);
        surface.normals.extend(normals);
        surface.triangles.extend(self.triangles.iter().map(|three| three.map(|i| i + base)));
        match part.is_cells {
            true => self.cells.iter().map(|cell| part.paint(part.on_cell(*cell))).collect(),
            false => self.paints,
        }
    }
}
