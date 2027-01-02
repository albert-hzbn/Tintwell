//! Spins: how strong each kind of atoms starts, which way it points, and spin-orbit coupling.

use calculation::{controls::written, crystal::usual_moment};

use super::{Setup, about};
use crate::atoms::{self, Species};

/// Settings that there are for each kind of atoms.
const BY_KIND: [&str; 4] = ["starting_magnetization", "starting_charge", "angle1", "angle2"];

fn moment(one: &Species) -> f64 {
    usual_moment(atomforge::elements::atomic_number(&one.element))
}

impl Setup {
    /// Whether spins can point anywhere, and feel the orbits.
    pub fn has_orbit(&self) -> bool {
        self.input.is_on("lspinorb") == Some(true)
    }

    /// Whether spins can point anywhere. Each band then holds one electron, not two.
    pub fn has_directions(&self) -> bool {
        self.input.is_on("noncolin") == Some(true) || self.number("nspin", 1.) == 4.
    }

    pub fn has_spins(&self) -> bool {
        let has_start = || !self.input.keys("starting_magnetization(").is_empty();
        self.number("nspin", 1.) == 2. || self.has_directions() && has_start()
    }

    pub fn set_spins(&mut self, on: bool) {
        // pw.x wants no `nspin` if spins can point anywhere.
        if !self.has_directions() {
            self.set("nspin", if on { "2" } else { "1" });
        }
        let keys = self.input.keys("starting_magnetization(");
        if !on {
            keys.iter().for_each(|key| self.input.remove(key));
        } else if !keys.iter().any(|key| self.number(key, 0.) != 0.) {
            for index in 0..self.species.len() {
                if let Some(value) = self.usual_magnetization(index) {
                    self.set(&format!("starting_magnetization({})", index + 1), written(value));
                }
            }
        }
    }

    /// Switches spin-orbit coupling. The spins stay as they are.
    pub fn set_orbit(&mut self, on: bool) {
        let (has_spins, points) = (self.has_spins(), self.points());
        if on {
            self.remove(&["nspin"]);
            self.set("noncolin", ".true.");
            self.set("lspinorb", ".true.");
        } else {
            self.remove(&["noncolin", "lspinorb"]);
        }
        self.set_spins(has_spins);
        // A single point is written in another way.
        self.set_points(&points);
    }

    /// The part of the electrons that point the same way at first, if the element is often magnetic. It is
    /// something for the first one if none is.
    pub fn usual_magnetization(&self, index: usize) -> Option<f64> {
        let one = self.species.get(index)?;
        let has_magnet = self.species.iter().any(|one| moment(one) > 1.);
        if moment(one) < 1. {
            return (!has_magnet && index == 0).then_some(0.2);
        }
        let electrons = one.look.known().map_or(10., |pseudo| pseudo.electrons);
        Some(((moment(one) / electrons * 10.).round() / 10.).clamp(0.1, 1.))
    }

    /// The magnetization of each atom at first, in Bohr magnetons, or as a part if the electrons are unknown.
    pub fn moments(&self) -> Vec<f64> {
        let of = |label: &str| {
            let index = self.species.iter().position(|one| one.label.eq_ignore_ascii_case(label))?;
            let part = self.number(&format!("starting_magnetization({})", index + 1), 0.);
            Some(part * self.species[index].look.known().map_or(1., |pseudo| pseudo.electrons))
        };
        atoms::labels(&self.input).into_iter().map(|label| of(label).unwrap_or(0.)).collect()
    }

    /// The places of the kinds of each element that is often magnetic and has at least two atoms.
    fn magnets(&self) -> Vec<Vec<usize>> {
        let mut all: Vec<Vec<usize>> = vec![];
        for (index, one) in self.species.iter().enumerate().filter(|(_, one)| moment(one) > 1.) {
            match all.iter_mut().find(|kinds| self.species[kinds[0]].element == one.element) {
                Some(kinds) => kinds.push(index),
                None => all.push(vec![index]),
            }
        }
        let count = |kinds: &Vec<usize>| kinds.iter().map(|index| self.species[*index].count).sum::<usize>();
        all.retain(|kinds| count(kinds) > 1);
        all
    }

