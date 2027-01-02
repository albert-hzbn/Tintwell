//! What a calculation has besides its atoms: a charge, empty space, U, and help for the electrons.

use calculation::{controls::written, crystal::tight_shell};

use super::Setup;

/// How carefully the density is mixed: a name, the part of the new one, the most steps, and how many are kept.
const MIXING: [(&str, &str, &str, &str); 3] =
    [("usual", "0.7", "100", "8"), ("gentle", "0.3", "200", "8"), ("slow", "0.1", "300", "12")];

impl Setup {
    pub fn has_dipole(&self) -> bool {
        self.input.is_on("tefield") == Some(true) && self.input.is_on("dipfield") == Some(true)
    }

    /// Corrects the field across a layer. The jump of the potential has to be in the empty space.
    pub fn set_dipole(&mut self, on: bool) {
        self.remove(&["tefield", "dipfield", "edir", "emaxpos", "eopreg", "eamp"]);
        let Some(axis) = self.crystal.across_layer().filter(|_| on) else { return };
        let (gap, middle) = (self.crystal.gaps[axis], self.crystal.gap_middles[axis]);
        let height = std::f64::consts::TAU / self.crystal.reciprocal[axis].length();
        let wide = (gap / height * 0.4).min(0.1);
        let start = (middle - wide / 2.).rem_euclid(1.).clamp(0.001, 0.999);
        let round = |value: f64| written((value * 1000.).round() / 1000.);
        self.set("tefield", ".true.");
        self.set("dipfield", ".true.");
        self.set("edir", (axis + 1).to_string());
        self.set("emaxpos", round(start));
        self.set("eopreg", round(wide));
        self.set("eamp", "0");
    }

    /// `usual`, `gentle`, `slow`, or `own` for others.
    pub fn mixing(&self) -> &'static str {
        let (beta, kept) = (self.number("mixing_beta", 0.7), self.number("mixing_ndim", 8.));
        let is = |(_, part, _, old): &&(&str, &str, &str, &str)| {
            (part.parse(), old.parse()) == (Ok(beta), Ok(kept))
        };
        MIXING.iter().find(is).map_or("own", |(name, ..)| name)
    }

    pub fn set_mixing(&mut self, way: &str) {
        let Some((name, part, most, kept)) = MIXING.iter().find(|(name, ..)| *name == way) else { return };
        if *name == self.mixing() {
            return;
        }
        self.remove(&["mixing_beta", "mixing_ndim"]);
        if *name != "usual" {
            self.set("mixing_beta", part);
        }
        if *kept != "8" {
            self.set("mixing_ndim", kept);
        }
        self.set("electron_maxstep", most);
    }

    /// Gentle mixing takes longer.
    pub fn usual_rounds(&self) -> &'static str {
        let now = self.mixing();
        MIXING.iter().find(|(name, ..)| *name == now).map_or("100", |(_, _, most, _)| most)
    }

    /// The shell whose electrons PBE makes too free, such as `3d`.
    pub fn shell(&self, index: usize) -> Option<&'static str> {
        let number = atomforge::elements::atomic_number(&self.species.get(index)?.element);
        tight_shell(number)?;
        Some(match number {
            ..=30 => "3d",
            31..=48 => "4d",
            57..=71 => "4f",
            89..=103 => "5f",
            _ => "5d",
        })
    }

    /// The U of a kind of atoms, in eV.
    pub fn hubbard(&self, index: usize) -> f64 {
        let Some(one) = self.species.get(index) else { return 0. };
        let rows = self.input.rows("HUBBARD").map_or(&[][..], |(_, rows)| rows);
        let found = rows.iter().find_map(|row| {
            let words: Vec<_> = row.split_whitespace().collect();
            let label = words.get(1)?.split('-').next()?;
            let is_it = words[0].eq_ignore_ascii_case("U") && label.eq_ignore_ascii_case(&one.label);
            is_it.then(|| words.get(2)?.parse().ok()).flatten()
        });
        found.unwrap_or(0.)
    }

    /// Leaves all other rows of the card as they are.
    pub fn set_hubbard(&mut self, index: usize, energy: f64) {
        let (Some(one), Some(shell)) = (self.species.get(index), self.shell(index)) else { return };
        let (option, rows) = self.input.rows("HUBBARD").unwrap_or(("ortho-atomic", &[]));
        let option = if option.is_empty() { "(ortho-atomic)".into() } else { format!("({option})") };
        let start = format!("U {}-", one.label).to_ascii_lowercase();
        let is_other = |row: &&String| {
            !row.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase().starts_with(&start)
        };
        let mut rows: Vec<_> = rows.iter().filter(is_other).cloned().collect();
        if energy > 0. {
            rows.push(format!("U {}-{shell} {}", one.label, written(energy)));
        }
        match rows.is_empty() {
            true => self.input.remove_card("HUBBARD"),
            false => self.input.set_card("HUBBARD", &option, &rows),
        }
    }
}
