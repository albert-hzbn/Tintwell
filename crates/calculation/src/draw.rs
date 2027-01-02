//! Pictures of what the settings do. They are worked out with the values that are set, for small examples.

mod electrons;
mod icons;
mod levels;
mod motion;
mod results;
mod surroundings;
mod zone;

pub use electrons::{cutoff, grid, projection, rounds, smooth, ways_to_the_electrons};
pub use icons::icon;
pub use levels::{COLD, functional, hubbard, layers, levels, moments, spins};
pub use motion::{downhill, forces, freedom, heat};
pub use results::{cores, files, sampled_states, shells, task};
pub use surroundings::{charge, dipole, light, orbit, vibrations};
pub use zone::zone;

use extension::form::{Align, Drawing, Ink};

/// Pictures, how long each stays in milliseconds, and what is below them.
pub struct Shown {
    pub pictures: Vec<Drawing>,
    pub stays: u32,
    pub caption: String,
}

impl Shown {
    /// Keeps the picture, but says something else below it.
    pub fn with(self, caption: impl Into<String>) -> Shown {
        Shown { caption: caption.into(), ..self }
    }
}

fn still(picture: Drawing, caption: impl Into<String>) -> Shown {
    Shown { pictures: vec![picture], stays: 0, caption: caption.into() }
}

const SECOND: Ink = Ink::Rgb([214, 104, 83]);
const THIRD: Ink = Ink::Rgb([122, 162, 82]);

/// Where the values of a diagram are in the picture.
struct Plot {
    x: (f64, f64),
    y: (f64, f64),
}

impl Plot {
    fn at(&self, x: f64, y: f64) -> [f32; 2] {
        let part = |v: f64, (low, high): (f64, f64)| ((v - low) / (high - low)).clamp(-0.05, 1.05);
        [(8. + 88. * part(x, self.x)) as f32, (47. - 41. * part(y, self.y)) as f32]
    }

    fn axes(&self, below: &str, beside: &str) -> Drawing {
        let mut picture = Drawing::default();
        picture.line(vec![[8., 4.], [8., 47.], [97., 47.]], Ink::Faint, 0.3);
        picture.words([97., 51.5], below, Ink::Faint, Align::Right);
        picture.words([10., 4.], beside, Ink::Faint, Align::Left);
        picture
    }

    fn curve(&self, count: usize, value: impl Fn(f64) -> f64) -> Vec<[f32; 2]> {
        let x = |i: usize| self.x.0 + (self.x.1 - self.x.0) * i as f64 / count as f64;
        (0..=count).map(|i| self.at(x(i), value(x(i)))).collect()
    }
}
