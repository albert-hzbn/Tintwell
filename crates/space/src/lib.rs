//! Draws things in space for extensions: balls and sticks, and surfaces with colors for numbers. It needs
//! no graphics card, only the processor, and uses all of its cores.

mod draw;
mod palette;

pub use draw::draw;
pub use glam::{Mat3, Quat, Vec3, vec3};
pub use palette::{PALETTES, Palette, palette};

pub type Color = [u8; 3];

#[derive(Clone, Copy, Debug)]
pub struct Ball {
    pub at: Vec3,
    pub radius: f32,
    pub color: Color,
}

/// A round bar, with one color up to its middle and another from there.
#[derive(Clone, Copy, Debug)]
pub struct Stick {
    pub from: Vec3,
    pub to: Vec3,
    pub radius: f32,
    pub colors: [Color; 2],
}

/// A line that is as thin at any size.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub from: Vec3,
    pub to: Vec3,
    pub color: Color,
    /// In parts of the usual width.
    pub width: f32,
}

/// Triangles between points.
#[derive(Clone, Debug, Default)]
pub struct Surface {
    pub points: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// Which way the surface looks at each point, for a smooth one. Empty for a flat look.
    pub normals: Vec<Vec3>,
    pub paint: Paint,
}

#[derive(Clone, Debug, Default)]
pub enum Paint {
    #[default]
    Plain,
    /// A place from 0 to 1 on the palette for each point. Not a number where there is none.
    Points(Vec<f32>),
    /// The same for each triangle.
    Triangles(Vec<f32>),
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub balls: Vec<Ball>,
    pub sticks: Vec<Stick>,
    pub lines: Vec<Line>,
    pub surface: Surface,
    /// For the surface.
    pub palette: Palette,
    /// What is in the middle of the picture, and how far everything is from there at most.
    pub center: Vec3,
    pub reach: f32,
    /// How it is turned at first. x points right, y up and z at the user.
    pub turn: Quat,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            balls: vec![],
            sticks: vec![],
            lines: vec![],
            surface: Surface::default(),
            palette: palette(0),
            center: Vec3::ZERO,
            reach: 1.,
            turn: Quat::IDENTITY,
        }
    }
}

impl Scene {
    /// The usual look at things that have an upper side, which is where z points: a little from above and
    /// from the right.
    pub fn from_above() -> Quat {
        Quat::from_rotation_x((-68f32).to_radians()) * Quat::from_rotation_z((-28f32).to_radians())
    }

    /// Puts all of these points into the picture.
    pub fn fit(&mut self, points: impl Iterator<Item = Vec3> + Clone, margin: f32) {
        let none = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let points = points.filter(|p| p.is_finite());
        let (low, high) = points.clone().fold(none, |(low, high), p| (low.min(p), high.max(p)));
        if low.x > high.x {
            return;
        }
        self.center = (low + high) / 2.;
        let reach = points.map(|p| p.distance_squared(self.center)).fold(0., f32::max).sqrt();
        self.reach = if reach + margin > 0. { reach + margin } else { 1. };
    }
}
