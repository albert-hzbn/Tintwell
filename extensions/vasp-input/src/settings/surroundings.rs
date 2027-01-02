//! What a calculation has besides its atoms: a charge, empty space, heat, U, and help for the electrons.

use calculation::{controls::written, crystal::tight_shell};

use super::{Setup, near};

/// How the density is mixed for materials that do not converge: a name, and the settings for it.
const GENTLE: [(&str, [(&str, &str); 4]); 2] = [
    ("gentle", [("AMIX", "0.2"), ("BMIX", "0.0001"), ("AMIX_MAG", "0.8"), ("BMIX_MAG", "0.0001")]),
    ("slow", [("AMIX", "0.05"), ("BMIX", "0.0001"), ("AMIX_MAG", "0.2"), ("BMIX_MAG", "0.0001")]),
];

impl Setup {
    /// The electrons that the atoms bring, if the POTCAR fits the structure.
    pub fn electrons(&self) -> Option<f64> {
        let (kinds, files) = (&self.crystal.kinds, &self.potentials);
        let fits = kinds.len() == files.len() && !self.crystal.is_example;
        let fits = fits && kinds.iter().zip(files).all(|(kind, file)| kind.symbol == file.symbol);
        let all = kinds.iter().zip(files).map(|(kind, file)| kind.count as f64 * file.electrons).sum();
        (fits && all > 0.).then_some(all)
    }

    /// The charge of the cell, in electrons that are missing.
    pub fn charge(&self) -> Option<f64> {
        let all = self.electrons()?;
        Some(all - self.number("NELECT", all))
    }

    pub fn set_charge(&mut self, charge: f64) {
        let Some(all) = self.electrons() else { return };
        match charge == 0. {
            true => self.remove(&["NELECT"]),
            false => self.set("NELECT", written(all - charge)),
        }
    }

    /// Enough bands to see what is above the full ones, as light needs it.
    pub fn bands_for_light(&self) -> Option<usize> {
        let (electrons, atoms) = (self.electrons()?, self.crystal.atoms() as f64);
        // What VASP takes without the setting, and two and a half times as many.
        let usual = ((electrons + 2.) / 2. + (atoms / 2.).max(3.)).max(0.6 * electrons);
        let spins = if self.has_orbit() { 2. } else { 1. };
        Some(((usual * 2.5 * spins / 8.).ceil() * 8.) as usize)
    }

    pub fn has_dipole(&self) -> bool {
        self.incar.is_on("LDIPOL") == Some(true)
    }

    pub fn set_dipole(&mut self, on: bool) {
        let Some(axis) = self.crystal.across_layer().filter(|_| on) else {
            return self.remove(&["LDIPOL", "IDIPOL", "DIPOL"]);
        };
        self.set("LDIPOL", ".TRUE.");
        self.set("IDIPOL", (axis + 1).to_string());
    }

    /// What keeps the temperature: `nose`, `langevin`, `none`, or `own` for others.
    pub fn thermostat(&self) -> &'static str {
        match (self.number("MDALGO", 0.) as i32, self.number("SMASS", -3.)) {
            (0, mass) if mass <= -3. => "none",
            (0 | 2, mass) if mass >= 0. => "nose",
            (3, _) => "langevin",
            _ => "own",
        }
    }

    pub fn set_thermostat(&mut self, way: &str) {
        if way == "own" || way == self.thermostat() {
            return;
        }
        self.remove(&["MDALGO", "LANGEVIN_GAMMA", "SMASS"]);
        match way {
            "langevin" => {
                self.set("MDALGO", "3");
                self.set("LANGEVIN_GAMMA", vec!["10"; self.crystal.kinds.len()].join(" "));
            }
            "nose" => self.set("SMASS", "0"),
            _ => self.set("SMASS", "-3"),
        }
    }

    /// How carefully the density is mixed: `usual`, `gentle`, `slow`, or `own` for others.
    pub fn mixing(&self) -> &'static str {
        let tags = GENTLE[0].1.map(|(tag, _)| tag);
        if tags.iter().all(|tag| self.incar.get(tag).is_none()) {
            return "usual";
        }
        let is = |(tag, value): &(&str, &str)| {
            let wanted = value.parse().unwrap_or(0.);
            self.incar.number(tag).is_some_and(|now| near(now, wanted))
        };
        GENTLE.iter().find(|(_, all)| all.iter().all(is)).map_or("own", |(name, _)| name)
    }

    pub fn set_mixing(&mut self, way: &str) {
        if way == "own" || way == self.mixing() {
            return;
        }
        self.remove(&GENTLE[0].1.map(|(tag, _)| tag));
        for (tag, value) in GENTLE.iter().filter(|(name, _)| *name == way).flat_map(|(_, all)| all) {
            self.set(tag, value);
        }
        self.set("NELM", self.usual_rounds());
    }

    /// Gentle mixing takes longer.
    pub fn usual_rounds(&self) -> &'static str {
        if self.mixing() == "usual" { "100" } else { "200" }
    }

    /// The U of each kind of atoms in eV, if it is on.
    pub fn hubbard(&self) -> Option<Vec<f64>> {
        if self.incar.is_on("LDAU") != Some(true) {
            return None;
        }
        let values = self.incar.get("LDAUU").unwrap_or_default();
        let mut all: Vec<f64> = values.split_whitespace().map_while(|word| word.parse().ok()).collect();
        all.resize(self.crystal.kinds.len(), 0.);
        Some(all)
    }

    /// Switches U on for all d and f metals, or off.
    pub fn set_hubbard(&mut self, energy: Option<f64>) {
        let Some(energy) = energy else {
            return self.remove(&["LDAU", "LDAUTYPE", "LDAUL", "LDAUU", "LDAUJ", "LMAXMIX"]);
        };
        let shells: Vec<_> = self.crystal.kinds.iter().map(|kind| tight_shell(kind.number)).collect();
        let row = |word: &dyn Fn(Option<i32>) -> String| -> String {
            shells.iter().map(|shell| word(*shell)).collect::<Vec<_>>().join(" ")
        };
        self.set("LDAU", ".TRUE.");
        self.set("LDAUTYPE", "2");
        self.set("LDAUL", row(&|shell| shell.unwrap_or(-1).to_string()));
        self.set("LDAUU", row(&|shell| if shell.is_some() { written(energy) } else { "0".into() }));
        self.set("LDAUJ", row(&|_| "0".into()));
        self.set("LMAXMIX", if shells.contains(&Some(3)) { "6" } else { "4" });
        self.set("LASPH", ".TRUE.");
    }

    /// The U of one kind of atoms. The others stay.
    pub fn set_hubbard_of(&mut self, index: usize, energy: f64) {
        let Some(mut all) = self.hubbard() else { return };
        let Some(one) = all.get_mut(index) else { return };
        *one = energy;
        self.set("LDAUU", all.into_iter().map(written).collect::<Vec<_>>().join(" "));
    }

    /// The program of VASP that this needs, and why if it is not the usual one.
    pub fn program(&self) -> (&'static str, &'static str) {
        let only_gamma =
            calculation::points::Points::Grid { has_gamma: true, counts: [1; 3], shift: [0.; 3] };
        if self.has_orbit() {
            ("vasp_ncl", " Spin-orbit coupling needs this program.")
        } else if self.points == only_gamma {
            ("vasp_gam", " For a single k-point, it is about twice as fast as vasp_std.")
        } else {
            ("vasp_std", "")
        }
    }
}
