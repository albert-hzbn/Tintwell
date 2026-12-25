//! Pictures for how the electrons are worked out.

use std::f64::consts::TAU;

use extension::form::{Align, Drawing, Ink};

use super::{Plot, Shown, still};

/// An orbital with a sharp part near each of two atoms, in a cell of 4 Å.
const LENGTH: f64 = 4.;

const BUMPS: [(f64, f64, f64); 4] = [(1.1, 0.2, 1.), (1.1, 0.5, -0.55), (2.9, 0.2, -1.), (2.9, 0.5, 0.55)];

pub(super) fn orbital(x: f64) -> f64 {
    let near = |x: f64, middle: f64, width: f64| (-((x - middle) / width).powi(2) / 2.).exp();
    let cells = [-LENGTH, 0., LENGTH];
    BUMPS.iter().flat_map(|(m, w, h)| cells.map(|cell| h * near(x + cell, *m, *w))).sum()
}

/// The same from waves up to an energy in eV, and how many there are.
pub(super) fn from_waves(energy: f64) -> (usize, impl Fn(f64) -> f64) {
    // E = ħ²G²/2m, with ħ²/2m = 3.81 eV Å².
    let count = ((energy / 3.81).sqrt() * LENGTH / TAU) as usize;
    let value = move |x: f64| {
        let part = |(middle, width, height): &(f64, f64, f64)| {
            let size = height * width * TAU.sqrt() / LENGTH;
            let wave = |n: usize| {
                let g = TAU * n as f64 / LENGTH;
                2. * (-(g * width).powi(2) / 2.).exp() * (g * (x - middle)).cos()
            };
            size * (1. + (1..=count).map(wave).sum::<f64>())
        };
        BUMPS.iter().map(part).sum()
    };
    (count, value)
}

fn atoms_below(plot: &Plot, picture: &mut Drawing) {
    for x in [1.1, 2.9] {
        picture.dot([plot.at(x, 0.)[0], 47.], 1.6, Ink::Text);
    }
}

pub fn cutoff(energy: f64) -> Shown {
    let plot = Plot { x: (0., LENGTH), y: (-0.75, 0.75) };
    let (count, waves) = from_waves(energy);
    let mut picture = plot.axes("place", "orbital");
    let exact = plot.curve(200, orbital);
    let made = plot.curve(200, &waves);
    // What is wrong lies between the two.
    let between = exact.iter().chain(made.iter().rev()).copied().collect();
    picture.area(between, Ink::Bad, 0.35);
    picture.line(exact, Ink::Faint, 0.9).line(made, Ink::Accent, 0.6);
    atoms_below(&plot, &mut picture);
    let far = |i: usize| (orbital(i as f64 * 0.02) - waves(i as f64 * 0.02)).abs();
    let worst = (0..200).map(far).fold(0., f64::max) / 0.45 * 100.;
    picture.words([96., 8.], format!("up to {worst:.1} % wrong"), Ink::Text, Align::Right);
    let caption = format!(
        "Gray: an example orbital between two atoms. Colored: the same made of the {count} waves that \
         {energy:.0} eV allow in 4 Å. Red: the error."
    );
    still(picture, caption)
}

/// An orbital near an atom, and the smooth one that stands in for it.
pub fn smooth() -> Shown {
    const EDGE: f64 = 0.9;
    let plot = Plot { x: (0., 3.), y: (-0.7, 0.75) };
    let mut picture = plot.axes("distance from the atom, in Å", "orbital");
    let outside = |x: f64| 1.35 * x * (-x * 1.15).exp();
    let real = |x: f64| {
        let inside = (1. - x / EDGE).max(0.);
        outside(x) - 1.6 * inside.powi(2) * (x * 14.).sin()
    };
    let simple = |x: f64| {
        let inside = (1. - x / EDGE).max(0.);
        outside(x) * (1. - inside.powi(2) * 0.6)
    };
    picture.dashes(plot.at(EDGE, -0.65), plot.at(EDGE, 0.7), Ink::Faint);
    picture.line(plot.curve(240, real), Ink::Faint, 0.6).line(plot.curve(240, simple), Ink::Accent, 0.9);
    let caption = "An example. Gray: the real orbital. Colored: the smooth one, which is the same outside of \
                   the dashed line and needs far fewer waves.";
    still(picture, caption)
}

/// `reach` says how much shorter waves the grid can show than those of the orbitals. Two is exact.
pub fn grid(energy: f64, reach: f64) -> Shown {
    let plot = Plot { x: (0., LENGTH), y: (-0.75, 0.75) };
    let count = (2. * reach * (energy / 3.81).sqrt() * LENGTH / TAU).ceil().max(4.) as usize;
    let mut picture = plot.axes("place", "orbital on the grid");
    picture.line(plot.curve(200, orbital), Ink::Faint, 0.6);
    let points: Vec<_> = (0..=count)
        .map(|i| {
            let x = LENGTH * i as f64 / count as f64;
            plot.at(x, orbital(x))
        })
        .collect();
    for point in &points {
        picture.line(vec![[point[0], 47.], [point[0], 46.]], Ink::Faint, 0.3);
    }
    picture.line(points.clone(), Ink::Accent, 0.4);
    points.into_iter().for_each(|at| {
        picture.dot(at, 0.8, Ink::Accent);
    });
    atoms_below(&plot, &mut picture);
    still(picture, format!("Each dot is a point of the grid: {count} in 4 Å."))
}

