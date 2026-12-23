//! The Brillouin zone with its points.

use std::f64::consts::TAU;

use extension::form::{Align, Drawing, Ink};
use glam::DVec3;

use super::{SECOND, Shown};
use crate::{crystal::Crystal, kpoints::Points};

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
