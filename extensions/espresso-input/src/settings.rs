//! What can be set, what is there now, and what is suggested.

use atomforge::Structure;
use calculation::{
    controls::written,
    crystal::{Crystal, tight_shell, usual_moment},
    effort::{Work, steps_to_relax},
    folder::Trouble,
    points::Points,
    task::{self, QUALITIES, Quality, Task},
};

use crate::{
    atoms::{self, EXAMPLE, Species},
    input::Input,
    kpoints,
    pseudo::{Kind, Pseudo},
    shelf::{Look, Shelf, USUAL},
};

/// One Ry in eV, and one Ry/bohr in eV/Å.
pub const RY: f64 = 13.605693;
pub const FORCE: f64 = 25.711043;
/// The unit of time of pw.x in fs.
pub const TIME: f64 = 0.048378;

/// The input and what it is about.
#[derive(Clone, Debug)]
pub struct Setup {
    pub input: Input,
    pub crystal: Crystal,
    pub species: Vec<Species>,
    /// The files that are there for each of them.
    pub offered: Vec<Vec<Pseudo>>,
    /// Another folder that has files for more of them.
    pub better_folder: Option<String>,
    /// Files that a structure could be taken from.
    pub found: Vec<String>,
    /// Why the structure cannot be read.
    pub trouble: Option<String>,
}

/// The list that a setting belongs to, and what is written behind it.
pub fn about(key: &str) -> (&'static str, &'static str) {
    match key {
        "calculation" => ("CONTROL", "what to do"),
        "prefix" => ("CONTROL", "name of the results"),
        "outdir" => ("CONTROL", "folder of the results"),
        "pseudo_dir" => ("CONTROL", "folder of the pseudopotentials"),
        "disk_io" => ("CONTROL", "what gets saved"),
        "tprnfor" => ("CONTROL", "print the forces"),
        "tstress" => ("CONTROL", "print the pressure"),
        "nstep" => ("CONTROL", "most steps for the atoms"),
        "dt" => ("CONTROL", "time step, in 0.0484 fs"),
        "etot_conv_thr" => ("CONTROL", "when the atoms are done, in Ry"),
        "forc_conv_thr" => ("CONTROL", "the same for forces, in Ry/bohr"),
        "ibrav" => ("SYSTEM", "0: the cell is given below"),
        "nat" => ("SYSTEM", "atoms"),
        "ntyp" => ("SYSTEM", "kinds of atoms"),
        "nbnd" => ("SYSTEM", "bands, also empty ones"),
        "ecutwfc" => ("SYSTEM", "cutoff for the waves, in Ry"),
        "ecutrho" => ("SYSTEM", "cutoff for the density, in Ry"),
        "occupations" => ("SYSTEM", "how levels are filled"),
        "smearing" => ("SYSTEM", "kind of smearing"),
        "degauss" => ("SYSTEM", "its width, in Ry"),
        "nspin" => ("SYSTEM", "2: electrons have spins"),
        "nosym" => ("SYSTEM", "no symmetry"),
        "input_dft" => ("SYSTEM", "functional"),
        "vdw_corr" => ("SYSTEM", "van der Waals correction"),
        "dftd3_version" => ("SYSTEM", "3: D3, 4: D3-BJ"),
        "assume_isolated" => ("SYSTEM", "a single layer"),
        "electron_maxstep" => ("ELECTRONS", "most steps for the electrons"),
        "conv_thr" => ("ELECTRONS", "when the electrons are done, in Ry"),
        "mixing_beta" => ("ELECTRONS", "how much of the new density is taken"),
        "diagonalization" => ("ELECTRONS", "how the electrons are found"),
        "ion_dynamics" => ("IONS", "how the atoms move"),
        "ion_temperature" => ("IONS", "keeps the temperature"),
        "tempw" => ("IONS", "temperature, in K"),
        "nraise" => ("IONS", "how gently, in steps"),
        "cell_dynamics" => ("CELL", "how the cell changes"),
        "cell_dofree" => ("CELL", "what of the cell may change"),
        "press" => ("CELL", "pressure, in kbar"),
        _ if key.starts_with("starting_magnetization") => ("SYSTEM", "from -1 to 1"),
        _ => ("SYSTEM", ""),
    }
}

/// A text as it has to be in the input.
fn quoted(value: &str) -> String {
    let is_plain = value.starts_with('.') && value.ends_with('.') && value.len() > 2
        || value.replace(['d', 'D'], "e").parse::<f64>().is_ok();
    if is_plain { value.into() } else { format!("'{value}'") }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}

