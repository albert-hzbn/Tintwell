//! Molecules given as distances and angles between their atoms.

use std::collections::HashMap;

use glam::DVec3;

use atomforge::AtomSite;

use crate::rows::{Result, atom, element, number};

struct Row {
    element: Option<i32>,
    /// Counting from 0.
    to: [usize; 3],
    distance: f64,
    angle: f64,
    turn: f64,
    /// Whether `turn` is a second angle, and to which side.
    side: Option<f64>,
}

/// Up to an empty line there are atoms, and then the values of variables. The first atom has no numbers.
pub fn read(lines: &[&str]) -> Result<Vec<AtomSite>> {
    let is_atom =
        |line: &&&str| !line.trim().is_empty() && !line.to_lowercase().trim().starts_with("variables");
    let count = lines.iter().take_while(is_atom).count();
    let values: HashMap<String, f64> = lines[count..]
        .iter()
        .filter_map(|line| {
            let line = line.replace(['=', ','], " ");
            let mut words = line.split_whitespace();
            Some((words.next()?.to_lowercase(), number(words.next()?)?))
        })
        .collect();
    let value = |word: &str| -> Result<f64> {
        let (name, sign) = word.strip_prefix('-').map_or((word, 1.), |name| (name, -1.));
        let known = number(name).or_else(|| values.get(&name.to_lowercase()).copied());
        known.map(|v| v * sign).ok_or_else(|| format!("{word} has no value"))
    };
    let mut names = vec![];
    let mut rows: Vec<Row> = vec![];
    for line in &lines[..count] {
        let line = line.replace(',', " ");
        let words: Vec<_> = line.split_whitespace().collect();
        let index = rows.len();
        let other = |at: usize| -> Result<usize> {
            let word = words.get(at).ok_or("a line of the Z-matrix is too short")?;
            let found = match word.parse::<usize>() {
                Ok(number) => number.checked_sub(1),
                Err(_) => names.iter().position(|name| name == word),
            };
            found.filter(|i| *i < index).ok_or_else(|| format!("there is no atom {word} before"))
        };
        let word = |at: usize| words.get(at).copied().ok_or("a line of the Z-matrix is too short");
        let label = words[0];
        // Dummy atoms only help to place the others.
        let is_dummy = label.to_lowercase().starts_with('x') && !label.to_lowercase().starts_with("xe");
        let is_known = element(label).is_some() || is_dummy;
        if !is_known {
            return Err(format!("{label} is no element"));
        }
        let mut row = Row {
            element: element(label).filter(|_| !is_dummy),
            to: [0; 3],
            distance: 0.,
            angle: 0.,
            turn: 0.,
            side: None,
        };
        if index > 0 {
            (row.to[0], row.distance) = (other(1)?, value(word(2)?)?);
        }
        if index > 1 {
            (row.to[1], row.angle) = (other(3)?, value(word(4)?)?.to_radians());
        }
        if index > 2 {
            (row.to[2], row.turn) = (other(5)?, value(word(6)?)?.to_radians());
            row.side = words.get(7).and_then(|w| number(w)).filter(|side| *side != 0.);
        }
        names.push(label.to_owned());
        rows.push(row);
    }
    let mut places: Vec<DVec3> = vec![];
    for (index, row) in rows.iter().enumerate() {
        let place = match index {
            0 => DVec3::ZERO,
            1 => DVec3::Z * row.distance,
            _ => {
                let (a, b) = (places[row.to[0]], places[row.to[1]]);
                let back = (b - a).normalize_or(DVec3::Z);
                if let Some(side) = row.side {
                    between(a, back, (places[row.to[2]] - a).normalize_or(DVec3::X), row, side)
                } else {
                    let third = if index > 2 { places[row.to[2]] } else { b + DVec3::X };
                    let out = back.cross(third - b);
                    let out =
                        if out.length() > 1e-9 { out.normalize() } else { back.any_orthonormal_vector() };
                    // In the plane of the three others, on the side of the third.
                    let aside = out.cross(back);
                    let flat = aside * row.turn.cos() - out * row.turn.sin();
                    a + row.distance * (back * row.angle.cos() + flat * row.angle.sin())
                }
            }
        };
        places.push(place);
    }
    let atoms = rows.iter().zip(places).filter_map(|(row, at)| Some(atom(row.element?, at.to_array())));
    Ok(atoms.collect())
}

/// The place at one angle from `first` and another from `second`, both as seen from `a`.
fn between(a: DVec3, first: DVec3, second: DVec3, row: &Row, side: f64) -> DVec3 {
    let (p, q, r) = (row.angle.cos(), row.turn.cos(), first.dot(second));
    let rest = 1. - r * r;
    if rest < 1e-9 {
        return a + first * row.distance;
    }
    let (x, y) = ((p - q * r) / rest, (q - p * r) / rest);
    let up = (1. - x * x - y * y - 2. * x * y * r).max(0.) / rest;
    a + row.distance * (first * x + second * y + first.cross(second) * up.sqrt() * side.signum())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distance(atoms: &[AtomSite], i: usize, j: usize) -> f64 {
        DVec3::from(atoms[i].position()).distance(atoms[j].position().into())
    }

    #[test]
    fn distances_and_angles_make_molecules() {
        // Hydrogen peroxide, with variables, and a dihedral angle of 110 degrees.
        let text = "H\nO 1 r\nO 2 1.45 1 a\nH 3 r 2 a 1 d\n\nr=0.97\na 100.0\nd=110.0";
        let atoms = read(&text.lines().collect::<Vec<_>>()).unwrap();
        assert!((distance(&atoms, 0, 1) - 0.97).abs() < 1e-9 && (distance(&atoms, 1, 2) - 1.45).abs() < 1e-9);
        let at: Vec<_> = atoms.iter().map(|a| DVec3::from(a.position())).collect();
        let (b1, b2, b3) = (at[1] - at[0], at[2] - at[1], at[3] - at[2]);
        let turn = f64::atan2(b2.length() * b1.dot(b2.cross(b3)), b1.cross(b2).dot(b2.cross(b3)));
        assert!((turn.to_degrees() - 110.).abs() < 1e-6, "{}", turn.to_degrees());
        assert!(((at[0] - at[1]).angle_between(at[2] - at[1]).to_degrees() - 100.).abs() < 1e-6);
        // Methane with two angles instead, and a dummy atom.
        let text = "C\nX 1 1.0\nH 1 1.09 2 90\nH 1 1.09 3 109.471 2 90\nH 1 1.09 3 109.471 4 109.471 1\nH 1 1.09 3 109.471 4 109.471 -1";
        let atoms = read(&text.lines().collect::<Vec<_>>()).unwrap();
        assert_eq!(atoms.len(), 5);
        assert!((distance(&atoms, 3, 4) - distance(&atoms, 1, 2)).abs() < 1e-3);
        assert!((distance(&atoms, 3, 4) - 1.78).abs() < 0.01);
        assert!(
            read(&["C", "H 2 1.0"]).is_err() && read(&["C", "H 1 r"]).is_err() && read(&["C", "H"]).is_err()
        );
    }
}
