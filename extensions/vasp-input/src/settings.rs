//! What can be set, what is there now, and what is suggested.

use crate::{
    crystal::{Crystal, Potential, tight_shell, usual_moment},
    incar::{ACCURACY, FILLING, Incar, MAGNETISM, MOTION, OUTPUT, PHYSICS, SPEED},
    kpoints::{self, Points},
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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    Relax,
    Cell,
    Energy,
    Dos,
    Bands,
    Heat,
}

pub const TASKS: [(Task, &str, &str); 6] = [
    (Task::Relax, "relax", "Relax the atoms"),
    (Task::Cell, "cell", "Relax atoms and cell"),
    (Task::Energy, "energy", "Energy only"),
    (Task::Dos, "dos", "Density of states"),
    (Task::Bands, "bands", "Band structure"),
    (Task::Heat, "md", "Molecular dynamics"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    Quick,
    Normal,
    Precise,
}

pub const QUALITIES: [(Quality, &str, &str); 3] = [
    (Quality::Quick, "quick", "Quick test"),
    (Quality::Normal, "normal", "Normal"),
    (Quality::Precise, "precise", "Precise"),
];

/// The group of a setting in the INCAR, and what is written behind it.
fn about(tag: &str) -> (&'static str, &'static str) {
    match tag {
        "ENCUT" => (ACCURACY, "finest waves, in eV"),
        "PREC" => (ACCURACY, "grids"),
        "EDIFF" => (ACCURACY, "when the electrons are done, in eV"),
        "NELM" => (ACCURACY, "most steps for the electrons"),
        "ALGO" => (ACCURACY, "how the electrons are found"),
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

/// A number as in an INCAR.
pub fn written(value: f64) -> String {
    let size = value.abs();
    if size > 0. && size < 0.001 {
        let power = (size.log10() + 1e-9).floor() as i32;
        format!("{}E-{:02}", (value / 10f64.powi(power) * 100.).round() / 100., -power)
    } else {
        format!("{}", (value * 1e6).round() / 1e6)
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}

/// The moments of a MAGMOM such as `2*5.0 4*0.6`.
pub fn moments(text: &str) -> Option<Vec<f64>> {
    let mut all = vec![];
    for word in text.split_whitespace() {
        let (count, value) = word.split_once('*').unwrap_or(("1", word));
        let count: usize = count.parse().ok().filter(|count| *count <= 100_000)?;
        all.extend(std::iter::repeat_n(value.parse::<f64>().ok()?, count));
    }
    Some(all)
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

    pub fn has_spins(&self) -> bool {
        self.number("ISPIN", 1.) == 2.
    }

    pub fn functional(&self) -> &str {
        let is = |tag: &str, value: &str| self.incar.get(tag).is_some_and(|v| v.eq_ignore_ascii_case(value));
        if self.incar.is_on("LHFCALC") == Some(true) {
            "hse"
        } else if is("METAGGA", "R2SCAN") {
            "r2scan"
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
                (_, 3..) => Task::Cell,
                _ => Task::Relax,
            }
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
        let spacing = match (quality, self.crystal.is_metal()) {
            (Quality::Quick, true) => 0.3,
            (Quality::Normal, true) => 0.2,
            (Quality::Precise, true) => 0.14,
            (Quality::Quick, false) => 0.45,
            (Quality::Normal, false) => 0.3,
            (Quality::Precise, false) => 0.22,
        };
        match task {
            Task::Dos => spacing / 1.6,
            Task::Heat => spacing * 1.8,
            _ => spacing,
        }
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
            ("EDIFF", of([1e-4, 1e-5, 1e-6])),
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

    pub fn set_task(&mut self, task: Task) {
        let quality = self.quality().unwrap_or(Quality::Normal);
        self.remove(&["TEBEG", "TEEND", "SMASS", "MDALGO", "POTIM", "ICHARG", "NEDOS", "ISYM"]);
        let is_metal = self.crystal.is_metal();
        let soft = if is_metal { ("1", "0.2") } else { ("0", "0.05") };
        let (way, steps, freedom, (filling, width)) = match task {
            Task::Relax => ("2", "100", "2", soft),
            Task::Cell => ("2", "100", "3", soft),
            Task::Energy | Task::Bands => ("-1", "0", "2", ("0", "0.05")),
            Task::Dos => ("-1", "0", "2", ("-5", "0.05")),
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
        let mut setup = Setup { incar, points, has_points: true, crystal, potentials };
        setup.set("ENCUT", "520");
        setup.set("PREC", "Accurate");
        setup.set("EDIFF", "1E-05");
        setup.set("NELM", "100");
        setup.set("ALGO", "Normal");
        setup.set("LREAL", if setup.crystal.atoms() > 30 { "Auto" } else { ".FALSE." });
        setup.set_task(Task::Relax);
        if setup.crystal.may_be_magnetic() && !setup.crystal.is_example {
            setup.set_spins(true);
        }
        setup.set("LWAVE", ".FALSE.");
        setup.set("LCHARG", ".TRUE.");
        setup
    }

    pub fn set_spins(&mut self, on: bool) {
        self.set("ISPIN", if on { "2" } else { "1" });
        if !on {
            self.remove(&["MAGMOM"]);
        } else if self.incar.get("MAGMOM").is_none() {
            self.set_moments(false);
        }
    }

    /// Lets the moments point the same way, or every second one the other.
    pub fn set_moments(&mut self, alternate: bool) {
        let mut words: Vec<String> = vec![];
        let mut is_up = true;
        for kind in &self.crystal.kinds {
            let moment = usual_moment(kind.number);
            if alternate && moment > 1. {
                for _ in 0..kind.count {
                    words.push(written(if is_up { moment } else { -moment }));
                    is_up = !is_up;
                }
            } else {
                words.push(format!("{}*{}", kind.count, written(moment)));
            }
        }
        self.set("MAGMOM", words.join(" "));
    }

    /// `same`, `alternate`, or `own` for others.
    pub fn moment_order(&self) -> &'static str {
        let now = self.incar.get("MAGMOM").unwrap_or_default();
        for (alternate, name) in [(false, "same"), (true, "alternate")] {
            let mut other = self.clone();
            other.set_moments(alternate);
            if moments(other.incar.get("MAGMOM").unwrap_or_default()) == moments(now) {
                return name;
            }
        }
        "own"
    }

    pub fn set_functional(&mut self, name: &str) {
        let before = self.functional().to_owned();
        self.remove(&["GGA", "METAGGA", "LHFCALC", "HFSCREEN"]);
        let is_metal = self.crystal.is_metal();
        match name {
            "pbesol" => self.set("GGA", "PS"),
            "r2scan" => {
                self.set("METAGGA", "R2SCAN");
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
        if matches!(before.as_str(), "r2scan" | "hse") && matches!(name, "pbe" | "pbesol") {
            self.set("ALGO", "Normal");
        }
    }

    /// The U of the elements with a tight shell, if it is on.
    pub fn hubbard(&self) -> Option<f64> {
        if self.incar.is_on("LDAU") != Some(true) {
            return None;
        }
        let values = self.incar.get("LDAUU").unwrap_or_default();
        Some(values.split_whitespace().filter_map(|word| word.parse().ok()).fold(0., f64::max))
    }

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

    /// The largest distance of two neighboring k-points, in 1/Å.
    pub fn spacing(&self) -> Option<f64> {
        let Points::Grid { counts, .. } = &self.points else { return None };
        let along = (0..3).filter(|axis| !self.crystal.is_empty_along(*axis));
        along.map(|i| self.crystal.reciprocal[i].length() / counts[i] as f64).reduce(f64::max)
    }

    /// How much work and memory it takes, compared with nothing in particular.
    pub fn effort(&self) -> (f64, f64) {
        let waves = self.cutoff().powf(1.5);
        let spins = if self.has_spins() { 2. } else { 1. };
        let points = self.points.worked_out(&self.crystal) as f64;
        let limit = self.number("EDIFF", 1e-4).abs().clamp(1e-12, 0.1);
        let rounds = (4. - limit.log10() * 2.).min(self.number("NELM", 60.).max(1.));
        let exact = match self.functional() {
            // A rough number. It grows with the k-points.
            "hse" => 20. * points.sqrt(),
            "r2scan" => 1.5,
            _ => 1.,
        };
        let steps = match self.task() {
            Task::Heat => self.number("NSW", 0.),
            Task::Relax | Task::Cell => {
                let wanted = self.number("EDIFFG", -0.02).abs().clamp(1e-4, 1.);
                (6. - 6. * wanted.log10()).min(self.number("NSW", 0.)).max(1.)
            }
            _ => 1.,
        };
        (waves * spins * points * rounds * exact * steps, waves * spins * points)
    }

    /// The same calculation as it is suggested.
    pub fn usual(&self) -> Setup {
        let mut usual = self.clone();
        usual.set_task(self.task());
        usual.set_quality(Quality::Normal);
        usual.set("NELM", "100");
        usual
    }

    pub fn points_text(&self) -> Option<String> {
        kpoints::write(&self.points, &self.crystal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST: &str = "Fe2O3\n1\n5.03 0 0\n-2.515 4.356 0\n0 0 13.75\nFe O\n12 18\nDirect\n";

    fn rust() -> Crystal {
        let rows: String = (0..30).map(|i| format!("0 0 {}\n", i as f64 / 30.)).collect();
        Crystal::read(&format!("{RUST}{rows}")).unwrap()
    }

    #[test]
    fn every_task_and_quality_is_recognized_again() {
        for crystal in [Crystal::example(), rust()] {
            let mut setup = Setup::suggested(crystal, vec![]);
            assert_eq!((setup.task(), setup.quality()), (Task::Relax, Some(Quality::Normal)));
            for (task, ..) in TASKS {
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
        let setup = Setup::suggested(Crystal::read(copper).unwrap(), vec![]);
        assert_eq!((setup.incar.get("ISMEAR"), setup.incar.get("ISPIN")), (Some("1"), None));
        assert!(matches!(setup.points, Points::Grid { counts: [16, 16, 16], .. }), "{:?}", setup.points);
        // Nothing goes on between layers that are far apart.
        let layer = "C\n1\n2.46 0 0\n-1.23 2.13 0\n0 0 20\nC\n2\nDirect\n0 0 .5\n.333333 .666667 .5\n";
        let setup = Setup::suggested(Crystal::read(layer).unwrap(), vec![]);
        assert!(matches!(setup.points, Points::Grid { counts: [_, _, 1], .. }), "{:?}", setup.points);
    }

    #[test]
    fn spins_and_shells() {
        let mut setup = Setup::suggested(rust(), vec![]);
        assert_eq!(setup.moment_order(), "same");
        setup.set_moments(true);
        assert!(setup.incar.get("MAGMOM").unwrap().starts_with("5 -5 5 -5"));
        assert_eq!(setup.moment_order(), "alternate");
        assert_eq!(moments("2*5.0 -1 3*0"), Some(vec![5., 5., -1., 0., 0., 0.]));
        assert_eq!(moments("2*x"), None);
        setup.set_hubbard(Some(4.));
        assert_eq!((setup.incar.get("LDAUL"), setup.incar.get("LDAUU")), (Some("2 -1"), Some("4 0")));
        assert_eq!(setup.hubbard(), Some(4.));
        setup.set_hubbard(None);
        assert!(!setup.incar.text().contains("LDAU"));
        for name in ["hse", "r2scan", "pbesol", "pbe"] {
            setup.set_functional(name);
            assert_eq!(setup.functional(), name);
        }
        assert_eq!(setup.incar.get("ALGO"), Some("Normal"));
        assert_eq!([1e-5, 0.02, 520., -0.05].map(written), ["1E-05", "0.02", "520", "-0.05"]);
    }

    #[test]
    fn effort_grows() {
        let setup = Setup::suggested(Crystal::example(), vec![]);
        let time = |tag: &str, value: &str| {
            let mut other = setup.clone();
            other.set(tag, value);
            other.effort().0 / setup.effort().0
        };
        assert!(time("ENCUT", "800") > 1.5 && time("ISPIN", "2") == 2. && time("EDIFF", "1E-08") > 1.2);
        assert_eq!(setup.usual().effort(), setup.effort());
    }
}
