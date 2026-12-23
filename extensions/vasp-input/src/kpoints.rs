//! The text of a KPOINTS file.

use crate::crystal::Crystal;

#[derive(Clone, Debug, PartialEq)]
pub enum Points {
    Grid {
        /// Whether one of them is at the middle of the zone in any case.
        has_gamma: bool,
        counts: [usize; 3],
        shift: [f64; 3],
    },
    /// Along lines between special places, with so many points on each.
    Lines { count: usize },
    /// Something that only the user can change.
    Other,
}

pub fn read(text: &str) -> Points {
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    let line = |index: usize| lines.get(index).copied().unwrap_or_default();
    let first = |index: usize| line(index).split_whitespace().next().unwrap_or_default();
    let numbers = |index: usize| -> Vec<f64> {
        line(index).split_whitespace().map_while(|word| word.parse().ok()).collect()
    };
    let count = first(1).parse::<usize>();
    let letter = line(2).chars().next().unwrap_or_default().to_ascii_lowercase();
    match (count, letter) {
        (Ok(0), 'g' | 'm') => match numbers(3)[..] {
            [a, b, c, ..] if [a, b, c].iter().all(|n| (1. ..=1000.).contains(n)) => {
                let shift = numbers(4);
                let shift = std::array::from_fn(|i| shift.get(i).copied().unwrap_or(0.));
                Points::Grid { has_gamma: letter == 'g', counts: [a, b, c].map(|n| n as usize), shift }
            }
            _ => Points::Other,
        },
        (Ok(count), 'l') if count > 0 => Points::Lines { count },
        _ => Points::Other,
    }
}

pub fn write(points: &Points, crystal: &Crystal) -> Option<String> {
    Some(match points {
        Points::Grid { has_gamma, counts: [a, b, c], shift: [x, y, z] } => {
            let kind = if *has_gamma { "Gamma" } else { "Monkhorst-Pack" };
            format!("Even grid of k-points\n0\n{kind}\n{a} {b} {c}\n{x} {y} {z}\n")
        }
        Points::Lines { count } => {
            let rows = crystal.path();
            let title: Vec<_> = rows
                .iter()
                .map(|row| row.iter().map(|(name, _)| plain(name)).collect::<Vec<_>>().join("-"))
                .collect();
            let mut text =
                format!("Lines through the zone: {}\n{count}\nLine-mode\nReciprocal\n", title.join(" "));
            for pair in rows.iter().flat_map(|row| row.windows(2)) {
                for (name, [x, y, z]) in pair {
                    text += &format!("{x:9.6} {y:9.6} {z:9.6}  ! {}\n", plain(name));
                }
                text.push('\n');
            }
            text
        }
        Points::Other => return None,
    })
}

/// As programs that draw bands know the name.
fn plain(name: &str) -> &str {
    if name == "Γ" { "GAMMA" } else { name }
}

impl Points {
    /// How many there are in the whole zone.
    pub fn total(&self, crystal: &Crystal) -> usize {
        match self {
            Points::Grid { counts: [a, b, c], .. } => a * b * c,
            Points::Lines { count } => {
                crystal.path().iter().map(|row| row.len().saturating_sub(1)).sum::<usize>() * count
            }
            Points::Other => 1,
        }
    }

    /// How many are really worked out at least: the one opposite of another is the same.
    pub fn worked_out(&self, crystal: &Crystal) -> usize {
        match self {
            Points::Grid { .. } => self.total(crystal).div_ceil(2),
            _ => self.total(crystal),
        }
    }

    /// The grid in parts of the reciprocal edges, from -0.5 to 0.5.
    pub fn grid(&self) -> Vec<[f64; 3]> {
        let Points::Grid { has_gamma, counts, shift } = self else { return vec![] };
        let along = |axis: usize| -> Vec<f64> {
            let count = counts[axis];
            // An even Monkhorst-Pack grid goes around the middle.
            let half = if !has_gamma && count.is_multiple_of(2) { 0.5 } else { 0. };
            let part = |i: usize| (i as f64 + half + shift[axis]) / count as f64;
            (0..count).map(part).map(|v| v - (v - 1e-9).round()).collect()
        };
        let (a, b, c) = (along(0), along(1), along(2));
        let mut all = vec![];
        for x in &a {
            for y in &b {
                all.extend(c.iter().map(|z| [*x, *y, *z]));
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_and_lines_round_trip() {
        let crystal = Crystal::example();
        for points in [
            Points::Grid { has_gamma: true, counts: [4, 5, 6], shift: [0.; 3] },
            Points::Grid { has_gamma: false, counts: [1, 1, 12], shift: [0., 0.5, 0.] },
            Points::Lines { count: 40 },
        ] {
            assert_eq!(read(&write(&points, &crystal).unwrap()), points);
        }
        assert_eq!(read("by hand\n2\nReciprocal\n0 0 0 1\n.5 0 0 1\n"), Points::Other);
        assert_eq!(read(""), Points::Other);
        assert_eq!(read("x\n0\nGamma\n0 0 0\n"), Points::Other);
        let lines = write(&Points::Lines { count: 40 }, &crystal).unwrap();
        assert!(
            lines.starts_with("Lines through the zone: GAMMA-X-W-K-GAMMA-L-W\n40\nLine-mode\nReciprocal\n")
        );
        assert_eq!(lines.matches('!').count(), 12);
    }

    #[test]
    fn a_grid_has_its_middle_only_if_it_should() {
        let has_middle = |has_gamma, count| {
            let points = Points::Grid { has_gamma, counts: [count; 3], shift: [0.; 3] };
            let grid = points.grid();
            assert_eq!(grid.len(), count * count * count);
            assert!(grid.iter().flatten().all(|v| (-0.5 - 1e-6..=0.5 + 1e-6).contains(v)));
            grid.iter().any(|p| p.iter().all(|v| v.abs() < 1e-6))
        };
        assert!(has_middle(true, 4) && has_middle(false, 3) && !has_middle(false, 4));
    }
}
