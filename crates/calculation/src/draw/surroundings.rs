//! Pictures for light, vibrations, spin-orbit coupling, charges, and the empty space around a layer.

use std::f64::consts::TAU;

use extension::form::{Align, Drawing, Ink};

use super::{Plot, SECOND, Shown, motion, still};

/// Atoms that swing around their places, in one of many patterns.
pub fn vibrations() -> Shown {
    const FRAMES: usize = 32;
    let draw = |frame: usize| {
        let swing = (TAU * frame as f64 / FRAMES as f64).sin() * 0.24;
        let places = motion::moved(|i| [if i % 2 == 0 { swing } else { -swing }, 0.]);
        motion::crystal(&places, |p| p, None)
    };
    let caption = "An example: neighbors swing against each other. Each such pattern has its own frequency.";
    Shown { pictures: (0..FRAMES).map(draw).collect(), stays: 50, caption: caption.into() }
}

/// How much light is taken up at each energy. Lines are as wide as `width`, in eV.
pub fn light(width: f64) -> Shown {
    let plot = Plot { x: (0., 8.), y: (0., 1.35) };
    let mut picture = plot.axes("energy of the light, in eV", "how much is taken up");
    // What eyes can see, from red to violet.
    let colors = [[214, 60, 50], [230, 160, 40], [90, 170, 80], [60, 110, 210], [130, 80, 190]];
    for (index, color) in colors.into_iter().enumerate() {
        let (left, right) = (1.65 + index as f64 * 0.3, 1.95 + index as f64 * 0.3);
        let corners = [plot.at(left, 0.), plot.at(right, 0.), plot.at(right, 1.25), plot.at(left, 1.25)];
        picture.area(corners.to_vec(), Ink::Rgb(color), 0.22);
    }
    let width = width.clamp(0.01, 1.);
    let value = |x: f64| {
        let line = |at: f64, size: f64| {
            let wide = (width * 2.5).hypot(0.25);
            size * 0.25 / wide.sqrt() * 2. * (-((x - at) / wide).powi(2)).exp()
        };
        line(3.4, 0.8) + line(4.3, 1.) + line(5.3, 0.5) + line(6.2, 0.3)
    };
    let curve = plot.curve(200, value);
    let mut below = curve.clone();
    below.extend([plot.at(8., 0.), plot.at(0., 0.)]);
    picture.area(below, Ink::Accent, 0.25).line(curve, Ink::Accent, 0.7);
    still(picture, "An example: no light is taken up below the gap. Behind it, the colors that we can see.")
}

/// Bands near the middle of the zone, which split if spin and orbit feel each other.
pub fn orbit(on: bool) -> Shown {
    let plot = Plot { x: (-1., 1.), y: (-2.2, 2.4) };
    let mut picture = plot.axes("way through the Brillouin zone", "energy");
    let split = if on { 0.55 } else { 0. };
    picture.line(plot.curve(80, |x| 1. + 1.3 * x * x), SECOND, 0.8);
    for (shift, bend) in [(split * 0.6, 0.7), (split * 0.6, 1.3), (-split * 1.2, 1.)] {
        picture.line(plot.curve(80, |x| -0.3 + shift - bend * x * x), Ink::Accent, 0.8);
    }
    let caption = match on {
        true => "An example: levels that were the same split, and the gap gets smaller.",
        false => "An example: without it, some levels are the same.",
    };
    still(picture, caption)
}

/// Levels that are filled from below, with more or fewer electrons than the atoms bring.
pub fn charge(charge: f64) -> Shown {
    let mut picture = Drawing::default();
    let electrons = (8. - charge.round()).clamp(0., 14.) as usize;
    for level in 0..7 {
        let y = 47. - level as f32 * 6.5;
        picture.line(vec![[30., y], [70., y]], Ink::Faint, 0.5);
        for side in 0..2 {
            let index = level * 2 + side;
            let x = 42. + side as f32 * 16.;
            if index < electrons {
                let color = if index < 8 { Ink::Accent } else { SECOND };
                picture.dot([x, y], 2., color);
            } else if index < 8 {
                // Where one was taken away.
                picture.dot([x, y], 2., Ink::Bad).dot([x, y], 1.4, Ink::Faint);
            }
        }
    }
    let sign = if charge > 0. { "+" } else { "" };
    let caption = match electrons as i64 - 8 {
        0 => "An example: as many electrons as the atoms bring.".to_owned(),
        more if more > 0 => format!("An example: {more} more than the atoms bring. Charge {charge} e."),
        fewer => format!("An example: {} fewer than the atoms bring. Charge {sign}{charge} e.", -fewer),
    };
    still(picture, caption)
}

/// The potential across a layer with two different sides, which repeats above and below.
pub fn dipole(on: bool) -> Shown {
    let plot = Plot { x: (0., 1.), y: (-1.3, 1.) };
    let mut picture = plot.axes("place across the layer", "potential");
    let block = [plot.at(0.32, -1.2), plot.at(0.68, -1.2), plot.at(0.68, 0.95), plot.at(0.32, 0.95)];
    picture.area(block.to_vec(), Ink::Accent, 0.12);
    picture.words(plot.at(0.5, 0.85), "layer", Ink::Faint, Align::Middle);
    let inside = |x: f64| {
        let part = (x - 0.32) / 0.36;
        (part * TAU * 3.).cos() * 0.35 - 1.05 + (1. - (part * 2. - 1.).powi(8)) * 0.25
    };
    // Without the correction, the two ends have to meet, so the potential leans in the empty space.
    let (left, right) = (0.25, 0.65);
    let value = |x: f64| match x {
        x if (0.33..=0.67).contains(&x) => inside(x),
        x if on => {
            if x < 0.5 {
                left
            } else {
                right
            }
        }
        x => {
            let middle = (left + right) / 2.;
            if x < 0.5 {
                middle - (middle - left) * x / 0.33
            } else {
                right - (right - middle) * (x - 0.67) / 0.33
            }
        }
    };
    picture.line(plot.curve(300, value), Ink::Accent, 0.8);
    let caption = match on {
        true => "An example: the potential is flat on both sides, so the work function of each can be read.",
        false => {
            "An example: the copies of the layer pull on each other, so the potential leans on both sides."
        }
    };
    still(picture, caption)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn electrons_are_counted() {
        assert!(charge(1.).caption.contains("1 fewer") && charge(1.).caption.contains("+1 e"));
        assert!(charge(-2.).caption.contains("2 more") && charge(-2.).caption.contains("-2 e"));
        assert!(charge(0.).caption.contains("as many"));
        // Any number that is typed can be drawn.
        for value in [-1e9, 1e9, 0.3] {
            assert!(!charge(value).pictures.is_empty());
        }
    }
}
