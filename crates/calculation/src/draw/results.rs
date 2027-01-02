//! Pictures for the tasks, and for what is written.

use std::f64::consts::TAU;

use extension::form::{Align, Drawing, Ink};

use super::{
    Plot, SECOND, Shown, THIRD,
    levels::states,
    motion::{crystal, freedom, heat, resting},
    still,
    surroundings::{light, vibrations},
};
use crate::task::Task;

/// What a task does. Heat has a temperature in K, and the states are worked out at so many energies.
pub fn task(task: Task, temperature: f64, states: f64) -> Shown {
    match task {
        Task::Relax => freedom(2),
        Task::Cell => freedom(3),
        Task::Heat => heat(temperature),
        Task::Bands => bands(),
        Task::Vibrations => vibrations(),
        Task::Optics => light(0.1),
        Task::Dos => sampled_states(states),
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

pub fn sampled_states(count: f64) -> Shown {
    let plot = Plot { x: (-8., 6.), y: (0., 1.5) };
    let count = count.clamp(10., 20_000.);
    // Real ones have sharp peaks. This is a tenth of the usual range.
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
pub fn files(names: [&str; 2], sizes: [f64; 2], chosen: usize, are_on: [bool; 2]) -> Shown {
    let mut picture = Drawing::default();
    let place = |size: f64| (24. + (size.max(0.01).log10() + 2.) * 9.) as f32;
    for (power, name) in [(-1., "0.1 MB"), (1., "10 MB"), (3., "1 GB"), (5., "100 GB")] {
        let x = place(10f64.powf(power));
        picture.dashes([x, 5.], [x, 44.], Ink::Faint);
        picture.words([x, 48.], name, Ink::Faint, Align::Middle);
    }
    for (index, (name, size)) in names.into_iter().zip(sizes).enumerate() {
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