    /// `same` if all magnets start the same way, `alternate` if every second one points the other way, and `own`
    /// for others. Nothing if there is only one.
    pub fn order(&self) -> Option<&'static str> {
        let all = self.magnets();
        if all.is_empty() || !self.has_spins() {
            return None;
        }
        let starts = |kinds: &Vec<usize>| -> Vec<f64> {
            let start = |index: &usize| self.number(&format!("starting_magnetization({})", index + 1), 0.);
            kinds.iter().map(start).collect()
        };
        let starts: Vec<_> = all.iter().map(starts).collect();
        let is_split = |starts: &Vec<f64>| matches!(starts[..], [a, b] if a == -b && a != 0.);
        Some(if starts.iter().flatten().all(|start| *start >= 0.) {
            "same"
        } else if starts.iter().all(is_split) {
            "alternate"
        } else {
            "own"
        })
    }

    /// Lets all magnets start the same way, or every second one the other way, which needs two kinds of atoms
    /// for the same element.
    pub fn set_order(&mut self, alternate: bool) -> Result<(), String> {
        let magnets = self.magnets();
        let is_between = |row: &String| row.trim_start().starts_with(['V', 'v']);
        if self.input.rows("HUBBARD").is_some_and(|(_, rows)| rows.iter().any(is_between)) {
            return Err("The card HUBBARD has a V between atoms. Change the kinds in the text".into());
        }
        // For each new kind: the old one that it is made from, and its own start.
        let mut new: Vec<(Species, usize, Option<f64>)> = vec![];
        for (index, one) in self.species.iter().enumerate() {
            let Some(kinds) = magnets.iter().find(|kinds| kinds.contains(&index)) else {
                new.push((one.clone(), index, None));
                continue;
            };
            if kinds[0] != index {
                continue;
            }
            let start = self.number(&format!("starting_magnetization({})", index + 1), 0.).abs();
            let usual = || self.usual_magnetization(index).unwrap_or(0.5);
            let start = if start > 0. { start } else { usual() };
            match alternate {
                true => {
                    for (number, start) in [(1, start), (2, -start)] {
                        let label = format!("{}{number}", one.element);
                        new.push((Species { label, ..one.clone() }, index, Some(start)));
                    }
                }
                false => {
                    let label = one.element.clone();
                    new.push((Species { label, ..one.clone() }, index, Some(start)));
                }
            }
        }
        self.rename_atoms(&magnets, alternate);
        self.rename_hubbard(&magnets, alternate);
        // The numbers of the kinds have changed.
        for name in BY_KIND {
            let values: Vec<_> = (1..=self.species.len())
                .map(|index| self.input.get(&format!("{name}({index})")).map(str::to_owned))
                .collect();
            for key in self.input.keys(&format!("{name}(")) {
                self.input.remove(&key);
            }
            for (index, (_, old, start)) in new.iter().enumerate() {
                let is_start = name == BY_KIND[0];
                let value = start.filter(|_| is_start).map(written).or_else(|| values[*old].clone());
                value.into_iter().for_each(|value| self.set(&format!("{name}({})", index + 1), value));
            }
        }
        let new: Vec<_> = new.into_iter().map(|(one, ..)| one).collect();
        self.input.set("SYSTEM", "ntyp", &new.len().to_string(), about("ntyp").1);
        atoms::write_species(&mut self.input, &new);
        self.species = new;
        Ok(())
    }

    /// The element of a label if it is one of these magnets.
    fn magnet(&self, magnets: &[Vec<usize>], label: &str) -> Option<String> {
        let all = magnets.iter().flatten().map(|index| &self.species[*index]);
        all.into_iter().find(|one| one.label.eq_ignore_ascii_case(label)).map(|one| one.element.clone())
    }

    fn rename_atoms(&mut self, magnets: &[Vec<usize>], alternate: bool) {
        let Some((option, rows)) = self.input.rows("ATOMIC_POSITIONS") else { return };
        let (option, mut is_up) = (option.to_owned(), true);
        let rename = |row: &String| {
            let (label, rest) = row.split_once(char::is_whitespace).unwrap_or((row, ""));
            let Some(element) = self.magnet(magnets, label) else { return format!("  {row}") };
            let label = match alternate {
                true => format!("{element}{}", if is_up { 1 } else { 2 }),
                false => element,
            };
            is_up = !is_up;
            format!("  {label:<4} {}", rest.trim_start())
        };
        let rows: Vec<_> = rows.iter().map(rename).collect();
        self.input.set_card("ATOMIC_POSITIONS", &option, &rows);
    }

    /// Each new kind has the U of the old one.
    fn rename_hubbard(&mut self, magnets: &[Vec<usize>], alternate: bool) {
        let Some((option, rows)) = self.input.rows("HUBBARD") else { return };
        let option = format!("({option})");
        let mut new: Vec<String> = vec![];
        for row in rows {
            let words: Vec<_> = row.split_whitespace().collect();
            let parts = words.get(1).and_then(|word| word.split_once('-'));
            let Some((element, shell)) =
                parts.and_then(|(label, shell)| Some((self.magnet(magnets, label)?, shell)))
            else {
                new.push(row.clone());
                continue;
            };
            let labels =
                if alternate { vec![format!("{element}1"), format!("{element}2")] } else { vec![element] };
            for label in labels {
                let start = format!("{} {label}-{shell}", words[0]);
                // Two kinds may become one.
                if !new.iter().any(|row| row.starts_with(&start)) {
                    new.push(format!("{start} {}", words[2..].join(" ")).trim_end().to_owned());
                }
            }
        }
        self.input.set_card("HUBBARD", &option, &new);
    }
}
