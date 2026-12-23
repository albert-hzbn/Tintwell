//! Pictures of what the settings do. They are worked out with the values that are set, for small examples.

use std::f64::consts::{PI, TAU};

use extension::form::{Align, Drawing, Ink};
use glam::DVec3;

use crate::{
    crystal::Crystal,
    kpoints::Points,
    settings::{Setup, Task},
};

/// Pictures, how long each stays in milliseconds, and what is below them.
pub struct Shown {
    pub pictures: Vec<Drawing>,
    pub stays: u32,
    pub caption: String,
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

/// An orbital with a sharp part near each of two atoms, in a cell of 4 Å.
const LENGTH: f64 = 4.;
const BUMPS: [(f64, f64, f64); 4] = [(1.1, 0.2, 1.), (1.1, 0.5, -0.55), (2.9, 0.2, -1.), (2.9, 0.5, 0.55)];

fn orbital(x: f64) -> f64 {
    let near = |x: f64, middle: f64, width: f64| (-((x - middle) / width).powi(2) / 2.).exp();
    let cells = [-LENGTH, 0., LENGTH];
    BUMPS.iter().flat_map(|(m, w, h)| cells.map(|cell| h * near(x + cell, *m, *w))).sum()
}

/// The same from waves up to an energy in eV, and how many there are.
fn from_waves(energy: f64) -> (usize, impl Fn(f64) -> f64) {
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

pub fn grid(energy: f64, is_accurate: bool) -> Shown {
    let plot = Plot { x: (0., LENGTH), y: (-0.75, 0.75) };
    let times = if is_accurate { 2. } else { 1.5 };
    let count = (2. * times * (energy / 3.81).sqrt() * LENGTH / TAU).ceil().max(4.) as usize;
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

fn steps_until(limit: f64, speed: f64) -> usize {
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

/// What is in the Brillouin zone, turning around.
pub fn zone(crystal: &Crystal, points: &Points, axis: Option<usize>) -> Shown {
    const MOST: usize = 900;
    let edges = crystal.zone();
    let mut places: Vec<DVec3> =
        points.grid().into_iter().map(|part| crystal.in_zone(crystal.k(part))).collect();
    let total = places.len();
    // Every so many of a very fine grid.
    if total > MOST {
        places = places.into_iter().step_by(total.div_ceil(MOST)).collect();
    }
    let path = if matches!(points, Points::Lines { .. }) { crystal.path() } else { vec![] };
    let corners = edges.iter().flatten().map(|p| p.length());
    let size = 24. / corners.fold(1e-9, f64::max);
    let frames = (9000 / (places.len() + 60)).clamp(16, 60);
    let turned = |frame: usize| {
        let angle = TAU * frame as f64 / frames as f64;
        move |p: DVec3| {
            let (x, y) = (p.x * angle.cos() - p.y * angle.sin(), p.x * angle.sin() + p.y * angle.cos());
            let tilt: f64 = 0.35;
            let (up, near) = (p.z * tilt.cos() + y * tilt.sin(), p.z * tilt.sin() - y * tilt.cos());
            ([(50. + x * size) as f32, (28. - up * size) as f32], near)
        }
    };
    let draw = |frame: usize| {
        let place = turned(frame);
        let mut picture = Drawing::default();
        let mut edges: Vec<_> = edges.iter().map(|edge| edge.map(&place)).collect();
        edges.sort_by(|a, b| (a[0].1 + a[1].1).total_cmp(&(b[0].1 + b[1].1)));
        let (back, front): (Vec<_>, Vec<_>) = edges.into_iter().partition(|[a, b]| a.1 + b.1 < 0.);
        for [a, b] in back {
            picture.dashes(a.0, b.0, Ink::Faint);
        }
        let mut dots: Vec<_> = places.iter().map(|p| place(*p)).collect();
        dots.sort_by(|a, b| a.1.total_cmp(&b.1));
        let radius = (3.2 / (places.len().max(1) as f32).cbrt()).clamp(0.35, 1.2);
        for (at, near) in dots {
            let part = (near * size / 48. + 0.5) as f32;
            picture.dot(at, radius * (0.7 + 0.5 * part), Ink::Accent);
        }
        for row in &path {
            let row: Vec<_> = row.iter().map(|(name, part)| (*name, place(crystal.k(*part)).0)).collect();
            picture.line(row.iter().map(|(_, at)| *at).collect(), Ink::Accent, 0.9);
            for (name, at) in row {
                picture.dot(at, 0.9, SECOND);
                picture.words([at[0] + 1.3, at[1] - 1.6], name, Ink::Text, Align::Left);
            }
        }
        for [a, b] in front {
            picture.line(vec![a.0, b.0], Ink::Text, 0.4);
        }
        if let Some(axis) = axis {
            let to = place(crystal.reciprocal[axis] * (17. / size / crystal.reciprocal[axis].length())).0;
            picture.arrow([50., 28.], to, SECOND, 0.8);
        }
        rounded(picture)
    };
    let example = if crystal.is_example { " of silicon, as there is no POSCAR" } else { "" };
    let caption = match points {
        Points::Lines { count } => {
            format!("The Brillouin zone{example}, and the way through it with {count} points on each part.")
        }
        Points::Grid { .. } if places.len() < total => {
            format!("The Brillouin zone{example}. {} of its {total} k-points are drawn.", places.len())
        }
        Points::Grid { .. } => format!("The Brillouin zone{example} with its {total} k-points."),
        Points::Other => format!("The Brillouin zone{example}. The k-points in KPOINTS were chosen by hand."),
    };
    Shown { pictures: (0..frames).map(draw).collect(), stays: (7000 / frames) as u32, caption }
}

/// Shorter numbers, as many pictures get sent.
fn rounded(mut picture: Drawing) -> Drawing {
    use extension::form::Shape;
    let short = |v: &mut f32| *v = (*v * 100.).round() / 100.;
    for shape in &mut picture.0 {
        match shape {
            Shape::Line { points, .. } | Shape::Area { points, .. } => {
                points.iter_mut().flatten().for_each(short)
            }
            Shape::Dot { at, radius, .. } => {
                at.iter_mut().for_each(short);
                short(radius);
            }
            Shape::Words { at, .. } => at.iter_mut().for_each(short),
        }
    }
    picture
}

/// Close enough to the real one for a picture.
fn erfc(x: f64) -> f64 {
    let t = 1. / (1. + 0.3275911 * x.abs());
    let row = [0.254829592, -0.284496736, 1.421413741, -1.453152027, 1.061405429];
    let sum = row.iter().rev().fold(0., |sum, a| (sum + a) * t);
    let tail = sum * (-x * x).exp();
    if x < 0. { 2. - tail } else { tail }
}

/// How full a level is at an energy above the last filled one.
pub fn filling(way: i32, width: f64, energy: f64) -> f64 {
    let x = energy / width.max(1e-6);
    match way {
        -5 | -4 => (energy < 0.) as u8 as f64,
        -1 => 1. / (x.min(700.).exp() + 1.),
        0 => erfc(x) / 2.,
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
fn states(energy: f64, shift: f64) -> f64 {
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

/// The moments at first, as arrows on the atoms in the order of the POSCAR.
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
    let rows =
        [("pbe", "PBE", 0.6), ("pbesol", "PBEsol", 0.5), ("r2scan", "r²SCAN", 0.8), ("hse", "HSE06", 1.15)];
    let place = |gap: f64| (24. + gap * 50.) as f32;
    for (index, (id, name, gap)) in rows.into_iter().enumerate() {
        let y = 8. + index as f32 * 10.;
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

const COLUMNS: usize = 5;
const ROWS: usize = 3;

/// A small crystal, seen flat. `cell` makes a place in it from one in the resting crystal.
fn crystal(places: &[[f64; 2]], cell: impl Fn([f64; 2]) -> [f64; 2], forces: Option<&[[f64; 2]]>) -> Drawing {
    let mut picture = Drawing::default();
    let at = |p: [f64; 2]| {
        let [x, y] = cell(p);
        [(50. + x * 13.) as f32, (28. - y * 13.) as f32]
    };
    let (w, h) = (COLUMNS as f64 / 2., ROWS as f64 / 2.);
    let frame = vec![at([-w, -h]), at([w, -h]), at([w, h]), at([-w, h])];
    picture.area(frame.clone(), Ink::Accent, 0.06);
    picture.line(frame.iter().chain(&frame[..1]).copied().collect(), Ink::Faint, 0.4);
    for (index, place) in places.iter().enumerate() {
        picture.dot(at(*place), 2.6, if index % 2 == 0 { Ink::Accent } else { SECOND });
        if let Some(force) = forces.and_then(|forces| forces.get(index)) {
            let to = [place[0] + force[0], place[1] + force[1]];
            picture.arrow(at(*place), at(to), Ink::Text, 0.5);
        }
    }
    picture
}

/// Where the atoms rest.
fn resting() -> Vec<[f64; 2]> {
    let middle = |i: usize, count: usize| i as f64 - (count as f64 - 1.) / 2.;
    (0..COLUMNS * ROWS).map(|i| [middle(i % COLUMNS, COLUMNS), middle(i / COLUMNS, ROWS)]).collect()
}

/// A direction for each atom that looks random.
fn wild(index: usize) -> [f64; 2] {
    let angle = index as f64 * 2.399 + 0.7;
    [angle.cos(), angle.sin()].map(|v| v * (0.6 + 0.4 * (index as f64 * 1.7).sin()))
}

fn moved(by: impl Fn(usize) -> [f64; 2]) -> Vec<[f64; 2]> {
    let places = resting().into_iter().enumerate();
    places.map(|(i, [x, y])| [x + by(i)[0], y + by(i)[1]]).collect()
}

/// What ISIF lets change, going from a wrong structure to the best one.
pub fn freedom(way: i32) -> Shown {
    // The atoms, the shape of the cell, and its size.
    let (atoms, shape, size) = match way {
        3 => (true, true, true),
        4 => (true, true, false),
        5 => (false, true, false),
        6 => (false, true, true),
        7 => (false, false, true),
        8 => (true, false, true),
        _ => (true, false, false),
    };
    const FRAMES: usize = 40;
    let draw = |frame: usize| {
        let left = (-(frame as f64) / 7.).exp();
        let of = |free: bool| if free { left } else { 1. };
        let places = moved(|i| wild(i).map(|v| v * 0.28 * of(atoms)));
        let (lean, wide) = (0.22 * of(shape), 1. - 0.16 * of(size));
        crystal(&places, |[x, y]| [(x + lean * y) * wide, y * wide], None)
    };
    let word = |free: bool| if free { "change" } else { "stay" };
    let caption = format!(
        "The places of the atoms in the cell {}, its shape {}s, its size {}s.",
        word(atoms),
        word(shape),
        word(size)
    );
    Shown { pictures: (0..FRAMES).map(draw).collect(), stays: 90, caption }
}

pub fn task(setup: &Setup) -> Shown {
    match setup.task() {
        Task::Relax => freedom(2),
        Task::Cell => freedom(3),
        Task::Heat => heat(setup.number("TEBEG", 0.)),
        Task::Bands => bands(),
        Task::Dos => sampled_states(setup.number("NEDOS", 301.)),
        Task::Energy => {
            let mut picture = crystal(&resting(), |p| p, None);
            for [x, y] in resting() {
                let at = [(50. + x * 13.) as f32, (28. - y * 13.) as f32];
                for radius in [4., 5.2, 6.4] {
                    let circle = (0..24).map(|i| i as f32 / 24. * TAU as f32);
                    let circle = circle.map(|a| [at[0] + radius * a.cos(), at[1] + radius * a.sin()]);
                    picture.area(circle.collect(), Ink::Accent, 0.09);
                }
            }
            still(picture, "The atoms stay where they are. Only the electrons find their place.")
        }
    }
}

fn bands() -> Shown {
    let plot = Plot { x: (0., 3.), y: (-6., 6.) };
    let mut picture = plot.axes("way through the Brillouin zone", "energy");
    for (index, name) in ["Γ", "X", "M", "Γ"].into_iter().enumerate() {
        let x = plot.at(index as f64, 0.)[0];
        picture.dashes([x, 6.], [x, 47.], Ink::Faint);
        let (at, align) = if index == 3 { (x - 1., Align::Right) } else { (x + 1., Align::Left) };
        picture.words([at, 44.5], name, Ink::Text, align);
    }
    // Free electrons in a square lattice, with a gap.
    let place = |x: f64| match x {
        x if x < 1. => (x / 2., 0.),
        x if x < 2. => (0.5, (x - 1.) / 2.),
        x => ((3. - x) / 2., (3. - x) / 2.),
    };
    for (sign, shift, size) in [(-1., 1., 1.1), (-1., 1.4, 0.6), (1., 1., 0.9), (1., 1.9, 0.6)] {
        let value = |x: f64| {
            let (a, b) = place(x);
            sign * (shift + size * (2. - (TAU * a).cos() - (TAU * b).cos()))
        };
        let color = if sign < 0. { Ink::Accent } else { SECOND };
        picture.line(plot.curve(120, value), color, 0.7);
    }
    still(picture, "An example: the energies along lines between special places. The empty part is the gap.")
}

pub fn heat(temperature: f64) -> Shown {
    const FRAMES: usize = 48;
    // About a tenth of the distance of the atoms at 1000 K, as in many crystals.
    let size = 0.1 * (temperature.max(0.) / 1000.).sqrt();
    let draw = |frame: usize| {
        let time = TAU * frame as f64 / FRAMES as f64;
        let places = moved(|i| {
            let i = i as f64;
            let wave = |a: f64, b: f64| {
                ((2. * time + i * a).sin() + (3. * time + i * b).sin() + (5. * time + i * a * b).sin()) * 0.82
            };
            [size * wave(1.3, 2.1), size * wave(2.7, 0.9)]
        });
        crystal(&places, |p| p, None)
    };
    let caption =
        format!("About how far atoms move at {temperature:.0} K in a crystal that melts near 1500 K.");
    Shown { pictures: (0..FRAMES).map(draw).collect(), stays: 50, caption }
}

/// The energy where a ball rolls, and its slope.
fn hill(x: f64) -> (f64, f64) {
    (0.5 * x * x + 0.12 * x * x * x, x + 0.36 * x * x)
}

/// A ball that rolls down as the atoms do.
pub fn downhill(way: i32, size: f64, most: f64) -> Shown {
    let plot = Plot { x: (-2.2, 2.4), y: (-0.3, 5.2) };
    let mut x = 1.9;
    let mut speed: f64 = 0.;
    let mut places = vec![x];
    let mut guess = 1.6;
    for _ in 0..(most.clamp(0., 60.) as usize).min(if way == 0 { 60 } else { 24 }) {
        let slope = hill(x).1;
        match way {
            // It keeps its energy and swings.
            0 => {
                let step = size.min(8.) * 0.13;
                speed -= slope * step;
                x += speed * step;
            }
            // It learns how steep things get, after a first step of the given size.
            1 => {
                let next = x - (slope * size * 2.0 / guess).clamp(-3., 3.);
                let bend = (hill(next).1 - slope) / (next - x);
                if bend.is_finite() && bend > 0.2 {
                    guess = bend * size * 2.;
                }
                x = next;
            }
            // Friction stops it.
            3 => {
                let step = size.min(3.) * 0.8;
                speed = if speed * slope > 0. { 0. } else { speed * 0.75 } - slope * step;
                x += speed * step;
            }
            -1 => {}
            // A trial step, and then one to the lowest place on that line.
            _ => x -= (slope * 0.55).clamp(-1.2, 1.2),
        }
        x = x.clamp(-4., 4.);
        places.push(x);
        if way != 0 && hill(x).1.abs() < 0.015 {
            break;
        }
    }
    let draw = |count: usize| {
        let mut picture = plot.axes("place of an atom", "energy");
        picture.line(plot.curve(100, |x| hill(x).0), Ink::Faint, 0.7);
        let at = |x: f64| plot.at(x, hill(x).0);
        let first = count.saturating_sub(12);
        for pair in places[first..=count].windows(2) {
            picture.line(vec![at(pair[0]), at(pair[1])], Ink::Accent, 0.3);
        }
        places[first..count].iter().for_each(|x| {
            picture.dot(at(*x), 0.7, Ink::Accent);
        });
        let place = places[count];
        let is_low = hill(place).1.abs() < 0.1;
        picture.dot(at(place), 2., if is_low && way != 0 { Ink::Good } else { SECOND });
        picture.words([50., 9.], format!("step {count}"), Ink::Text, Align::Middle);
        picture
    };
    let slope = hill(places[places.len() - 1]).1.abs();
    let caption = match way {
        -1 => "The atoms do not move at all.".to_owned(),
        0 => "An example: with the energy of its heat, the atom swings and never stops.".to_owned(),
        _ if slope < 0.1 => {
            format!("An example: it is at the lowest place after {} steps.", places.len() - 1)
        }
        _ => format!("An example: it is not at the lowest place after {} steps.", places.len() - 1),
    };
    let mut pictures: Vec<_> = (0..places.len()).map(draw).collect();
    let stays = if way == 0 { 80 } else { 350 };
    // The end stays longer.
    let end = pictures.last().cloned();
    pictures.extend(end.into_iter().flat_map(|end| std::iter::repeat_n(end, if way == 0 { 0 } else { 4 })));
    Shown { pictures, stays, caption }
}

/// The forces on the atoms when it stops.
pub fn forces(limit: f64) -> Shown {
    let limit = limit.abs().clamp(1e-4, 1.);
    let force = |step: f64| 0.2 - step * 0.09 + 0.18 * (step * 1.3).sin() * (-step / 18.).exp();
    let power = limit.log10();
    let last = (0..200).find(|step| force(*step as f64) < power).unwrap_or(200);
    let draw = |step: usize| {
        let size = 10f64.powf(force(step as f64));
        // Arrows for small forces would be too short to see.
        let shown = (size.log10() + 3.5).max(0.) * 0.16;
        let places = moved(|i| wild(i).map(|v| -v * 0.1 * shown / 0.6));
        let arrows: Vec<_> = (0..places.len()).map(|i| wild(i).map(|v| v * shown)).collect();
        let color = if force(step as f64) < power { Ink::Good } else { Ink::Text };
        let mut picture = crystal(&places, |[x, y]| [x * 0.77, y * 0.8 + 0.35], Some(&arrows));
        let text = format!("force {size:.3}, wanted {limit} eV/Å");
        picture.words([50., 48.], text, color, Align::Middle);
        picture
    };
    let pictures = (0..=last.min(60)).map(draw).collect::<Vec<_>>();
    let end = pictures.last().cloned();
    let pictures =
        pictures.into_iter().chain(end.into_iter().flat_map(|e| std::iter::repeat_n(e, 10))).collect();
    let caption = format!(
        "An example: the forces are small enough after {last} steps. Arrows grow with the power of ten."
    );
    Shown { pictures, stays: 130, caption }
}

pub fn sampled_states(count: f64) -> Shown {
    let plot = Plot { x: (-8., 6.), y: (0., 1.5) };
    let count = count.clamp(10., 20_000.);
    // Real ones have sharp peaks. This is a tenth of the range that VASP covers.
    let value = |x: f64| {
        let sharp = |at: f64, height: f64| height * (-((x - at) / 0.05).powi(2)).exp();
        states(x, 0.) + sharp(-1.6, 0.45) + sharp(-0.9, 0.4) + sharp(-4.4, 0.6) + sharp(3.1, 0.5)
    };
    let mut picture = plot.axes("energy", "states");
    let here = (count / 10.).round().max(2.) as usize;
    picture.line(plot.curve(900, value), Ink::Faint, 0.8);
    let curve = plot.curve(here.min(900), value);
    let mut area = curve.clone();
    area.extend([plot.at(6., 0.), plot.at(-8., 0.)]);
    picture.area(area, Ink::Accent, 0.2);
    picture.line(curve, Ink::Accent, 0.5);
    picture.dashes(plot.at(0., 0.), plot.at(0., 1.4), Ink::Text);
    still(picture, format!("An example with {here} points here. Gray: how it really is."))
}

pub fn shells(on: bool) -> Shown {
    let plot = Plot { x: (-8., 6.), y: (0., 1.4) };
    let mut picture = plot.axes("energy", "states");
    let peak = |x: f64, at: f64, width: f64, height: f64| height * (-((x - at) / width).powi(2)).exp();
    type Part<'a> = (&'a str, Ink, &'a dyn Fn(f64) -> f64);
    let parts: [Part; 3] = [
        ("s", THIRD, &|x| peak(x, -5.5, 1., 0.5) + peak(x, 3.8, 1.4, 0.2)),
        ("p", SECOND, &|x| peak(x, -3.5, 1.2, 0.55) + peak(x, 2.6, 1.2, 0.3)),
        ("d", Ink::Accent, &|x| peak(x, -1.1, 0.7, 1.)),
    ];
    if on {
        for (index, (name, color, value)) in parts.iter().enumerate() {
            let curve = plot.curve(160, value);
            let mut area = curve.clone();
            area.extend([plot.at(6., 0.), plot.at(-8., 0.)]);
            picture.area(area, *color, 0.35).line(curve, *color, 0.5);
            picture.words([96., 9. + index as f32 * 4.], *name, *color, Align::Right);
        }
    }
    picture.line(plot.curve(160, |x| parts.iter().map(|(.., value)| value(x)).sum()), Ink::Text, 0.6);
    let caption = match on {
        true => "An example: the states are also given for each atom and shell.",
        false => "An example: only the sum of all states is given.",
    };
    still(picture, caption)
}

/// How large the files get, in MB.
pub fn files(waves: f64, density: f64, chosen: usize, are_on: [bool; 2]) -> Shown {
    let mut picture = Drawing::default();
    let place = |size: f64| (24. + (size.max(0.01).log10() + 2.) * 9.) as f32;
    for (power, name) in [(-1., "0.1 MB"), (1., "10 MB"), (3., "1 GB"), (5., "100 GB")] {
        let x = place(10f64.powf(power));
        picture.dashes([x, 5.], [x, 44.], Ink::Faint);
        picture.words([x, 48.], name, Ink::Faint, Align::Middle);
    }
    for (index, (name, size)) in [("WAVECAR", waves), ("CHGCAR", density)].into_iter().enumerate() {
        let y = 15. + index as f32 * 18.;
        let color = if index == chosen { Ink::Accent } else { Ink::Faint };
        picture.words([22., y], name, color, Align::Right);
        let right = place(size).max(24.5);
        let bar = [[24., y - 4.], [right, y - 4.], [right, y + 4.], [24., y + 4.]];
        picture.area(bar.to_vec(), color, if are_on[index] { 0.8 } else { 0.15 });
        if !are_on[index] {
            picture.words([26., y], "not written", Ink::Text, Align::Left);
        }
    }
    still(picture, "About how large the files get for this structure. Each line is a hundred times more.")
}

/// Sixteen cores, and what each works on.
pub fn cores(points: f64, bands: f64) -> Shown {
    const COLORS: [Ink; 4] = [Ink::Accent, SECOND, THIRD, Ink::Careful];
    let mut picture = Drawing::default();
    let groups = (points.max(1.) as usize).min(16);
    let in_group = 16usize.div_ceil(groups);
    let shared = (bands.max(1.) as usize).min(in_group);
    for core in 0..16 {
        let (x, y) = (10. + (core % 8) as f32 * 10.4, 8. + (core / 8) as f32 * 19.);
        let (group, band) = (core / in_group, core % in_group / shared);
        let color = COLORS[group % 4];
        picture.area(vec![[x, y], [x + 9.4, y], [x + 9.4, y + 15.], [x, y + 15.]], color, 0.35);
        picture.words([x + 4.7, y + 5.], format!("k{}", group + 1), Ink::Text, Align::Middle);
        picture.words([x + 4.7, y + 10.], format!("b{}", band + 1), Ink::Text, Align::Middle);
    }
    let caption = match groups {
        1 => {
            format!("An example with 16 cores: all work on the same k-point (k1), {shared} on each band (b).")
        }
        _ => format!(
            "An example with 16 cores: {groups} groups for k-points (k), {shared} of each on a band (b)."
        ),
    };
    still(picture, caption)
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
    fn levels_are_filled_as_they_should() {
        for way in [-5, -1, 0, 1] {
            assert!((filling(way, 0.1, -2.) - 1.).abs() < 1e-6 && filling(way, 0.1, 2.).abs() < 1e-6);
        }
        assert!((filling(0, 0.2, 0.) - 0.5).abs() < 1e-6);
        // Methfessel and Paxton go below nothing.
        assert!(filling(1, 0.2, 0.2) < -0.01 && filling(0, 0.2, 0.2) > 0.);
    }

    #[test]
    fn smaller_limits_take_longer() {
        let steps = [-2., -4., -6., -8.].map(|limit| steps_until(limit, 0.34));
        assert!(steps.windows(2).all(|pair| pair[1] > pair[0]) && steps[3] < 60, "{steps:?}");
    }

    #[test]
    fn balls_roll_down_unless_the_step_is_bad() {
        let is_low = |way, size, most| downhill(way, size, most).caption.contains("is at the lowest");
        assert!(is_low(2, 0.5, 100.) && is_low(1, 0.5, 100.) && is_low(3, 0.5, 100.));
        assert!(!is_low(2, 0.5, 2.), "two steps are not enough");
        assert!(!is_low(3, 0.02, 100.), "tiny steps do not get there");
    }
}