/// How the error gets smaller from step to step, as powers of ten.
fn error_after(step: f64, speed: f64) -> f64 {
    // The first steps only get the orbitals ready.
    1.5 - (step - 3.).max(0.) * speed + 0.35 * (step * 2.1).sin() * (-step / 14.).exp()
}

pub(super) fn steps_until(limit: f64, speed: f64) -> usize {
    (1..1000).find(|step| (*step..step + 3).all(|s| error_after(s as f64, speed) < limit)).unwrap_or(1000)
}

/// The steps for the electrons, until the limit or the most steps are reached.
pub fn rounds(limit: f64, most: f64, speed: f64) -> Shown {
    let power = limit.abs().clamp(1e-12, 1.).log10();
    let needed = steps_until(power, speed);
    let end = (needed as f64 * 1.3).max(most.min(40.)).max(12.);
    let plot = Plot { x: (0., end), y: (power.min(-8.) - 0.5, 2.) };
    let mut picture = plot.axes("step", "change of the energy");
    for power in (plot.y.0.ceil() as i32..=0).filter(|p| p % 2 == 0) {
        let at = plot.at(0., power as f64);
        picture.words([96., at[1]], format!("1E{power}"), Ink::Faint, Align::Right);
    }
    let is_done = needed as f64 <= most;
    let last = (needed as f64).min(most) as usize;
    let done = if is_done { Ink::Good } else { Ink::Bad };
    let height = plot.at(0., power)[1];
    picture.area(vec![[8., height], [96., height], [96., 47.], [8., 47.]], Ink::Good, 0.15);
    picture.dashes([8., height], [96., height], Ink::Good);
    if most < end {
        let x = plot.at(most, 0.)[0];
        picture.dashes([x, 5.], [x, 47.], Ink::Careful);
        picture.words([x - 1., 9.], "most steps", Ink::Careful, Align::Right);
    }
    let points: Vec<_> = (1..=last).map(|s| plot.at(s as f64, error_after(s as f64, speed))).collect();
    picture.line(points.clone(), Ink::Accent, 0.5);
    points.iter().for_each(|at| {
        picture.dot(*at, 0.7, Ink::Accent);
    });
    points.last().into_iter().for_each(|at| {
        picture.dot(*at, 1.4, done);
    });
    let caption = match is_done {
        true => format!("An example: after {needed} steps the change is in the green part, and it is done."),
        false => format!("An example: it stops after {last} steps, before the change is small enough."),
    };
    still(picture, caption)
}

pub fn ways_to_the_electrons(chosen: &str) -> Shown {
    let plot = Plot { x: (0., 45.), y: (-7., 2.) };
    let mut picture = plot.axes("time", "change of the energy");
    let ways = [("Normal", 0.34, "n"), ("Fast", 0.5, "f"), ("All", 0.26, "a")];
    let is_other = !ways.iter().any(|(.., letter)| chosen.starts_with(letter));
    for (index, (name, speed, letter)) in ways.into_iter().enumerate() {
        let is_it = chosen.starts_with(letter);
        let color = if is_it { Ink::Accent } else { Ink::Faint };
        picture.line(plot.curve(90, |x| error_after(x, speed)), color, if is_it { 0.9 } else { 0.4 });
        // From the slowest to the fastest, as the curves are from the right.
        let time = steps_until(-6., speed);
        let row = 9. + [1, 2, 0][index] as f32 * 5.;
        picture.words([96., row], format!("{name}: about {time}"), color, Align::Right);
    }
    let more = if is_other { " The one that is set is not drawn." } else { "" };
    still(picture, format!("How it often goes, not worked out for this material.{more}"))
}

/// How the work grows with the atoms, for projectors in all of space and near the atoms only.
pub fn projection(atoms: usize, is_near: bool) -> Shown {
    let end = (atoms as f64 * 1.5).max(80.);
    let plot = Plot { x: (0., end), y: (0., end * end / 40.) };
    let mut picture = plot.axes("atoms", "work");
    let color = |on: bool| if on { Ink::Accent } else { Ink::Faint };
    // They cost the same at about 30 atoms.
    let (all, near) = (|x: f64| x * x / 40., |x: f64| x * 30. / 40.);
    picture.line(plot.curve(60, all), color(!is_near), 0.8);
    picture.line(plot.curve(60, near), color(is_near), 0.8);
    picture.words([plot.at(end * 0.8, 0.)[0], 9.], "everywhere", color(!is_near), Align::Right);
    let at = plot.at(end * 0.97, near(end * 0.97));
    picture.words([at[0], at[1] + 4.5], "near the atoms", color(is_near), Align::Right);
    let count = atoms as f64;
    picture.dot(plot.at(count, if is_near { near(count) } else { all(count) }), 1.6, Ink::Good);
    still(picture, format!("The dot is this structure with {atoms} atoms. The curves are rough."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_get_better_with_energy() {
        let error = |energy: f64| {
            let (_, value) = from_waves(energy);
            (0..100).map(|i| (value(i as f64 * 0.04) - orbital(i as f64 * 0.04)).abs()).fold(0., f64::max)
        };
        let errors = [150., 300., 500., 800., 3000.].map(error);
        assert!(errors.windows(2).all(|pair| pair[1] < pair[0] * 0.7), "{errors:?}");
        assert!(errors[4] < 1e-6, "{errors:?}");
    }

    #[test]
    fn smaller_limits_take_longer() {
        let steps = [-2., -4., -6., -8.].map(|limit| steps_until(limit, 0.34));
        assert!(steps.windows(2).all(|pair| pair[1] > pair[0]) && steps[3] < 60, "{steps:?}");
    }
}