impl Setup {
    /// Takes an input apart, and looks for the files that it names.
    pub fn read(input: Input, shelf: &mut Shelf) -> Result<Setup, Trouble> {
        let (crystal, trouble) = match atoms::crystal(&input) {
            Ok(crystal) => (crystal, None),
            Err(reason) => {
                let reason = reason.trim_end_matches('.');
                (Crystal::example(), Some(format!("The structure cannot be read: {reason}.")))
            }
        };
        let mut setup = Setup {
            input,
            crystal,
            species: vec![],
            offered: vec![],
            better_folder: None,
            found: vec![],
            trouble,
        };
        setup.refresh(shelf)?;
        Ok(setup)
    }

    /// Looks at the pseudopotentials again.
    pub fn refresh(&mut self, shelf: &mut Shelf) -> Result<(), Trouble> {
        self.species = atoms::species(&self.input);
        let folder = self.pseudo_folder();
        for one in &mut self.species {
            one.look = shelf.look(&folder, &one.file)?;
        }
        self.offered = self.species.iter().map(|one| shelf.all(&folder, &one.element)).collect();
        let is_missing = self.offered.iter().any(Vec::is_empty);
        let elements: Vec<_> = self.species.iter().map(|one| one.element.clone()).collect();
        self.better_folder = if is_missing { shelf.best(&elements) } else { None };
        self.better_folder = self.better_folder.take().filter(|better| *better != folder);
        Ok(())
    }

    /// Takes the best file for each kind that has none in the folder.
    pub fn choose_files(&mut self, shelf: &mut Shelf) -> Result<(), Trouble> {
        self.refresh(shelf)?;
        let mut all = self.species.clone();
        for (one, offered) in all.iter_mut().zip(&self.offered) {
            if one.look == Look::Missing {
                // The usual name if there is none, so that it is clear what to look for.
                let usual = || format!("{}.UPF", one.element);
                one.file = offered.first().map_or_else(usual, |pseudo| pseudo.file.clone());
            }
        }
        if all != self.species {
            atoms::write_species(&mut self.input, &all);
            self.refresh(shelf)?;
        }
        Ok(())
    }

    pub fn pseudo_folder(&self) -> String {
        self.input.get("pseudo_dir").unwrap_or(USUAL).to_owned()
    }

    pub fn set(&mut self, key: &str, value: impl AsRef<str>) {
        let (list, comment) = about(key);
        self.input.set(list, key, &quoted(value.as_ref()), comment);
    }

    fn remove(&mut self, keys: &[&str]) {
        keys.iter().for_each(|key| self.input.remove(key));
    }

    pub fn number(&self, key: &str, otherwise: f64) -> f64 {
        self.input.number(key).unwrap_or(otherwise)
    }

    /// A word in lowercase letters.
    pub fn word(&self, key: &str) -> String {
        self.input.get(key).unwrap_or_default().to_ascii_lowercase()
    }

    pub fn points(&self) -> Points {
        kpoints::read(&self.input, &self.crystal)
    }

    pub fn set_points(&mut self, points: &Points) {
        if let Some((option, rows)) = kpoints::write(points, &self.crystal) {
            self.input.set_card("K_POINTS", option, &rows);
        }
    }

    pub fn task(&self) -> Task {
        match self.word("calculation").as_str() {
            "relax" => Task::Relax,
            "vc-relax" => Task::Cell,
            "nscf" => Task::Dos,
            "bands" => Task::Bands,
            "md" | "vc-md" => Task::Heat,
            _ => Task::Energy,
        }
    }

    pub fn moves(&self) -> bool {
        matches!(self.task(), Task::Relax | Task::Cell | Task::Heat)
    }

    /// How levels are filled: `fixed`, one of the ways to smear, or tetrahedra.
    pub fn filling(&self) -> String {
        match self.word("occupations").as_str() {
            "" | "fixed" => "fixed".into(),
            "smearing" => match self.word("smearing").as_str() {
                "" | "gaussian" | "gauss" => "gaussian",
                "methfessel-paxton" | "m-p" | "mp" => "mp",
                "marzari-vanderbilt" | "cold" | "m-v" | "mv" => "cold",
                "fermi-dirac" | "f-d" | "fd" => "fd",
                other => return other.into(),
            }
            .into(),
            other => other.into(),
        }
    }

    pub fn is_smeared(&self) -> bool {
        self.word("occupations") == "smearing"
    }

