//! Pictures for how atoms move.

use std::f64::consts::TAU;

use extension::form::{Align, Drawing, Ink};

use super::{Plot, SECOND, Shown};

const COLUMNS: usize = 5;

const ROWS: usize = 3;

/// A small crystal, seen flat. `cell` makes a place in it from one in the resting crystal.
pub(super) fn crystal(
    places: &[[f64; 2]],
    cell: impl Fn([f64; 2]) -> [f64; 2],
    forces: Option<&[[f64; 2]]>,
) -> Drawing {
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
pub(super) fn resting() -> Vec<[f64; 2]> {
    let middle = |i: usize, count: usize| i as f64 - (count as f64 - 1.) / 2.;
    (0..COLUMNS * ROWS).map(|i| [middle(i % COLUMNS, COLUMNS), middle(i / COLUMNS, ROWS)]).collect()
}

/// A direction for each atom that looks random.
fn wild(index: usize) -> [f64; 2] {
    let angle = index as f64 * 2.399 + 0.7;
    [angle.cos(), angle.sin()].map(|v| v * (0.6 + 0.4 * (index as f64 * 1.7).sin()))
}

pub(super) fn moved(by: impl Fn(usize) -> [f64; 2]) -> Vec<[f64; 2]> {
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
        let text = format!("force {size:.3}, wanted {} eV/Å", (limit * 1e4).round() / 1e4);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balls_roll_down_unless_the_step_is_bad() {
        let is_low = |way, size, most| downhill(way, size, most).caption.contains("is at the lowest");
        assert!(is_low(2, 0.5, 100.) && is_low(1, 0.5, 100.) && is_low(3, 0.5, 100.));
        assert!(!is_low(2, 0.5, 2.), "two steps are not enough");
        assert!(!is_low(3, 0.02, 100.), "tiny steps do not get there");
    }
}
