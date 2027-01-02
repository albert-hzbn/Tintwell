//! Spins, the moments at the start, and spin-orbit coupling.

use calculation::{controls::written, crystal::usual_moment};

use super::Setup;

/// The numbers of a MAGMOM such as `2*5.0 4*0.6`.
pub fn moments(text: &str) -> Option<Vec<f64>> {
    let mut all = vec![];
    for word in text.split_whitespace() {
        let (count, value) = word.split_once('*').unwrap_or(("1", word));
        let count: usize = count.parse().ok().filter(|count| *count <= 300_000)?;
        all.extend(std::iter::repeat_n(value.parse::<f64>().ok()?, count));
    }
    Some(all)
}

/// The opposite: `2*5 0.6`. With three numbers for each atom, only long rows of the same are made short.
fn packed(numbers: &[f64], has_directions: bool) -> String {
    let words = numbers.chunk_by(|a, b| a == b).map(|same| {
        let value = written(same[0]);
        match same.len() == 1 || has_directions && same.len() < 3 {
            true => vec![value; same.len()].join(" "),
            false => format!("{}*{value}", same.len()),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

impl Setup {
    pub fn has_spins(&self) -> bool {
        self.number("ISPIN", 1.) == 2.
    }

    /// Whether spins can point anywhere, and feel the orbits. Each atom then has three numbers in MAGMOM.
    pub fn has_orbit(&self) -> bool {
        self.incar.is_on("LSORBIT") == Some(true) || self.incar.is_on("LNONCOLLINEAR") == Some(true)
    }

    pub fn numbers_for_each_atom(&self) -> usize {
        if self.has_orbit() { 3 } else { 1 }
    }

    /// The moment of each atom at the start, along the axis of the spins.
    pub fn magnets(&self) -> Vec<f64> {
        let all = moments(self.incar.get("MAGMOM").unwrap_or_default()).unwrap_or_default();
        match self.has_orbit() {
            true => all.chunks(3).map(|all| all.get(2).copied().unwrap_or(0.)).collect(),
            false => all,
        }
    }

    fn write_magnets(&mut self, along: &[f64]) {
        let text = match self.has_orbit() {
            true => packed(&along.iter().flat_map(|moment| [0., 0., *moment]).collect::<Vec<_>>(), true),
            false => packed(along, false),
        };
        self.set("MAGMOM", text);
    }

    pub fn set_spins(&mut self, on: bool) {
        self.set("ISPIN", if on { "2" } else { "1" });
        if on {
            if self.magnets().iter().all(|moment| *moment == 0.) {
                self.set_moments(false);
            }
        } else if self.has_orbit() {
            // Without it, every atom would start as a magnet.
            self.write_magnets(&vec![0.; self.crystal.atoms()]);
        } else {
            self.remove(&["MAGMOM"]);
        }
    }

    pub fn set_orbit(&mut self, on: bool) {
        let mut along = self.magnets();
        if on {
            self.set("LSORBIT", ".TRUE.");
            self.set("GGA_COMPAT", ".FALSE.");
        } else {
            self.remove(&["LSORBIT", "LNONCOLLINEAR", "GGA_COMPAT"]);
        }
        if !self.has_spins() && !on {
            return self.remove(&["MAGMOM"]);
        }
        along.resize(self.crystal.atoms(), 0.);
        if self.has_spins() && along.iter().all(|moment| *moment == 0.) {
            return self.set_moments(false);
        }
        self.write_magnets(&along);
    }

    /// Lets the moments point the same way, or every second one the other.
    pub fn set_moments(&mut self, alternate: bool) {
        let mut along = vec![];
        let mut is_up = true;
        for kind in &self.crystal.kinds {
            let moment = usual_moment(kind.number);
            for _ in 0..kind.count {
                along.push(if is_up { moment } else { -moment });
                if alternate && moment > 1. {
                    is_up = !is_up;
                }
            }
            if moment <= 1. {
                let start = along.len() - kind.count;
                along[start..].fill(moment);
            }
        }
        self.write_magnets(&along);
    }

    /// `same`, `alternate`, or `own` for others.
    pub fn moment_order(&self) -> &'static str {
        let now = moments(self.incar.get("MAGMOM").unwrap_or_default());
        for (alternate, name) in [(false, "same"), (true, "alternate")] {
            let mut other = self.clone();
            other.set_moments(alternate);
            if moments(other.incar.get("MAGMOM").unwrap_or_default()) == now {
                return name;
            }
        }
        "own"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_are_read_and_written() {
        assert_eq!(moments("2*5.0 -1 3*0"), Some(vec![5., 5., -1., 0., 0., 0.]));
        assert_eq!(moments("2*x"), None);
        assert_eq!(packed(&[5., 5., 0.6], false), "2*5 0.6");
        assert_eq!(packed(&[0., 0., 5., 0., 0., 0.6], true), "0 0 5 0 0 0.6");
        assert_eq!(packed(&[0.; 6], true), "6*0");
    }
}
