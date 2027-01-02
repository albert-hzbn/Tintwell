//! Pictures for how levels are filled, and for the physics.

use std::f64::consts::PI;

use extension::form::{Align, Drawing, Ink};

use super::{Plot, SECOND, Shown, still};
use crate::crystal::Crystal;

/// Close enough to the real one for a picture.
fn erfc(x: f64) -> f64 {
    let t = 1. / (1. + 0.3275911 * x.abs());
    let row = [0.254829592, -0.284496736, 1.421413741, -1.453152027, 1.061405429];
    let sum = row.iter().rev().fold(0., |sum, a| (sum + a) * t);
    let tail = sum * (-x * x).exp();
    if x < 0. { 2. - tail } else { tail }
}

/// The smearing of Marzari and Vanderbilt, which VASP does not number.
pub const COLD: i32 = 100;

/// How full a level is at an energy above the last filled one.
pub fn filling(way: i32, width: f64, energy: f64) -> f64 {
    let x = energy / width.max(1e-6);
    match way {
        -5 | -4 => (energy < 0.) as u8 as f64,
        -1 => 1. / (x.min(700.).exp() + 1.),
        0 => erfc(x) / 2.,
        COLD => {
            let x = -x - 0.5f64.sqrt();
            1. - erfc(x) / 2. + (-x * x).exp() / (2. * PI).sqrt()
        }
        // Methfessel and Paxton. More than the first order looks nearly the same.
        _ => erfc(x) / 2. - x * (-x * x).exp() / (2. * PI.sqrt()),
    }
}

pub fn levels(way: i32, width: f64) -> Shown {
    let plot = Plot { x: (-1., 1.), y: (-0.15, 1.2) };
    let mut picture = plot.axes("energy of the level, in eV", "how full it is");
    let value = |x: f64| filling(way, width, x);
    let curve = plot.curve(200, value);
    let mut area = vec![plot.at(-1., 0.)];
    area.extend(curve.iter().copied());
    area.push(plot.at(1., 0.));
    picture.area(area, Ink::Accent, 0.2);
    picture.dashes(plot.at(0., -0.1), plot.at(0., 1.15), Ink::Faint);
    picture.line(vec![plot.at(-1., 0.), plot.at(1., 0.)], Ink::Faint, 0.2);
    picture.line(curve, Ink::Accent, 0.8);
    for i in 0..19 {
        let x = -0.93 + i as f64 * 0.1033 + 0.02 * (i as f64 * 2.3).sin();
        let full = value(x);
        let part = (full - full.round()).abs();
        let color = if part > 0.02 { Ink::Careful } else { Ink::Text };
        picture.dot(plot.at(x, full), 1., color);
    }
    let caption = match way {
        -5 | -4 => {
            "Each level is full or empty. Between the k-points the energies are joined by straight lines."
        }
        _ => "Dots are levels. The orange ones are only partly full, or a bit more than full or empty.",
    };
    still(picture, caption)
}

/// The states of one spin, as a few peaks. `d` moves the second one.
pub(super) fn states(energy: f64, shift: f64) -> f64 {
    let peak = |at: f64, width: f64, height: f64| height * (-((energy - at) / width).powi(2)).exp();
    peak(-5., 1.2, 0.5) + peak(-1.2 + shift, 0.6, 1.) + peak(-0.2 + shift, 0.45, 0.8) + peak(3.5, 1.4, 0.35)
}

pub fn spins(on: bool) -> Shown {
    let plot = Plot { x: (-8., 6.), y: (-1.4, 1.4) };
    let mut picture = plot.axes("energy", "states");
    let shift = if on { 0.9 } else { 0. };
    for (sign, color, name) in [(1., Ink::Accent, "spin up"), (-1., SECOND, "spin down")] {
        let value = |x: f64| sign * states(x, -sign * shift);
        let mut area = vec![plot.at(-8., 0.)];
        area.extend((0..=100).map(|i| -8. + 0.08 * i as f64).map(|x| plot.at(x, value(x))));
        area.push(plot.at(0., 0.));
        picture.area(area, color, 0.4);
        picture.line(plot.curve(200, value), color, 0.6);
        picture.words([96., if sign > 0. { 9. } else { 43. }], name, color, Align::Right);
    }
    picture.dashes(plot.at(0., -1.3), plot.at(0., 1.3), Ink::Text);
    picture.line(vec![plot.at(-8., 0.), plot.at(6., 0.)], Ink::Faint, 0.3);
    let caption = match on {
        true => "An example: the two spins have different energies, so more are up than down: a magnet.",
        false => "An example: both spins are always the same, so nothing can be magnetic.",
    };
    still(picture, caption)
}

/// The moments at first, as arrows on the atoms in their order in the file.
pub fn moments(crystal: &Crystal, moments: &[f64]) -> Shown {
    const MOST: usize = 40;
    let names: Vec<&str> =
        crystal.kinds.iter().flat_map(|kind| std::iter::repeat_n(kind.symbol.as_str(), kind.count)).collect();
    let count = names.len().max(moments.len()).min(MOST);
    let columns = (count as f64 * 1.8).sqrt().ceil().max(1.) as usize;
    let rows = count.div_ceil(columns).max(1);
    let (wide, high) = (92. / columns as f32, 52. / rows as f32);
    let most = moments.iter().fold(1., |most: f64, m| most.max(m.abs()));
    let mut picture = Drawing::default();
    for index in 0..count {
        let at = [4. + wide * ((index % columns) as f32 + 0.5), 2. + high * ((index / columns) as f32 + 0.5)];
        let radius = (wide.min(high) * 0.16).min(4.);
        let length = high.min(18.) * 0.46;
        match moments.get(index) {
            Some(moment) if names.get(index).is_some() => {
                picture.dot(at, radius, Ink::Faint);
                let reach = length * (moment / most) as f32;
                let color = if *moment > 0. { Ink::Accent } else { SECOND };
                picture.arrow([at[0], at[1] + reach], [at[0], at[1] - reach], color, (radius * 0.3).max(0.4));
            }
            _ => {
                picture.dot(at, radius, Ink::Bad);
            }
        }
        let name = names.get(index).copied().unwrap_or("?");
        picture.words([at[0] + radius + 0.6, at[1] + radius], name, Ink::Text, Align::Left);
    }
    let total: f64 = moments.iter().sum();
    let more = if names.len() > count { format!(" The first {count} atoms.") } else { String::new() };
    still(picture, format!("Each arrow is an atom's moment at the start. Together {total:.1} μB.{more}"))
}

