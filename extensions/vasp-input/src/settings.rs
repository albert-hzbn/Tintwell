//! What can be set, what is there now, and what is suggested.

mod magnets;
mod surroundings;

pub use magnets::moments;

use calculation::{
    controls::written,
    crystal::Crystal,
    effort::{Work, steps_to_relax},
    points::Points,
    task::{self, Named, QUALITIES, Quality, TASKS, Task},
};

use crate::{
    incar::{ACCURACY, FILLING, Incar, MAGNETISM, MOTION, OUTPUT, PHYSICS, SPEED},
    kpoints,
    potcar::Potential,
};

/// All tasks, in the order of their cards.
pub const ALL: [Named; 8] = {
    let [relax, cell, energy, dos, bands, heat] = TASKS;
    let vibrations = (Task::Vibrations, "vibrations", "Vibrations");
    [relax, cell, energy, dos, bands, (Task::Optics, "optics", "Optical properties"), vibrations, heat]
};

/// The files and what they are about.
#[derive(Clone, Debug)]
pub struct Setup {
    pub incar: Incar,
    pub points: Points,
    /// Whether there is a KPOINTS file, or one gets written.
    pub has_points: bool,
    pub crystal: Crystal,
    pub potentials: Vec<Potential>,
    /// Files that a POSCAR could be made from.
    pub found: Vec<String>,
}

