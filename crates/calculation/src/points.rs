//! K-points: even grids, and lines between special places of the Brillouin zone.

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

impl Points {
    /// In a few words, such as `4×4×4 k-points`.
    pub fn about(&self) -> String {
        match self {
            Points::Grid { counts: [a, b, c], .. } => format!("{a}×{b}×{c} k-points"),
            Points::Lines { count } => format!("lines of {count} k-points"),
            Points::Other => "your own k-points".into(),
        }
    }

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