/// The gap of silicon with each functional, as is known from many calculations.
pub fn functional(chosen: &str) -> Shown {
    let mut picture = Drawing::default();
    let rows = [
        ("pbe", "PBE", 0.6),
        ("pbesol", "PBEsol", 0.5),
        ("r2scan", "r²SCAN", 0.8),
        ("mbj", "mBJ", 1.15),
        ("hse", "HSE06", 1.15),
    ];
    let place = |gap: f64| (24. + gap * 46.) as f32;
    for (index, (id, name, gap)) in rows.into_iter().enumerate() {
        let y = 6. + index as f32 * 9.;
        let color = if id == chosen { Ink::Accent } else { Ink::Faint };
        picture.words([22., y], name, color, Align::Right);
        let (right, low, high) = (place(gap), y - 3., y + 3.);
        picture.area(vec![[24., low], [right, low], [right, high], [24., high]], color, 0.8);
        picture.words([right + 1.5, y], format!("{gap} eV"), color, Align::Left);
    }
    let x = place(1.17);
    picture.dashes([x, 2.], [x, 47.], Ink::Good);
    picture.words([x, 51.], "measured: 1.17 eV", Ink::Good, Align::Right);
    still(picture, "The band gap of silicon, about as each functional gives it.")
}

/// The energy of two layers at a distance, with and without the forces between them.
pub fn layers(on: bool) -> Shown {
    let plot = Plot { x: (2.85, 7.), y: (-70., 85.) };
    let mut picture = plot.axes("distance of two layers, in Å", "energy");
    let push = |x: f64| 1600. * (-(x - 2.) * 3.6).exp();
    let pull = |x: f64| if on { -9000. / (x.powi(4) + 40.) } else { 0. };
    let value = |x: f64| push(x) + pull(x);
    picture.line(vec![plot.at(2.85, 0.), plot.at(7., 0.)], Ink::Faint, 0.2);
    picture.line(plot.curve(120, value), Ink::Accent, 0.8);
    let best = (0..410).map(|i| 2.85 + i as f64 * 0.01).min_by(|a, b| value(*a).total_cmp(&value(*b)));
    let best = if on { best.unwrap_or(3.4) } else { 6.6 };
    picture.dot(plot.at(best, value(best)), 1.6, if on { Ink::Good } else { Ink::Careful });
    for (y, color) in [(9., Ink::Text), (9. + (best - 2.) as f32 * 2., Ink::Text)] {
        picture.line(vec![[66., y], [94., y]], color, 0.3);
        (0..6).for_each(|i| {
            picture.dot([67.5 + i as f32 * 5., y], 1.1, color);
        });
    }
    let caption = match on {
        true => "An example: layers attract each other, and rest where the energy is lowest.",
        false => "An example: without these forces nothing holds the layers together, and they drift apart.",
    };
    still(picture, caption)
}

pub fn hubbard(energy: f64) -> Shown {
    let plot = Plot { x: (-8., 8.), y: (0., 1.25) };
    let mut picture = plot.axes("energy, in eV", "states of the d or f shell");
    let half = energy / 2.;
    let peak = |x: f64, at: f64| (-((x - at) / 0.9).powi(2)).exp();
    let below = |x: f64| peak(x, -0.4 - half);
    let above = |x: f64| peak(x, 0.4 + half);
    for (value, color) in [(&below as &dyn Fn(f64) -> f64, Ink::Accent), (&above, SECOND)] {
        let curve = plot.curve(160, value);
        let mut area = curve.clone();
        area.extend([plot.at(8., 0.), plot.at(-8., 0.)]);
        picture.area(area, color, 0.3);
        picture.line(curve, color, 0.7);
    }
    picture.dashes(plot.at(0., 0.), plot.at(0., 1.2), Ink::Text);
    if energy > 1.5 {
        let y = plot.at(0., 1.1)[1];
        picture.arrow([50., y], plot.at(-0.4 - half, 1.1), Ink::Text, 0.4);
        picture.arrow([50., y], plot.at(0.4 + half, 1.1), Ink::Text, 0.4);
    }
    still(
        picture,
        match energy {
            0. => "An example without U: full and empty levels touch, as in a metal.".to_owned(),
            _ => format!("An example: U = {energy} eV moves full levels down and empty ones up."),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_filled_as_they_should() {
        for way in [-5, -1, 0, 1, COLD] {
            assert!((filling(way, 0.1, -2.) - 1.).abs() < 1e-6 && filling(way, 0.1, 2.).abs() < 1e-6);
        }
        assert!((filling(0, 0.2, 0.) - 0.5).abs() < 1e-6);
        // Methfessel and Paxton go below nothing.
        assert!(filling(1, 0.2, 0.2) < -0.01 && filling(0, 0.2, 0.2) > 0.);
    }
}