    pub fn set_filling(&mut self, way: &str) {
        if way == "fixed" || way.starts_with("tetrahedra") {
            self.remove(&["smearing", "degauss"]);
            return self.set("occupations", way);
        }
        self.set("occupations", "smearing");
        self.set("smearing", way);
        if self.input.number("degauss").is_none_or(|width| width <= 0.) {
            self.set("degauss", self.usual_width());
        }
    }

    pub fn usual_width(&self) -> &'static str {
        if self.crystal.is_metal() { "0.02" } else { "0.004" }
    }

    /// What of the cell may change. Empty space must not shrink, so nothing may if it is all around.
    pub fn usual_freedom(&self) -> Option<&'static str> {
        match [0, 1, 2].map(|axis| self.crystal.is_empty_along(axis)) {
            [false, false, false] => Some("all"),
            [false, false, true] => Some("2Dxy"),
            [false, true, false] => Some("xz"),
            [true, false, false] => Some("yz"),
            [false, true, true] => Some("x"),
            [true, false, true] => Some("y"),
            [true, true, false] => Some("z"),
            [true, true, true] => None,
        }
    }

    /// The functional that the files were made for: PBE if any was, as it is the usual one.
    pub fn files_functional(&self) -> Option<&str> {
        let mut all = self.species.iter().filter_map(|one| one.look.known()).map(|p| p.functional.as_str());
        let first = all.next()?;
        Some(if all.any(|name| name == "PBE") { "PBE" } else { first })
    }

    pub fn has_spins(&self) -> bool {
        self.number("nspin", 1.) == 2.
    }

    /// `files`, `pbe`, `pbesol`, `hse`, or another one as it is written.
    pub fn functional(&self) -> String {
        match self.word("input_dft").as_str() {
            "" => "files".into(),
            "hse06" => "hse".into(),
            other => other.into(),
        }
    }

    /// The electrons in the cell, if all files say how many they have.
    pub fn electrons(&self) -> Option<f64> {
        let of = |one: &Species| Some(one.look.known()?.electrons * one.count as f64);
        let all = self.species.iter().map(of).sum::<Option<f64>>()?;
        (all > 0.).then(|| all - self.number("tot_charge", 0.))
    }

    /// How many bands are needed to see what is above the full ones.
    pub fn usual_bands(&self) -> Option<usize> {
        let full = (self.electrons()? / 2.).ceil() as usize;
        Some(full + (full * 3 / 10).max(4))
    }

    /// The largest cutoff that a file asks for, in Ry.
    pub fn needed_cutoff(&self) -> Option<f64> {
        let all = self.species.iter().filter_map(|one| one.look.known()).map(|pseudo| pseudo.waves);
        all.reduce(f64::max).filter(|cutoff| *cutoff > 0.)
    }

    /// In Ry.
    pub fn cutoff(&self) -> f64 {
        self.number("ecutwfc", self.needed_cutoff().unwrap_or(40.)).max(1.)
    }

    pub fn density_cutoff(&self) -> f64 {
        self.number("ecutrho", 4. * self.cutoff()).max(1.)
    }

    /// Whether all files are norm-conserving, which need no more than four times the cutoff for the density.
    fn is_soft(&self) -> bool {
        let mut known = self.species.iter().map(|one| one.look.known());
        !self.species.is_empty() && known.all(|p| p.is_some_and(|p| p.kind == Kind::NormConserving))
    }

    /// The least cutoff for the density that fits the files, in Ry.
    pub fn needed_density(&self) -> f64 {
        let times = if self.is_soft() { 4. } else { 8. };
        let asked = self.species.iter().filter_map(|one| one.look.known()).map(|pseudo| pseudo.density);
        asked.fold(times * self.cutoff(), f64::max)
    }

    /// The cutoff that is suggested, in Ry.
    pub fn cutoff_for(&self, quality: Quality) -> f64 {
        let index = quality as usize;
        let cutoff = match self.needed_cutoff() {
            Some(needed) => needed * [1., 1.2, 1.5][index],
            None if self.is_soft() => [60., 80., 100.][index],
            None => [40., 50., 70.][index],
        };
        (cutoff / 5. - 1e-6).ceil() * 5.
    }

    pub fn spacing_for(&self, task: Task, quality: Quality) -> f64 {
        task::spacing(task, quality, self.crystal.is_metal())
    }

    /// The largest distance of two neighboring k-points, in 1/Å.
    pub fn spacing(&self) -> Option<f64> {
        let Points::Grid { counts, .. } = self.points() else { return None };
        let along = (0..3).filter(|axis| !self.crystal.is_empty_along(*axis));
        along.map(|i| self.crystal.reciprocal[i].length() / counts[i] as f64).reduce(f64::max)
    }

    /// The settings that depend on the quality.
    fn tags_for(&self, task: Task, quality: Quality) -> Vec<(&'static str, String)> {
        let of = |values: [f64; 3]| written(values[quality as usize]);
        // Waves that were chosen for one cell have to be good for another.
        let is_low = task == Task::Cell && quality == Quality::Quick;
        let cutoff = self.cutoff_for(if is_low { Quality::Normal } else { quality });
        let mut other = self.clone();
        other.set("ecutwfc", written(cutoff));
        let mut tags = vec![
            ("ecutwfc", written(cutoff)),
            ("ecutrho", written((other.needed_density() / 10. - 1e-6).ceil() * 10.)),
            ("conv_thr", of([1e-6, 1e-8, 1e-10])),
        ];
        if matches!(task, Task::Relax | Task::Cell) {
            tags.push(("etot_conv_thr", of([1e-4, 1e-5, 1e-6])));
            tags.push(("forc_conv_thr", of([2e-3, 1e-3, 3e-4])));
        }
        tags
    }

    /// The quality that all settings together have, if they fit one.
    pub fn quality(&self) -> Option<Quality> {
        let (task, points) = (self.task(), self.points());
        let fits = |quality: Quality| {
            let same = |(key, value): &(&str, String)| {
                let wanted = value.parse::<f64>().unwrap_or(0.);
                self.input.number(key).is_some_and(|now| near(now, wanted))
            };
            self.tags_for(task, quality).iter().all(same)
                && match &points {
                    Points::Grid { counts, .. } => {
                        *counts == self.crystal.grid(self.spacing_for(task, quality))
                    }
                    _ => task == Task::Bands,
                }
        };
        QUALITIES.iter().map(|(quality, ..)| *quality).find(|quality| fits(*quality))
    }

    pub fn set_quality(&mut self, quality: Quality) {
        let task = self.task();
        for (key, value) in self.tags_for(task, quality) {
            self.set(key, value);
        }
        if let Points::Grid { has_gamma, shift, .. } = self.points() {
            let counts = self.crystal.grid(self.spacing_for(task, quality));
            self.set_points(&Points::Grid { has_gamma, counts, shift });
        }
    }

    pub fn even_grid(&self, task: Task, quality: Quality) -> Points {
        let counts = self.crystal.grid(self.spacing_for(task, quality));
        Points::Grid { has_gamma: true, counts, shift: [0.; 3] }
    }

    pub fn set_task(&mut self, task: Task) {
        let quality = self.quality().unwrap_or(Quality::Normal);
        self.remove(&["ion_dynamics", "ion_temperature", "tempw", "nraise", "dt", "nstep", "nosym", "nbnd"]);
        self.remove(&["cell_dynamics", "cell_dofree", "press", "etot_conv_thr", "forc_conv_thr"]);
        let (word, steps, way) = match task {
            Task::Relax => ("relax", "100", "bfgs"),
            Task::Cell => ("vc-relax", "100", "bfgs"),
            Task::Energy => ("scf", "", ""),
            Task::Dos => ("nscf", "", ""),
            Task::Bands => ("bands", "", ""),
            Task::Heat => ("md", "2000", "verlet"),
        };
        self.set("calculation", word);
        if !steps.is_empty() {
            self.set("nstep", steps);
            self.set("ion_dynamics", way);
        }
        let points = match task {
            Task::Bands => Points::Lines { count: 30 },
            _ => self.even_grid(task, quality),
        };
        self.set_points(&points);
        // The tetrahedra need some points in each direction.
        if task == Task::Dos && points.total(&self.crystal) >= 8 {
            self.set_filling("tetrahedra_opt");
        } else {
            self.set_filling(if self.crystal.is_metal() { "cold" } else { "gaussian" });
            self.set("degauss", self.usual_width());
        }
        match task {
            Task::Cell => {
                self.set("cell_dynamics", "bfgs");
                self.set("cell_dofree", self.usual_freedom().unwrap_or("all"));
            }
            Task::Dos | Task::Bands => {
                if let Some(bands) = self.usual_bands() {
                    self.set("nbnd", bands.to_string());
                }
            }
            Task::Heat => {
                let has_light = self.crystal.kinds.iter().any(|kind| kind.number <= 2);
                self.set("dt", if has_light { "10" } else { "20" });
                self.set("ion_temperature", "svr");
                self.set("tempw", "300");
                self.set("nraise", "50");
                self.set("nosym", ".true.");
            }
            _ => {}
        }
        self.input.remove_empty_list("IONS");
        self.input.remove_empty_list("CELL");
        for (key, value) in self.tags_for(task, quality) {
            self.set(key, value);
        }
    }

    /// An input for a structure, or for silicon if there is none yet.
    pub fn suggested(structure: Option<&Structure>, shelf: &mut Shelf) -> Result<Setup, Trouble> {
        let example = atoms::example();
        let title = if structure.is_none() { format!("{EXAMPLE}\n") } else { String::new() };
        let mut input = Input::new(&title);
        input.add_list("SYSTEM");
        input.add_list("ELECTRONS");
        input.add_list("CONTROL");
        atoms::set_structure(&mut input, structure.unwrap_or(&example));
        if structure.is_none() {
            input = Input::new(&format!("{title}{}", input.text()));
        }
        let mut setup = Setup::read(input, shelf)?;
        let elements: Vec<_> = setup.species.iter().map(|one| one.element.clone()).collect();
        let folder = shelf.best(&elements).unwrap_or_else(|| "./".into());
        let formula = if structure.is_none() { "Si2".into() } else { setup.crystal.formula() };
        setup.set("calculation", "relax");
        setup.set("prefix", formula);
        setup.set("outdir", "./out/");
        setup.set("pseudo_dir", folder);
        setup.choose_files(shelf)?;
        setup.set("electron_maxstep", "100");
        setup.set_task(Task::Relax);
        if setup.crystal.may_be_magnetic() && structure.is_some() {
            setup.set_spins(true);
        }
        Ok(setup)
    }

    pub fn set_spins(&mut self, on: bool) {
        self.set("nspin", if on { "2" } else { "1" });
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

    /// The part of the electrons that point the same way at first, if the element is often magnetic. It is
    /// something for the first one if none is.
    pub fn usual_magnetization(&self, index: usize) -> Option<f64> {
        let number = |one: &Species| atomforge::elements::atomic_number(&one.element);
        let moment = usual_moment(number(self.species.get(index)?));
        let has_magnet = self.species.iter().any(|one| usual_moment(number(one)) > 1.);
        if moment < 1. {
            return (!has_magnet && index == 0).then_some(0.2);
        }
        let electrons = self.species[index].look.known().map_or(10., |pseudo| pseudo.electrons);
        Some(((moment / electrons * 10.).round() / 10.).clamp(0.1, 1.))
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

    /// What decides how long it takes.
    pub fn work(&self) -> Work {
        let points = self.points().worked_out(&self.crystal);
        Work {
            cutoff: self.cutoff() * RY,
            has_spins: self.has_spins(),
            points,
            limit: self.number("conv_thr", 1e-6) * RY,
            most_rounds: self.number("electron_maxstep", 100.),
            // A rough number. It grows with the k-points.
            functional: if self.functional() == "hse" { 20. * (points as f64).sqrt() } else { 1. },
            steps: match self.task() {
                Task::Heat => self.number("nstep", 50.),
                Task::Relax | Task::Cell => {
                    let force = self.number("forc_conv_thr", 1e-3) * FORCE;
                    steps_to_relax(force, self.number("nstep", 50.))
                }
                _ => 1.,
            },
        }
    }

    /// The same calculation as it is suggested.
    pub fn usual(&self, quality: Quality) -> Setup {
        let mut usual = self.clone();
        usual.set_task(self.task());
        usual.set_quality(quality);
        usual.set("electron_maxstep", "100");
        usual
    }

    /// Whether this is only what was suggested for the example.
    pub fn is_untouched(&self, shelf: &mut Shelf) -> Result<bool, Trouble> {
        if !self.crystal.is_example {
            return Ok(false);
        }
        let mut fresh = Setup::suggested(None, shelf)?;
        fresh.set_task(self.task());
        fresh.set_quality(self.quality().unwrap_or(Quality::Normal));
        let lines = |setup: &Setup| {
            let mut lines: Vec<_> = setup.input.text().lines().map(|line| line.trim().to_owned()).collect();
            lines.retain(|line| !line.is_empty());
            lines.sort();
            lines
        };
        Ok(lines(self) == lines(&fresh))
    }
}