/// The group of a setting in the INCAR, and what is written behind it.
fn about(tag: &str) -> (&'static str, &'static str) {
    match tag {
        "ENCUT" => (ACCURACY, "finest waves, in eV"),
        "PREC" => (ACCURACY, "grids"),
        "EDIFF" => (ACCURACY, "when the electrons are done, in eV"),
        "NELM" => (ACCURACY, "most steps for the electrons"),
        "ALGO" => (ACCURACY, "how the electrons are found"),
        "AMIX" | "BMIX" | "AMIX_MAG" | "BMIX_MAG" => (ACCURACY, "gentle mixing of the density"),
        "NBANDS" => (FILLING, "bands, also empty ones"),
        "NELECT" => (FILLING, "electrons, for a charged cell"),
        "LSORBIT" => (MAGNETISM, "spin-orbit coupling"),
        "GGA_COMPAT" => (MAGNETISM, "better for spin-orbit coupling"),
        "LDIPOL" => (PHYSICS, "corrects the field across the layer"),
        "IDIPOL" => (PHYSICS, "its direction"),
        "NFREE" => (MOTION, "how often each atom is moved"),
        "PSTRESS" => (MOTION, "pressure, in kbar"),
        "MDALGO" => (MOTION, "what keeps the temperature"),
        "LANGEVIN_GAMMA" => (MOTION, "friction of each element, in 1/ps"),
        "LOPTICS" => (OUTPUT, "how light is taken up"),
        "CSHIFT" => (OUTPUT, "width of the lines, in eV"),
        "LVHAR" => (OUTPUT, "write the potential to LOCPOT"),
        "LAECHG" => (OUTPUT, "write AECCAR, for Bader charges"),
        "LREAL" => (ACCURACY, "projection in real space"),
        "LASPH" => (ACCURACY, "exact shape around the atoms"),
        "LMAXMIX" => (ACCURACY, "needed for d and f electrons"),
        "ISMEAR" => (FILLING, "how levels are filled"),
        "SIGMA" => (FILLING, "how soft the edge is, in eV"),
        "ISPIN" => (MAGNETISM, "2: electrons have spins"),
        "MAGMOM" => (MAGNETISM, "first guess for each atom"),
        "GGA" | "METAGGA" => (PHYSICS, "functional"),
        "LHFCALC" => (PHYSICS, "exact exchange, slow"),
        "HFSCREEN" => (PHYSICS, "HSE06"),
        "IVDW" => (PHYSICS, "van der Waals forces"),
        "LDAU" => (PHYSICS, "Hubbard U"),
        "LDAUTYPE" => (PHYSICS, "only U - J counts"),
        "LDAUL" => (PHYSICS, "shell of each element, -1: none"),
        "LDAUU" => (PHYSICS, "U of each element, in eV"),
        "LDAUJ" => (PHYSICS, ""),
        "IBRION" => (MOTION, "how the atoms move"),
        "NSW" => (MOTION, "most steps for the atoms"),
        "ISIF" => (MOTION, "what may change"),
        "EDIFFG" => (MOTION, "when the atoms are done, in eV/Å"),
        "POTIM" => (MOTION, "size of a step"),
        "TEBEG" => (MOTION, "temperature at first, in K"),
        "TEEND" => (MOTION, "temperature at the end, in K"),
        "SMASS" => (MOTION, "0: keeps the temperature"),
        "ISYM" => (MOTION, "0: no symmetry"),
        "ICHARG" => (OUTPUT, "11: takes the density from CHGCAR"),
        "LORBIT" => (OUTPUT, "states of each atom"),
        "NEDOS" => (OUTPUT, "points of the density of states"),
        "LWAVE" => (OUTPUT, "write WAVECAR"),
        "LCHARG" => (OUTPUT, "write CHGCAR"),
        "NCORE" => (SPEED, "cores that share a band"),
        "KPAR" => (SPEED, "groups for the k-points"),
        _ => (OUTPUT, ""),
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}

impl Setup {
    pub fn set(&mut self, tag: &str, value: impl AsRef<str>) {
        let (group, comment) = about(tag);
        self.incar.set(tag, value.as_ref(), group, comment);
    }

    fn remove(&mut self, tags: &[&str]) {
        tags.iter().for_each(|tag| self.incar.remove(tag));
    }

    pub fn number(&self, tag: &str, otherwise: f64) -> f64 {
        self.incar.number(tag).unwrap_or(otherwise)
    }

    /// The largest cutoff that a POTCAR asks for.
    pub fn needed_cutoff(&self) -> Option<f64> {
        self.potentials.iter().map(|p| p.cutoff).reduce(f64::max).filter(|cutoff| *cutoff > 0.)
    }

    pub fn cutoff(&self) -> f64 {
        self.number("ENCUT", self.needed_cutoff().unwrap_or(400.)).max(1.)
    }

    pub fn moves(&self) -> bool {
        self.number("NSW", 0.) > 0. && self.way() != -1
    }

    /// IBRION. It depends on NSW if it is not there.
    pub fn way(&self) -> i32 {
        let otherwise = if self.number("NSW", 0.) > 0. { 0. } else { -1. };
        self.number("IBRION", otherwise) as i32
    }

    pub fn freedom(&self) -> i32 {
        self.number("ISIF", if self.way() == 0 { 0. } else { 2. }) as i32
    }

    pub fn functional(&self) -> &str {
        let is = |tag: &str, value: &str| self.incar.get(tag).is_some_and(|v| v.eq_ignore_ascii_case(value));
        if self.incar.is_on("LHFCALC") == Some(true) {
            "hse"
        } else if is("METAGGA", "R2SCAN") {
            "r2scan"
        } else if is("METAGGA", "MBJ") {
            "mbj"
        } else if self.incar.get("METAGGA").is_some_and(|v| !v.eq_ignore_ascii_case("none")) {
            "other"
        } else if is("GGA", "PS") {
            "pbesol"
        } else if self.incar.get("GGA").is_none() || is("GGA", "PE") {
            "pbe"
        } else {
            "other"
        }
    }

    pub fn task(&self) -> Task {
        if self.moves() {
            match (self.way(), self.freedom()) {
                (0, _) => Task::Heat,
                (5..=8, _) => Task::Vibrations,
                (_, 3..) => Task::Cell,
                _ => Task::Relax,
            }
        } else if self.incar.is_on("LOPTICS") == Some(true) {
            Task::Optics
        } else if matches!(self.points, Points::Lines { .. }) {
            Task::Bands
        } else if self.incar.get("NEDOS").is_some() {
            Task::Dos
        } else {
            Task::Energy
        }
    }

    /// The quality that all settings together have, if they fit one.
    pub fn quality(&self) -> Option<Quality> {
        let fits = |quality: Quality| {
            let task = self.task();
            let same = self.tags_for(task, quality).iter().all(|(tag, value)| {
                match (self.incar.number(tag), value.parse::<f64>()) {
                    (Some(now), Ok(value)) => near(now, value),
                    _ => self.incar.get(tag).is_some_and(|now| now.eq_ignore_ascii_case(value)),
                }
            });
            same && match &self.points {
                Points::Grid { counts, .. } => *counts == self.grid_for(task, quality),
                _ => task == Task::Bands,
            }
        };
        QUALITIES.iter().map(|(quality, ..)| *quality).find(|quality| fits(*quality))
    }

    /// The distance of the k-points that is suggested, in 1/Å.
    pub fn spacing_for(&self, task: Task, quality: Quality) -> f64 {
        task::spacing(task, quality, self.crystal.is_metal())
    }

    fn grid_for(&self, task: Task, quality: Quality) -> [usize; 3] {
        self.crystal.grid(self.spacing_for(task, quality))
    }

    /// The cutoff that is suggested, in eV.
    pub fn cutoff_for(&self, task: Task, quality: Quality) -> f64 {
        let Some(needed) = self.needed_cutoff() else {
            return match quality {
                Quality::Quick if task != Task::Cell => 400.,
                Quality::Precise => 600.,
                _ => 520.,
            };
        };
        let more = match quality {
            // Waves that fit the old cell do not fit the new one.
            Quality::Quick if task != Task::Cell => 1.,
            Quality::Precise => 1.5,
            _ => 1.3,
        };
        (needed * more / 10. - 1e-6).ceil() * 10.
    }

    /// The settings that depend on the quality.
    fn tags_for(&self, task: Task, quality: Quality) -> Vec<(&'static str, String)> {
        let of = |values: [f64; 3]| written(values[quality as usize]);
        let cutoff = written(self.cutoff_for(task, quality));
        let mut tags = vec![
            ("ENCUT", cutoff),
            ("PREC", if quality == Quality::Quick { "Normal" } else { "Accurate" }.to_owned()),
            ("EDIFF", if task == Task::Vibrations { of([1e-6, 1e-7, 1e-8]) } else { of([1e-4, 1e-5, 1e-6]) }),
        ];
        if matches!(task, Task::Relax | Task::Cell) {
            tags.push(("EDIFFG", of([-0.05, -0.02, -0.01])));
        }
        tags
    }

    pub fn set_quality(&mut self, quality: Quality) {
        let task = self.task();
        for (tag, value) in self.tags_for(task, quality) {
            self.set(tag, value);
        }
        let grid = self.grid_for(task, quality);
        if let Points::Grid { counts, .. } = &mut self.points {
            *counts = grid;
            self.has_points = true;
        }
    }

    pub fn even_grid(&self, task: Task, quality: Quality) -> Points {
        Points::Grid { has_gamma: true, counts: self.grid_for(task, quality), shift: [0.; 3] }
    }

    pub fn usual_projection(&self) -> &'static str {
        if self.crystal.atoms() > 30 { "Auto" } else { ".FALSE." }
    }

    pub fn set_task(&mut self, task: Task) {
        let quality = self.quality().unwrap_or(Quality::Normal);
        if self.task() == Task::Vibrations {
            self.set("LREAL", self.usual_projection());
        }
        self.remove(&["TEBEG", "TEEND", "SMASS", "MDALGO", "LANGEVIN_GAMMA", "POTIM", "ICHARG", "NEDOS"]);
        self.remove(&["ISYM", "NFREE", "PSTRESS", "LOPTICS", "CSHIFT", "NBANDS"]);
        let is_metal = self.crystal.is_metal();
        let soft = if is_metal { ("1", "0.2") } else { ("0", "0.05") };
        let (way, steps, freedom, (filling, width)) = match task {
            Task::Relax => ("2", "100", "2", soft),
            Task::Cell => ("2", "100", "3", soft),
            Task::Energy | Task::Bands | Task::Optics => ("-1", "0", "2", ("0", "0.05")),
            Task::Dos => ("-1", "0", "2", ("-5", "0.05")),
            Task::Vibrations => ("6", "1", "2", soft),
            Task::Heat => ("0", "2000", "2", ("0", "0.05")),
        };
        self.set("ISMEAR", filling);
        self.set("SIGMA", width);
        self.set("IBRION", way);
        self.set("NSW", steps);
        self.set("ISIF", freedom);
        self.points = match task {
            Task::Bands => Points::Lines { count: 40 },
            _ => self.even_grid(task, quality),
        };
        self.has_points = true;
        match task {
            Task::Relax | Task::Cell => {}
            _ => self.remove(&["EDIFFG"]),
        }
        match task {
            Task::Dos => {
                self.set("LORBIT", "11");
                self.set("NEDOS", "2001");
                // The tetrahedra need some points in each direction.
                if self.points.total(&self.crystal) < 4 {
                    self.set("ISMEAR", "0");
                }
            }
            Task::Bands => {
                self.set("ICHARG", "11");
                self.set("LORBIT", "11");
            }
            Task::Optics => {
                self.set("LOPTICS", ".TRUE.");
                self.set("CSHIFT", "0.1");
                self.set("NEDOS", "2001");
                if let Some(bands) = self.bands_for_light() {
                    self.set("NBANDS", bands.to_string());
                }
            }
            Task::Vibrations => {
                self.set("POTIM", "0.015");
                self.set("NFREE", "2");
                // The short cut is not exact enough for such small forces.
                self.set("LREAL", ".FALSE.");
            }
            Task::Heat => {
                let has_light = self.crystal.kinds.iter().any(|kind| kind.number <= 2);
                self.set("POTIM", if has_light { "0.5" } else { "2" });
                self.set("TEBEG", "300");
                self.set("TEEND", "300");
                self.set("SMASS", "0");
                self.set("ISYM", "0");
            }
            _ => {}
        }
        for (tag, value) in self.tags_for(task, quality) {
            self.set(tag, value);
        }
    }

    /// Both files, for someone who has none yet.
    pub fn suggested(crystal: Crystal, potentials: Vec<Potential>) -> Setup {
        let mut incar = Incar::default();
        if !crystal.is_example {
            incar.set("SYSTEM", &crystal.formula(), "Calculation", "");
        }
        let points = Points::Other;
        let mut setup = Setup { incar, points, has_points: true, crystal, potentials, found: vec![] };
        setup.set("ENCUT", "520");
        setup.set("PREC", "Accurate");
        setup.set("EDIFF", "1E-05");
        setup.set("NELM", "100");
        setup.set("ALGO", "Normal");
        setup.set("LREAL", setup.usual_projection());
        setup.set_task(Task::Relax);
        if setup.crystal.may_be_magnetic() && !setup.crystal.is_example {
            setup.set_spins(true);
        }
        setup.set("LWAVE", ".FALSE.");
        setup.set("LCHARG", ".TRUE.");
        setup
    }

    /// Whether these are only the suggestions for an example, which nobody has changed.
    pub fn is_untouched(&self) -> bool {
        let mut fresh = Setup::suggested(Crystal::example(), self.potentials.clone());
        fresh.set_task(self.task());
        fresh.set_quality(self.quality().unwrap_or(Quality::Normal));
        let settings = |setup: &Setup| {
            let mut lines: Vec<_> = setup.incar.text().lines().map(str::to_owned).collect();
            lines.retain(|line| line.contains('='));
            lines.sort();
            lines
        };
        self.crystal.is_example && settings(self) == settings(&fresh)
    }

    pub fn set_functional(&mut self, name: &str) {
        let before = self.functional().to_owned();
        self.remove(&["GGA", "METAGGA", "LHFCALC", "HFSCREEN"]);
        let is_metal = self.crystal.is_metal();
        match name {
            "pbesol" => self.set("GGA", "PS"),
            "r2scan" | "mbj" => {
                self.set("METAGGA", if name == "mbj" { "MBJ" } else { "R2SCAN" });
                self.set("LASPH", ".TRUE.");
                self.set("ALGO", "All");
            }
            "hse" => {
                self.set("LHFCALC", ".TRUE.");
                self.set("HFSCREEN", "0.2");
                self.set("ALGO", if is_metal { "Damped" } else { "All" });
            }
            _ => {}
        }
        // What those needed goes when they go.
        if matches!(before.as_str(), "r2scan" | "mbj" | "hse") && matches!(name, "pbe" | "pbesol") {
            self.set("ALGO", "Normal");
        }
    }

    /// The largest distance of two neighboring k-points, in 1/Å.
    pub fn spacing(&self) -> Option<f64> {
        let Points::Grid { counts, .. } = &self.points else { return None };
        let along = (0..3).filter(|axis| !self.crystal.is_empty_along(*axis));
        along.map(|i| self.crystal.reciprocal[i].length() / counts[i] as f64).reduce(f64::max)
    }

    /// What decides how long it takes.
    pub fn work(&self) -> Work {
        let points = self.points.worked_out(&self.crystal);
        // Spins of any direction need matrices that are twice as large.
        let orbit = if self.has_orbit() { 2. } else { 1. };
        Work {
            cutoff: self.cutoff(),
            has_spins: self.has_spins() || self.has_orbit(),
            points,
            limit: self.number("EDIFF", 1e-4),
            most_rounds: self.number("NELM", 60.),
            functional: orbit
                * match self.functional() {
                    // A rough number. It grows with the k-points.
                    "hse" => 20. * (points as f64).sqrt(),
                    "r2scan" | "mbj" => 1.5,
                    _ => 1.,
                },
            steps: match self.task() {
                Task::Heat => self.number("NSW", 0.),
                // Each atom in three directions, less what the symmetry saves.
                Task::Vibrations if self.way() < 7 => {
                    3. * self.crystal.atoms() as f64 * self.number("NFREE", 2.).clamp(1., 4.)
                }
                Task::Relax | Task::Cell => {
                    steps_to_relax(self.number("EDIFFG", -0.02), self.number("NSW", 0.))
                }
                _ => 1.,
            },
        }
    }

    /// The same calculation as it is suggested.
    pub fn usual(&self) -> Setup {
        let mut usual = self.clone();
        usual.set_task(self.task());
        usual.set_quality(Quality::Normal);
        usual.set("NELM", self.usual_rounds());
        usual
    }

    pub fn points_text(&self) -> Option<String> {
        kpoints::write(&self.points, &self.crystal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poscar;

    const RUST: &str = "Fe2O3\n1\n5.03 0 0\n-2.515 4.356 0\n0 0 13.75\nFe O\n12 18\nDirect\n";

    fn rust() -> Crystal {
        let rows: String = (0..30).map(|i| format!("0 0 {}\n", i as f64 / 30.)).collect();
        poscar::read(&format!("{RUST}{rows}")).unwrap()
    }

    #[test]
    fn every_task_and_quality_is_recognized_again() {
        for crystal in [Crystal::example(), rust()] {
            let mut setup = Setup::suggested(crystal, vec![]);
            assert_eq!((setup.task(), setup.quality()), (Task::Relax, Some(Quality::Normal)));
            for (task, ..) in ALL {
                for (quality, ..) in QUALITIES {
                    setup.set_task(task);
                    setup.set_quality(quality);
                    assert_eq!(setup.task(), task);
                    // Bands and quick cells may have the same settings twice.
                    assert_eq!(setup.quality(), Some(quality), "{task:?}\n{}", setup.incar.text());
                }
            }
            // Nothing is left of a task that was tried.
            let before = Setup::suggested(setup.crystal.clone(), vec![]);
            let mut after = before.clone();
            after.set_task(Task::Heat);
            after.set_task(Task::Relax);
            let sorted = |setup: &Setup| {
                let mut lines: Vec<_> = setup.incar.text().lines().map(str::to_owned).collect();
                lines.retain(|line| !line.is_empty());
                lines.sort();
                lines
            };
            assert_eq!(sorted(&after), sorted(&before));
        }
    }

    #[test]
    fn suggestions_fit_the_material() {
        let setup = Setup::suggested(rust(), vec![]);
        assert_eq!(setup.incar.get("MAGMOM"), Some("12*5 18*0.6"));
        assert_eq!((setup.incar.get("SYSTEM"), setup.incar.get("ISMEAR")), (Some("Fe12O18"), Some("0")));
        let iron = Potential { symbol: "Fe".into(), cutoff: 267.882, electrons: 8. };
        let oxygen = Potential { symbol: "O".into(), cutoff: 400., electrons: 6. };
        let setup = Setup::suggested(rust(), vec![iron, oxygen]);
        assert_eq!(setup.incar.get("ENCUT"), Some("520"));
        let copper = "Cu\n3.61\n0 .5 .5\n.5 0 .5\n.5 .5 0\nCu\n1\nDirect\n0 0 0\n";
        let setup = Setup::suggested(poscar::read(copper).unwrap(), vec![]);
        assert_eq!((setup.incar.get("ISMEAR"), setup.incar.get("ISPIN")), (Some("1"), None));
        assert!(matches!(setup.points, Points::Grid { counts: [16, 16, 16], .. }), "{:?}", setup.points);
        // Nothing goes on between layers that are far apart.
        let layer = "C\n1\n2.46 0 0\n-1.23 2.13 0\n0 0 20\nC\n2\nDirect\n0 0 .5\n.333333 .666667 .5\n";
        let setup = Setup::suggested(poscar::read(layer).unwrap(), vec![]);
        assert!(matches!(setup.points, Points::Grid { counts: [_, _, 1], .. }), "{:?}", setup.points);
    }

    #[test]
    fn spins_and_shells() {
        let mut setup = Setup::suggested(rust(), vec![]);
        assert_eq!(setup.moment_order(), "same");
        setup.set_moments(true);
        assert!(setup.incar.get("MAGMOM").unwrap().starts_with("5 -5 5 -5"));
        assert_eq!(setup.moment_order(), "alternate");
        setup.set_hubbard(Some(4.));
        assert_eq!((setup.incar.get("LDAUL"), setup.incar.get("LDAUU")), (Some("2 -1"), Some("4 0")));
        assert_eq!(setup.hubbard(), Some(vec![4., 0.]));
        setup.set_hubbard(None);
        assert!(!setup.incar.text().contains("LDAU"));
        for name in ["hse", "r2scan", "mbj", "pbesol", "pbe"] {
            setup.set_functional(name);
            assert_eq!(setup.functional(), name);
        }
        assert_eq!(setup.incar.get("ALGO"), Some("Normal"));
    }

    #[test]
    fn effort_grows() {
        let setup = Setup::suggested(Crystal::example(), vec![]);
        let time = |tag: &str, value: &str| {
            let mut other = setup.clone();
            other.set(tag, value);
            other.work().effort().0 / setup.work().effort().0
        };
        assert!(time("ENCUT", "800") > 1.5 && time("ISPIN", "2") == 2. && time("EDIFF", "1E-08") > 1.2);
        assert_eq!(setup.usual().work().effort(), setup.work().effort());
    }

    #[test]
    fn spins_keep_their_order_with_spin_orbit_coupling() {
        let mut setup = Setup::suggested(rust(), vec![]);
        let before = setup.incar.get("MAGMOM").map(str::to_owned);
        setup.set_moments(true);
        setup.set_orbit(true);
        assert!(setup.incar.get("MAGMOM").unwrap().starts_with("0 0 5 0 0 -5"));
        assert_eq!((setup.moment_order(), setup.magnets().len()), ("alternate", 30));
        setup.set_moments(false);
        setup.set_orbit(false);
        assert_eq!(setup.incar.get("MAGMOM").map(str::to_owned), before);
        assert!(!setup.incar.text().contains("LSORBIT") && !setup.incar.text().contains("GGA_COMPAT"));
        // Otherwise VASP would start with a magnet at each atom.
        setup.set_spins(false);
        setup.set_orbit(true);
        assert_eq!(setup.incar.get("MAGMOM"), Some("90*0"));
        assert_eq!(setup.program().0, "vasp_ncl");
        setup.set_orbit(false);
        assert_eq!(setup.incar.get("MAGMOM"), None);
    }

    #[test]
    fn a_charge_takes_electrons_away() {
        let of = |symbol: &str, electrons| Potential { symbol: symbol.into(), cutoff: 400., electrons };
        let mut setup = Setup::suggested(rust(), vec![of("Fe", 8.), of("O", 6.)]);
        assert_eq!((setup.electrons(), setup.charge()), (Some(204.), Some(0.)));
        setup.set_charge(1.);
        assert_eq!((setup.incar.get("NELECT"), setup.charge()), (Some("203"), Some(1.)));
        setup.set_charge(0.);
        assert_eq!(setup.incar.get("NELECT"), None);
        // Nobody knows with the files for something else.
        setup.potentials.reverse();
        assert_eq!(setup.charge(), None);
    }

    #[test]
    fn each_element_has_its_own_u() {
        let mut setup = Setup::suggested(rust(), vec![]);
        setup.set_hubbard(Some(4.));
        setup.set_hubbard_of(1, 2.5);
        setup.set_hubbard_of(7, 9.);
        assert_eq!(setup.incar.get("LDAUU"), Some("4 2.5"));
    }

    #[test]
    fn gentle_mixing_and_thermostats_are_recognized_again() {
        let mut setup = Setup::suggested(rust(), vec![]);
        for way in ["gentle", "slow", "usual"] {
            setup.set_mixing(way);
            assert_eq!(setup.mixing(), way);
        }
        assert_eq!(setup.incar.get("NELM"), Some("100"));
        setup.set_task(Task::Heat);
        for way in ["langevin", "none", "nose"] {
            setup.set_thermostat(way);
            assert_eq!(setup.thermostat(), way);
        }
    }
}
