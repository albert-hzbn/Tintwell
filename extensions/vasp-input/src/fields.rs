//! The form: its fields, what happens when one changes, and what each one does in plain words.

use extension::form::{Control, Details, Field, Form, Group, Ink, Meter, Note, Range};

use crate::{
    draw::{self, Shown},
    kpoints::Points,
    settings::{QUALITIES, Quality, Setup, TASKS, Task, moments, written},
};

/// What happens when a value was typed that makes no sense: the field, the value, and why.
pub type Wrong = (String, String, String);

fn options(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter().map(|(value, name)| (value.to_string(), name.to_string())).collect()
}

fn range(from: f64, to: f64, step: f64, unit: &str, good: (f64, f64)) -> Control {
    Control::Number(Range { from, to, step, is_power: false, unit: unit.into(), good: Some(good) })
}

fn powers(from: f64, to: f64, step: f64, unit: &str, good: (f64, f64)) -> Control {
    Control::Number(Range { from, to, step, is_power: true, unit: unit.into(), good: Some(good) })
}

/// Adds the value that is set if it is none of the usual ones, so that the form does not hide it.
fn with_own(mut all: Vec<(String, String)>, value: &str) -> Control {
    if !all.iter().any(|(option, _)| option == value) {
        all.push((value.to_owned(), if value == "own" { "Your own".into() } else { value.to_owned() }));
    }
    Control::Choice(all)
}

struct Maker<'a> {
    setup: &'a Setup,
}

impl Maker<'_> {
    fn field(
        &self,
        id: &str,
        name: &str,
        hint: &str,
        control: Control,
        value: String,
        is_set: bool,
    ) -> Field {
        let tag = if id.chars().all(|c| c.is_ascii_uppercase()) { id } else { "" };
        Field {
            id: id.into(),
            name: name.into(),
            tag: tag.into(),
            hint: hint.into(),
            control,
            value,
            is_set,
            problem: problem(self.setup, id).unwrap_or_default(),
        }
    }

    fn number(&self, tag: &str, name: &str, hint: &str, otherwise: f64, control: Control) -> Field {
        let value = match (self.setup.incar.number(tag), self.setup.incar.get(tag)) {
            (Some(value), _) => written(value),
            (None, Some(text)) => text.to_owned(),
            (None, None) => written(otherwise),
        };
        self.field(tag, name, hint, control, value, self.setup.incar.get(tag).is_some())
    }

    /// One of some values, where `canonical` is how the current one is called among them.
    fn choice(&self, tag: &str, name: &str, hint: &str, all: &[(&str, &str)], canonical: String) -> Field {
        let control = with_own(options(all), &canonical);
        self.field(tag, name, hint, control, canonical, self.setup.incar.get(tag).is_some())
    }

    fn switch(&self, tag: &str, name: &str, hint: &str, otherwise: bool) -> Field {
        let on = self.setup.incar.is_on(tag).unwrap_or(otherwise);
        let value = if on { "on" } else { "off" };
        self.field(tag, name, hint, Control::Switch, value.into(), self.setup.incar.get(tag).is_some())
    }
}

fn algorithm(setup: &Setup) -> String {
    let word = setup.incar.get("ALGO").unwrap_or("Normal");
    let lower = word.to_ascii_lowercase();
    let known = [("n", "Normal"), ("v", "VeryFast"), ("f", "Fast"), ("a", "All"), ("d", "Damped")];
    let found = known.iter().find(|(first, _)| lower.starts_with(first));
    found.map_or(word.to_owned(), |(_, name)| name.to_string())
}

fn precision(setup: &Setup) -> String {
    let word = setup.incar.get("PREC").unwrap_or("Normal");
    match word.to_ascii_lowercase().chars().next() {
        Some('a') => "Accurate".into(),
        Some('n') => "Normal".into(),
        _ => word.to_owned(),
    }
}

/// Whether projectors only count near the atoms.
fn is_near(setup: &Setup) -> Option<bool> {
    match setup.incar.get("LREAL").unwrap_or("F").trim_start_matches('.').chars().next()? {
        'F' | 'f' => Some(false),
        'A' | 'a' => Some(true),
        _ => None,
    }
}

pub fn groups(setup: &Setup) -> Vec<Group> {
    let make = Maker { setup };
    let task = setup.task();
    let mut groups = vec![];
    let mut add = |name: &str, fields: Vec<Field>| groups.push(Group { name: name.into(), fields });

    let tasks = TASKS.map(|(_, id, name)| (id, name));
    let now = TASKS.iter().find(|(one, ..)| *one == task).map_or("relax", |(_, id, _)| id);
    let qualities = QUALITIES.map(|(_, id, name)| (id, name));
    let quality = setup.quality();
    let quality = QUALITIES.iter().find(|(one, ..)| Some(*one) == quality).map_or("own", |(_, id, _)| id);
    add(
        "What to calculate",
        vec![
            make.field(
                "task",
                "Task",
                "Sets everything below to what this needs",
                Control::Choice(options(&tasks)),
                now.into(),
                true,
            ),
            make.field(
                "quality",
                "Quality",
                "Sets the cutoff, the k-points and the limits together",
                with_own(options(&qualities), quality),
                quality.into(),
                true,
            ),
        ],
    );

    let needed = setup.needed_cutoff();
    let good = needed.map_or((450., 620.), |needed| (needed * 1.25, needed * 1.6));
    let mut points = vec![];
    match &setup.points {
        Points::Grid { counts, has_gamma, .. } => {
            let spacing = setup.spacing().unwrap_or(0.3);
            let usual = setup.spacing_for(task, Quality::Normal);
            let control = Control::Number(Range {
                from: 0.8,
                to: 0.08,
                step: 0.02,
                unit: "1/Å".into(),
                good: Some((usual * 0.7, usual * 1.1)),
                ..Default::default()
            });
            let value = format!("{spacing:.2}");
            points.push(make.field(
                "spacing",
                "Distance of the k-points",
                "To the right: a finer grid in all directions",
                control,
                value,
                setup.has_points,
            ));
            let usual = setup.crystal.grid(usual);
            for (axis, count) in counts.iter().enumerate() {
                let good = (usual[axis] as f64, (usual[axis] as f64 * 1.5).ceil());
                points.push(make.field(
                    &format!("k{}", axis + 1),
                    ["Along the first edge", "Along the second edge", "Along the third edge"][axis],
                    if setup.crystal.is_empty_along(axis) { "Empty space: one is enough" } else { "" },
                    range(1., 24., 1., "", good),
                    count.to_string(),
                    setup.has_points,
                ));
            }
            points.push(make.field(
                "center",
                "Center of the grid",
                "Whether a point is always at Γ, the middle of the zone",
                Control::Choice(options(&[("gamma", "At Γ"), ("around", "Monkhorst-Pack")])),
                if *has_gamma { "gamma" } else { "around" }.into(),
                setup.has_points,
            ));
        }
        Points::Lines { count } => points.push(make.field(
            "line",
            "Points on each line",
            "More make the curves of the bands smoother",
            range(5., 100., 5., "", (20., 60.)),
            count.to_string(),
            setup.has_points,
        )),
        Points::Other => points.push(make.field(
            "own-points",
            "K-points",
            "KPOINTS was written by hand. A grid would replace it",
            Control::Choice(options(&[("own", "Keep them"), ("grid", "Use an even grid")])),
            "own".into(),
            true,
        )),
    }
    add("K-points (KPOINTS)", points);

    add(
        "Accuracy",
        vec![
            make.number(
                "ENCUT",
                "Energy cutoff",
                "How fine the waves are that orbitals are made of",
                setup.cutoff(),
                range(200., 900., 10., "eV", good),
            ),
            make.choice(
                "PREC",
                "Grids",
                "How dense the grid in space is",
                &[("Normal", "Normal"), ("Accurate", "Accurate")],
                precision(setup),
            ),
            make.number(
                "EDIFF",
                "Limit for the electrons",
                "Done when the energy changes less than this",
                1e-4,
                powers(1e-2, 1e-9, 1., "eV", (1e-5, 1e-7)),
            ),
            make.number(
                "NELM",
                "Most steps for the electrons",
                "Gives up after so many",
                60.,
                range(20., 300., 10., "", (60., 200.)),
            ),
            make.choice(
                "ALGO",
                "Way to the electrons",
                "Careful or fast",
                &[
                    ("Normal", "Normal"),
                    ("Fast", "Fast"),
                    ("VeryFast", "Very fast"),
                    ("All", "All"),
                    ("Damped", "Damped"),
                ],
                algorithm(setup),
            ),
            make.choice(
                "LREAL",
                "Projection",
                "A short cut for large cells",
                &[(".FALSE.", "Exact"), ("Auto", "Near the atoms (fast)")],
                match is_near(setup) {
                    Some(true) => "Auto".into(),
                    Some(false) => ".FALSE.".into(),
                    None => setup.incar.get("LREAL").unwrap_or_default().to_owned(),
                },
            ),
        ],
    );

    let smearing = setup.number("ISMEAR", 1.) as i32;
    let mut filling = vec![make.choice(
        "ISMEAR",
        "Edge between full and empty",
        "Depends on whether it is a metal",
        &[
            ("0", "Gauss (always safe)"),
            ("1", "Metals"),
            ("-5", "Tetrahedra (exact energies)"),
            ("-1", "Fermi (real heat)"),
        ],
        smearing.to_string(),
    )];
    if smearing != -5 {
        let good = if smearing > 0 { (0.1, 0.2) } else { (0.03, 0.1) };
        let control = range(0.01, 0.5, 0.01, "eV", good);
        filling.push(make.number("SIGMA", "Width of the edge", "Soft edges converge faster", 0.2, control));
    }
    add("Filling of the levels", filling);

    let mut magnetism = vec![make.field(
        "ISPIN",
        "Spins",
        "Lets electrons with different spins differ",
        Control::Switch,
        if setup.has_spins() { "on" } else { "off" }.into(),
        setup.incar.get("ISPIN").is_some(),
    )];
    if setup.has_spins() {
        let order = setup.moment_order();
        let all = [("same", "All the same way"), ("alternate", "Every second one down")];
        magnetism.push(make.field(
            "order",
            "Order at the start",
            "It finds the magnet that is nearest to this",
            with_own(options(&all), order),
            order.into(),
            true,
        ));
        let text = setup.incar.get("MAGMOM").unwrap_or_default().to_owned();
        let hint = "In the order of POSCAR. 4*0.6 stands for four atoms";
        let is_set = !text.is_empty();
        magnetism.push(make.field("MAGMOM", "Moments", hint, Control::Words, text, is_set));
    }
    add("Magnetism", magnetism);

    let functional = setup.functional().to_owned();
    let all = [("pbe", "PBE"), ("pbesol", "PBEsol"), ("r2scan", "r²SCAN"), ("hse", "HSE06")];
    let mut physics = vec![
        make.field(
            "functional",
            "Functional",
            "How electrons avoid each other",
            with_own(options(&all), &functional),
            functional,
            true,
        ),
        make.choice(
            "IVDW",
            "Van der Waals forces",
            "For layers, molecules and surfaces",
            &[("0", "None"), ("11", "D3"), ("12", "D3-BJ")],
            (setup.number("IVDW", 0.) as i64).to_string(),
        ),
    ];
    let has_tight = setup.crystal.kinds.iter().any(|kind| crate::crystal::tight_shell(kind.number).is_some());
    if has_tight || setup.hubbard().is_some() {
        physics.push(make.switch("LDAU", "Hubbard U", "Keeps d and f electrons at their atoms", false));
    }
    if let Some(energy) = setup.hubbard() {
        let control = range(0., 10., 0.5, "eV", (2., 6.));
        physics.push(make.field("LDAUU", "Size of U", "How strongly", control, written(energy), true));
    }
    add("Physics", physics);

    if setup.moves() {
        let is_hot = task == Task::Heat;
        let mut motion = vec![];
        if !is_hot {
            motion.push(make.choice(
                "IBRION",
                "Way to the best places",
                "How the atoms follow the forces",
                &[("2", "Careful (CG)"), ("1", "Fast, near the end (RMM)"), ("3", "With friction")],
                setup.way().to_string(),
            ));
        }
        let steps = match is_hot {
            true => range(500., 20000., 500., "", (2000., 20000.)),
            false => range(0., 300., 10., "", (50., 200.)),
        };
        motion.push(make.number("NSW", "Most steps of the atoms", "Stops after so many", 0., steps));
        if is_hot {
            motion.push(make.number(
                "TEBEG",
                "Temperature",
                "How strongly the atoms move",
                0.,
                range(0., 3000., 50., "K", (100., 1500.)),
            ));
        } else {
            let all = [
                ("2", "Atoms"),
                ("4", "Atoms and shape"),
                ("3", "Atoms, shape and size"),
                ("7", "Size only"),
            ];
            let now = setup.freedom().to_string();
            motion.push(make.choice("ISIF", "What may change", "The atoms, or the cell too", &all, now));
            motion.push(make.number(
                "EDIFFG",
                "Limit for the forces",
                "Done when all are smaller. Negative: a force",
                setup.number("EDIFF", 1e-4) * 10.,
                range(-0.1, -0.005, 0.005, "eV/Å", (-0.03, -0.01)),
            ));
        }
        let (name, control) = match is_hot {
            true => ("Time of a step", range(0.25, 5., 0.25, "fs", (0.5, 2.))),
            false => ("Size of a step", range(0.05, 1.5, 0.05, "", (0.2, 0.6))),
        };
        motion.push(make.number("POTIM", name, "Too large ones jump over the best place", 0.5, control));
        add("Motion of the atoms", motion);
    }

    let mut output = vec![make.field(
        "LORBIT",
        "States of each atom",
        "Which atoms and shells the levels belong to",
        Control::Switch,
        if setup.number("LORBIT", 0.) >= 10. { "on" } else { "off" }.into(),
        setup.incar.get("LORBIT").is_some(),
    )];
    if task == Task::Dos {
        let control = range(301., 5001., 100., "", (1501., 5001.));
        output.push(make.number("NEDOS", "Points of the states", "More show sharper peaks", 301., control));
    }
    output.push(make.switch("LWAVE", "Keep the orbitals", "WAVECAR, large. To go on later", true));
    output.push(make.switch("LCHARG", "Keep the density", "CHGCAR. Bands need it later", true));
    add("Output", output);

    add(
        "Speed",
        vec![
            make.number(
                "KPAR",
                "Groups for k-points",
                "Needs more memory",
                1.,
                range(1., 16., 1., "", (1., (setup.points.worked_out(&setup.crystal) as f64).clamp(1., 8.))),
            ),
            make.number(
                "NCORE",
                "Cores on each band",
                "Often about the square root of all cores",
                1.,
                range(1., 32., 1., "", (2., 8.)),
            ),
        ],
    );
    groups
}

/// What is wrong or risky about a setting.
fn problem(setup: &Setup, id: &str) -> Option<String> {
    let task = setup.task();
    let is_metal = setup.crystal.is_metal();
    let is_grid = matches!(setup.points, Points::Grid { .. });
    let few = setup.points.total(&setup.crystal) < 4;
    let smearing = setup.number("ISMEAR", 1.) as i32;
    let text = match id {
        "ENCUT" => match setup.needed_cutoff() {
            Some(needed) if setup.cutoff() < needed - 0.5 => {
                format!("POTCAR asks for at least {needed:.0} eV")
            }
            Some(needed) if task == Task::Cell && setup.cutoff() < needed * 1.29 => {
                format!("A cell that changes needs about {:.0} eV", (needed * 0.13).ceil() * 10.)
            }
            None if setup.cutoff() < 300. => "Too low for most elements".into(),
            None if task == Task::Cell && setup.cutoff() < 500. => {
                "A cell that changes needs more, about 520 eV".into()
            }
            _ => return None,
        },
        "EDIFF" if setup.number("EDIFF", 1e-4) > 1.1e-4 => "Forces and energies will be rough".into(),
        "ISMEAR" if smearing == -5 && few && is_grid => "Tetrahedra need at least 4 k-points".into(),
        "ISMEAR" if smearing == -5 && !is_grid => "Tetrahedra need an even grid, not lines".into(),
        "ISMEAR" if smearing == -5 && is_metal && setup.moves() => {
            "Forces in metals are wrong with tetrahedra. Use “Metals”".into()
        }
        "ISMEAR" if smearing > 0 && !is_metal && !setup.crystal.is_example => {
            "Only right for metals. If this has a gap, use “Gauss”".into()
        }
        "SIGMA" if smearing >= 0 && setup.number("SIGMA", 0.2) > if smearing > 0 { 0.25 } else { 0.11 } => {
            "So soft an edge changes the energies".into()
        }
        "ISPIN" if !setup.has_spins() && setup.crystal.may_be_magnetic() && !setup.crystal.is_example => {
            "This has elements that are often magnetic".into()
        }
        "MAGMOM" => {
            let text = setup.incar.get("MAGMOM").filter(|text| !text.ends_with('\\'))?;
            match moments(text) {
                None => "Only numbers such as 5 or 4*0.6".into(),
                Some(all) if !setup.crystal.is_example && all.len() != setup.crystal.atoms() => {
                    format!("{} moments for {} atoms", all.len(), setup.crystal.atoms())
                }
                _ => return None,
            }
        }
        "center" => match setup.points {
            Points::Grid { has_gamma: false, .. }
                if matches!(
                    setup.crystal.lattice(),
                    crate::crystal::Lattice::Hexagonal | crate::crystal::Lattice::FaceCentered
                ) =>
            {
                "This lattice needs its grid at Γ, or its symmetry gets lost".into()
            }
            _ => return None,
        },
        "ALGO" if setup.functional() == "hse" && algorithm(setup).contains("Fast") => {
            "HSE06 does not work with this. Use “All” or “Damped”".into()
        }
        "functional" if task == Task::Bands && matches!(setup.functional(), "hse" | "r2scan") => {
            "Bands from a kept density only work with PBE and PBEsol".into()
        }
        "LREAL" if is_near(setup) == Some(true) && setup.crystal.atoms() < 10 => {
            "Not exact, and no faster for so few atoms".into()
        }
        "IBRION" if setup.way() == 0 => return None,
        "POTIM" if task == Task::Heat && setup.number("POTIM", 0.5) > 3. => {
            "Atoms move too far in so long a step".into()
        }
        "EDIFFG" if setup.number("EDIFFG", 0.) > 0. => {
            "Positive: it looks at the energy, not at the forces".into()
        }
        "LCHARG" if task == Task::Energy && setup.incar.is_on("LCHARG") == Some(false) => {
            "Bands cannot follow without CHGCAR".into()
        }
        _ => return None,
    };
    Some(text)
}

/// Changes a field. An empty value takes the setting out.
pub fn apply(setup: &mut Setup, id: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.contains(['\n', '#', '!', ';', '=']) {
        return Err("Only the value itself".into());
    }
    let count = |most: usize| -> Result<usize, String> {
        let count = value.parse::<f64>().map_err(|_| "This has to be a number".to_owned())?;
        if !(1. ..=most as f64).contains(&count) {
            return Err(format!("From 1 to {most}"));
        }
        Ok(count.round() as usize)
    };
    let number = || -> Result<f64, String> {
        let number = value.replace(['d', 'D'], "e").parse::<f64>().ok().filter(|v| v.is_finite());
        number.ok_or_else(|| "This has to be a number".to_owned())
    };
    match id {
        "task" => {
            let task = TASKS.iter().find(|(_, id, _)| *id == value).ok_or("There is no such task")?;
            setup.set_task(task.0);
        }
        "quality" => {
            if let Some((quality, ..)) = QUALITIES.iter().find(|(_, id, _)| *id == value) {
                setup.set_quality(*quality);
            }
        }
        "spacing" => {
            let spacing = number()?;
            if !(0.02..=5.).contains(&spacing) {
                return Err("From 0.02 to 5".into());
            }
            let grid = setup.crystal.grid(spacing);
            if let Points::Grid { counts, .. } = &mut setup.points {
                *counts = grid;
            }
            setup.has_points = true;
        }
        "k1" | "k2" | "k3" => {
            let (axis, count) = (id.as_bytes()[1] - b'1', count(100)?);
            if let Points::Grid { counts, .. } = &mut setup.points {
                counts[axis as usize] = count;
            }
            setup.has_points = true;
        }
        "center" => {
            if let Points::Grid { has_gamma, .. } = &mut setup.points {
                *has_gamma = value == "gamma";
            }
            setup.has_points = true;
        }
        "line" => {
            setup.points = Points::Lines { count: count(1000)? };
            setup.has_points = true;
        }
        "own-points" => {
            if value == "grid" {
                let task = setup.task();
                setup.points = setup.even_grid(task, Quality::Normal);
                setup.has_points = true;
            }
        }
        "ISPIN" => setup.set_spins(value == "on"),
        "order" => {
            if value != "own" {
                setup.set_moments(value == "alternate");
            }
        }
        "functional" => {
            if value != "other" {
                setup.set_functional(value);
            }
        }
        "LDAU" => setup.set_hubbard((value == "on").then_some(4.)),
        "LDAUU" => {
            let energy = number()?;
            if !(0. ..=20.).contains(&energy) {
                return Err("From 0 to 20".into());
            }
            setup.set_hubbard(Some(energy));
        }
        "LORBIT" => setup.set("LORBIT", if value == "on" { "11" } else { "0" }),
        "LWAVE" | "LCHARG" => setup.set(id, if value == "on" { ".TRUE." } else { ".FALSE." }),
        "MAGMOM" if !value.is_empty() => {
            if moments(value).is_none() {
                return Err("Only numbers such as 5 or 4*0.6".into());
            }
            setup.set(id, value);
        }
        "TEBEG" if !value.is_empty() => {
            if number()? < 0. {
                return Err("It cannot be colder than 0 K".into());
            }
            // Both ends, or it would heat up or cool down.
            setup.set("TEBEG", value);
            setup.set("TEEND", value);
        }
        "ENCUT" | "EDIFF" | "SIGMA" | "POTIM" | "EDIFFG" if !value.is_empty() => {
            let number = number()?;
            if id != "EDIFFG" && number <= 0. {
                return Err("This has to be more than 0".into());
            }
            setup.set(id, value);
        }
        "NELM" | "KPAR" | "NCORE" | "NEDOS" if !value.is_empty() => {
            let count = count(1_000_000)?;
            setup.set(id, count.to_string());
        }
        "NSW" if !value.is_empty() => {
            let steps = number()?;
            if !(0. ..=1e7).contains(&steps) {
                return Err("0 or more".into());
            }
            setup.set(id, (steps.round() as i64).to_string());
        }
        _ if value.is_empty() => setup.incar.remove(id),
        _ => setup.set(id, value),
    }
    Ok(())
}

/// The same as a word when it is not much different.
fn compared(times: f64) -> (String, Ink) {
    let text = match times {
        t if t > 1e4 => "more than 10,000 ×".to_owned(),
        t if t >= 10. => format!("{t:.0} × the suggested"),
        t if t > 1.15 => format!("{t:.1} × the suggested"),
        t if t > 0.87 => "as suggested".to_owned(),
        t if t > 0.01 => format!("{:.0} % of the suggested", t * 100.),
        _ => "nearly none".to_owned(),
    };
    let ink = match times {
        t if t > 8. => Ink::Bad,
        t if t > 2. => Ink::Careful,
        _ => Ink::Good,
    };
    (text, ink)
}

fn meters(setup: &Setup) -> Vec<Meter> {
    let usual = setup.usual();
    let ((time, memory), (usual_time, usual_memory)) = (setup.effort(), usual.effort());
    let meter = |name: &str, times: f64| {
        let (label, color) = compared(times);
        let part = (0.5 + times.max(1e-9).log10() / 4.).clamp(0.03, 1.) as f32;
        Meter { name: name.into(), part, label, color }
    };
    // How near each of the limits is to the suggested one. The worst counts, as errors add up.
    let waves = setup.cutoff() / usual.cutoff();
    let points = match (setup.spacing(), usual.spacing()) {
        (Some(now), Some(usual)) => usual / now,
        _ => 1.,
    };
    let limit = setup.number("EDIFF", 1e-4).abs().max(1e-12).log10() / usual.number("EDIFF", 1e-5).log10();
    let worst = waves.min(points.powf(0.6)).min(limit);
    let (label, color) = match worst {
        w if w > 1.08 => ("better than most need", Ink::Good),
        w if w > 0.93 => ("good for most work", Ink::Good),
        w if w > 0.75 => ("for tests", Ink::Careful),
        _ => ("not to be trusted", Ink::Bad),
    };
    let accuracy = Meter {
        name: "Accuracy".into(),
        part: ((worst - 0.45) / 0.8).clamp(0.05, 1.) as f32,
        label: label.into(),
        color,
    };
    vec![accuracy, meter("Time", time / usual_time), meter("Memory", memory / usual_memory)]
}

/// About how large WAVECAR and CHGCAR get, in MB.
fn sizes(setup: &Setup) -> (f64, f64) {
    let volume = setup.crystal.volume();
    let reach = (setup.cutoff() / 3.81).sqrt();
    let waves = volume * reach.powi(3) / (6. * std::f64::consts::PI.powi(2));
    let of = |kind: &crate::crystal::Kind| {
        let known = setup.potentials.iter().find(|p| p.symbol == kind.symbol).map(|p| p.electrons);
        kind.count as f64 * known.unwrap_or(8.)
    };
    let electrons: f64 = setup.crystal.kinds.iter().map(of).sum();
    let bands = electrons / 2. + setup.crystal.atoms() as f64 / 2.;
    let spins = if setup.has_spins() { 2. } else { 1. };
    let points = setup.points.worked_out(&setup.crystal) as f64;
    // Eight bytes for each wave, and eighteen letters for each point of the fine grid.
    let fine = volume * (4. * reach / std::f64::consts::TAU).powi(3);
    (waves * bands * points * spins * 8. / 1e6, fine * 18. * spins / 1e6)
}

pub fn details(setup: &Setup, id: &str) -> Details {
    let number = |tag: &str, otherwise: f64| setup.number(tag, otherwise);
    let limit = number("EDIFF", 1e-4);
    let most = number("NELM", 60.);
    let zone = |axis| draw::zone(&setup.crystal, &setup.points, axis);
    let speed = match algorithm(setup).as_str() {
        "Fast" | "VeryFast" => 0.5,
        "All" => 0.26,
        _ => 0.34,
    };
    let (title, text, shown): (&str, &[&str], Shown) = match id {
        "quality" => (
            "Quality",
            &[
                "Three settings decide how exact the result is: how fine the waves are, how many k-points there \
                 are, and when it stops. This sets all of them so that none is much better than the others.",
                "Start with a quick test to see that everything works. Use the normal quality for results, and \
                 the precise one to check that they do not change any more.",
            ],
            draw::cutoff(setup.cutoff()),
        ),
        "spacing" => (
            "Distance of the k-points",
            &[
                "Electrons in a crystal are waves that go on from cell to cell. Each k-point is one direction and \
                 length of such a wave. All of them together fill the Brillouin zone, and VASP takes the average \
                 of the points that you choose.",
                "Metals need many points, as their levels go from full to empty within the zone. Large cells \
                 need few, because their zone is small. Twice as many in each direction take eight times as long.",
            ],
            zone(None),
        ),
        "k1" | "k2" | "k3" => (
            "K-points along an edge",
            &[
                "The arrow shows the direction. A long edge of the cell is a short one of the zone, so it needs \
                 fewer points.",
                "Where there is only empty space, as above a surface or around a molecule, one point is enough.",
            ],
            zone(id.as_bytes().get(1).map(|digit| (digit - b'1') as usize)),
        ),
        "center" => (
            "Center of the grid",
            &[
                "Γ is the middle of the zone. With an even number of points, the grid of Monkhorst and Pack goes \
                 around it, and otherwise both are the same.",
                "A grid at Γ always fits the symmetry of the lattice. If you are not sure, take it.",
            ],
            zone(None),
        ),
        "line" => (
            "Points on each line",
            &[
                "For the bands, VASP does not need an even grid. It goes along lines between special places of \
                 the zone, and gives the energies there.",
                "The lines were chosen for the lattice in your POSCAR, as it is written there. If it is not the \
                 smallest cell, bands look folded.",
            ],
            zone(None),
        ),
        "own-points" => (
            "K-points",
            &["This file has points that were chosen by hand, and it stays as it is."],
            zone(None),
        ),
        "ENCUT" => (
            "Energy cutoff",
            &[
                "VASP makes every orbital of smooth waves. The cutoff says how short they may be. Near the \
                 atoms, orbitals change quickly, and only short waves can follow that.",
                "Too low: energies, forces and above all the size of the cell are wrong. Higher: always better, \
                 but slower. Each POTCAR says what its element needs (ENMAX). 1.3 times the largest is a good \
                 choice, and needed when the cell changes.",
                "Compare energies only if they have the same cutoff.",
            ],
            draw::cutoff(setup.cutoff()),
        ),
        "PREC" => (
            "Grids",
            &[
                "The density of the electrons is kept on a grid in space. With “Accurate” it is so dense that \
                 nothing gets lost, which gives better forces.",
            ],
            draw::grid(setup.cutoff(), precision(setup) == "Accurate"),
        ),
        "EDIFF" => (
            "Limit for the electrons",
            &[
                "The electrons make a field, and the field moves the electrons. VASP goes around until both fit. \
                 It is done when the energy changes less than this limit.",
                "Each power of ten takes a few more steps. Forces need a smaller limit than energies.",
            ],
            draw::rounds(limit, most, speed),
        ),
        "NELM" => (
            "Most steps for the electrons",
            &[
                "If the electrons do not find their place, this stops them. It costs nothing if they are done \
                 before.",
                "When a calculation always gets here, the result is no good. Try another way to the electrons or \
                 a wider edge, and look at the structure, instead of only allowing more steps.",
            ],
            draw::rounds(limit, most, speed),
        ),
        "ALGO" => (
            "Way to the electrons",
            &[
                "“Normal” is careful and nearly always works. “Fast” starts like it and then takes a short cut. \
                 “All” changes all orbitals together, which helps for materials with a gap and for hard cases. \
                 “Damped” does that slowly, for metals with HSE06.",
                "All lead to the same energy if they get there.",
            ],
            draw::ways_to_the_electrons(&algorithm(setup).to_ascii_lowercase()),
        ),
        "LREAL" => (
            "Projection",
            &[
                "Near each atom, VASP has to add what the smooth waves leave out. It can do that exactly with all \
                 waves, or only in a ball around each atom.",
                "The ball is faster for more than about 30 atoms, with a small error. For few atoms, stay exact.",
            ],
            draw::projection(setup.crystal.atoms(), is_near(setup) != Some(false)),
        ),
        "ISMEAR" | "SIGMA" => (
            if id == "SIGMA" { "Width of the edge" } else { "Edge between full and empty" },
            &[
                "Electrons fill the levels from below. In a metal there are levels right at the edge, and a tiny \
                 change makes them jump between full and empty. A soft edge calms that.",
                "“Gauss” with 0.05 eV is safe for everything. “Metals” (Methfessel-Paxton) gives good forces in \
                 metals, but nonsense if there is a gap. “Tetrahedra” give exact energies and states, but wrong \
                 forces in metals.",
                "A wide edge converges faster with few k-points. If it is too wide, the energy is wrong: in \
                 OUTCAR, “entropy T*S” should be less than 0.001 eV for each atom.",
            ],
            draw::levels(number("ISMEAR", 1.) as i32, number("SIGMA", 0.2)),
        ),
        "ISPIN" => (
            "Spins",
            &[
                "Every electron has a spin, up or down. Without this, both kinds are the same everywhere, which is \
                 right for most materials and takes half the time.",
                "Iron, cobalt, nickel, many oxides of metals, and molecules with an odd number of electrons need \
                 it.",
            ],
            draw::spins(setup.has_spins()),
        ),
        "MAGMOM" | "order" => (
            "Moments at the start",
            &[
                "This is a first guess of how strong a magnet each atom is, and which way it points. VASP then \
                 finds the nearest state that is stable, not always the best one.",
                "Start with more than you expect: small moments often vanish. To find out which order is real, try \
                 each and compare the energies.",
            ],
            draw::moments(
                &setup.crystal,
                &moments(setup.incar.get("MAGMOM").unwrap_or_default()).unwrap_or_default(),
            ),
        ),
        "functional" => (
            "Functional",
            &[
                "Nobody knows the exact rule for how electrons avoid each other. Each functional is another good \
                 guess.",
                "PBE is the usual one. Its cells are about 1 % too large and its gaps too small. PBEsol gives \
                 better cells of solids. r²SCAN is better at most things and somewhat slower. HSE06 gives good \
                 gaps, but takes 10 to 100 times as long.",
            ],
            draw::functional(setup.functional()),
        ),
        "IVDW" => (
            "Van der Waals forces",
            &[
                "Atoms attract each other weakly, even when no bond is between them. PBE does not know that.",
                "Switch it on for layers such as graphite, for molecules in crystals or on surfaces. D3-BJ is a \
                 good choice.",
            ],
            draw::layers(number("IVDW", 0.) != 0.),
        ),
        "LDAU" | "LDAUU" => (
            "Hubbard U",
            &[
                "PBE spreads d and f electrons over too many atoms. U makes it expensive for two of them to be at \
                 one atom, so levels become clearly full or empty, and a gap opens.",
                "The right size depends on the element and on its neighbors. Take it from work on similar \
                 materials. Here all d and f metals get the same one: give each its own in LDAUU in the text.",
            ],
            draw::hubbard(setup.hubbard().unwrap_or(0.)),
        ),
        "IBRION" | "POTIM" | "NSW" if setup.task() != Task::Heat => (
            match id {
                "IBRION" => "Way to the best places",
                "POTIM" => "Size of a step",
                _ => "Most steps of the atoms",
            },
            &[
                "The forces show each atom the way down, like a ball on a hill. “Careful” tries a step and then \
                 goes to the lowest place on that line. “Fast” learns from the steps before, but gets lost if it \
                 starts far away. “With friction” rolls and slows down.",
                "The size of a step matters for “Fast” and “With friction”: with small ones it takes forever, \
                 and with large ones it jumps over the lowest place.",
                "If it stops because of the most steps, copy CONTCAR to POSCAR and start again.",
            ],
            draw::downhill(setup.way(), number("POTIM", 0.5), number("NSW", 0.)),
        ),
        "NSW" | "POTIM" => (
            if id == "NSW" { "Most steps of the atoms" } else { "Time of a step" },
            &[
                "Atoms swing about once in 100 fs, and hydrogen in 10 fs. A step has to be much shorter: 1 to 2 \
                 fs, or 0.5 fs with hydrogen. If it is too long, the atoms get hotter and fly apart.",
                "The number of steps times their length is the time that you see. Several thousand steps are \
                 needed to say something about the average.",
            ],
            draw::downhill(0, number("POTIM", 0.5), number("NSW", 0.)),
        ),
        "ISIF" => (
            "What may change",
            &[
                "Relax only the atoms for surfaces, molecules and defects, where the cell is given. Let everything \
                 change to find the best cell of a crystal.",
                "Do not let the cell change if there is empty space in it: that would shrink. Start a changed \
                 cell once more from CONTCAR, as its waves were chosen for the old one.",
            ],
            draw::freedom(setup.freedom()),
        ),
        "EDIFFG" => (
            "Limit for the forces",
            &[
                "At the best place there is no force on an atom. This says how small they have to be. -0.02 is \
                 good for most, and vibrations need -0.001.",
                "With a number above 0, the change of the energy counts instead, which often stops too early.",
            ],
            draw::forces(match number("EDIFFG", 10. * limit) {
                force if force < 0. => force,
                _ => 0.05,
            }),
        ),
        "TEBEG" => (
            "Temperature",
            &[
                "The hotter it is, the further the atoms move from their places. The square of the distance grows \
                 with the temperature.",
                "Small cells have large swings in temperature. That is normal, and only the average counts.",
            ],
            draw::heat(number("TEBEG", 0.)),
        ),
        "LORBIT" => (
            "States of each atom",
            &[
                "VASP then also says to which atom and shell each level belongs, in PROCAR and DOSCAR. It costs \
               nearly nothing.",
            ],
            draw::shells(number("LORBIT", 0.) >= 10.),
        ),
        "NEDOS" => (
            "Points of the density of states",
            &[
                "The states are given at so many energies. With few, sharp peaks get lost or too low. More cost \
               nearly nothing.",
            ],
            draw::sampled_states(number("NEDOS", 301.)),
        ),
        "LWAVE" | "LCHARG" => {
            let (waves, density) = sizes(setup);
            let on = ["LWAVE", "LCHARG"].map(|tag| setup.incar.is_on(tag).unwrap_or(true));
            let text: &[&str] = if id == "LWAVE" {
                &[
                    "WAVECAR has all orbitals. The next calculation starts faster with it, but it is often the \
                   largest file.",
                ]
            } else {
                &[
                    "CHGCAR has the density of the electrons, which can be drawn. A band structure needs the one \
                   from a calculation of the energy.",
                ]
            };
            let title = if id == "LWAVE" { "Keep the orbitals" } else { "Keep the density" };
            (title, text, draw::files(waves, density, (id == "LCHARG") as usize, on))
        }
        "KPAR" | "NCORE" => (
            "Speed",
            &[
                "Many cores can share the work in two ways. Groups for k-points hardly have to talk to each \
                 other, so they help most, but each group needs its own memory. Within a group, several cores can \
                 work on one band.",
                "These do not change the result. KPAR should divide the number of k-points and of cores.",
            ],
            draw::cores(number("KPAR", 1.), number("NCORE", 1.)),
        ),
        _ => (
            "Task",
            match setup.task() {
                Task::Relax => &[
                    "The atoms move until there are no forces on them. The cell stays as it is.",
                    "This is the first thing to do with most structures. The result is in CONTCAR.",
                ],
                Task::Cell => &[
                    "The atoms move, and the cell changes its size and shape until there is no pressure.",
                    "Use it for crystals, not for surfaces or molecules. The result is in CONTCAR.",
                ],
                Task::Energy => &[
                    "Only the electrons are worked out, for the places that the atoms have. Relax them before.",
                    "It also gives the density (CHGCAR) that a band structure needs.",
                ],
                Task::Dos => &[
                    "Says how many levels there are at each energy, on a finer grid of k-points. The empty part, \
                     if there is one, is the gap.",
                    "Relax the structure before.",
                ],
                Task::Bands => &[
                    "Follows the energies of the electrons along lines through the zone. It shows the gap and how \
                     easily electrons move.",
                    "This is a second step: calculate the energy first, with the same settings, and copy its \
                     CHGCAR here.",
                ],
                Task::Heat => &[
                    "The atoms move as they do at a temperature, step by step. It shows whether something is \
                     stable, melts or reacts.",
                    "XDATCAR has all steps. The structure viewer plays them.",
                ],
            },
            draw::task(setup),
        ),
    };
    Details {
        title: title.into(),
        paragraphs: text.iter().map(|text| text.to_string()).collect(),
        pictures: shown.pictures,
        stays: shown.stays,
        caption: shown.caption,
        meters: meters(setup),
    }
}

/// What else has to be there, in the order in which it matters.
fn notes(setup: &Setup) -> Vec<Note> {
    let mut notes = vec![];
    let mut add = |is_problem: bool, text: String| notes.push(Note { text, is_problem });
    if setup.crystal.is_example {
        add(
            true,
            "There is no POSCAR in this folder. All suggestions are for silicon until there is one.".into(),
        );
    } else {
        let mut wanted: Vec<_> = setup.crystal.kinds.iter().map(|kind| kind.symbol.as_str()).collect();
        wanted.dedup();
        let there: Vec<_> = setup.potentials.iter().map(|p| p.symbol.as_str()).collect();
        let list = wanted.join(", ");
        if there.is_empty() {
            add(
                true,
                format!(
                    "VASP also needs a POTCAR, which only comes with its license. Join the ones for {list}, in this order."
                ),
            );
        } else if there != wanted {
            add(
                true,
                format!(
                    "POTCAR has {}, but POSCAR has {list}. They must be the same, in the same order.",
                    there.join(", ")
                ),
            );
        }
    }
    if setup.task() == Task::Bands {
        add(false, "Copy the CHGCAR of an energy calculation into this folder before you start.".into());
    }
    if setup.task() == Task::Cell && (0..3).any(|axis| setup.crystal.is_empty_along(axis)) {
        add(true, "There is empty space in this cell, which will shrink. Relax only the atoms.".into());
    }
    if setup.incar.get("KSPACING").is_some() && setup.has_points {
        add(false, "KSPACING does nothing, as there is a KPOINTS file.".into());
    }
    notes
}

pub fn form(setup: &Setup, chosen: &str, wrong: Option<Wrong>) -> Form {
    let mut groups = groups(setup);
    let mut fields = groups.iter_mut().flat_map(|group| &mut group.fields);
    if let Some((id, value, why)) = wrong
        && let Some(field) = fields.find(|field| field.id == id)
    {
        field.value = value;
        field.problem = why;
    }
    // A field may be gone after another task was chosen.
    let is_there = groups.iter().flat_map(|group| &group.fields).any(|field| field.id == chosen);
    let chosen = if is_there { chosen } else { "task" };
    let crystal = &setup.crystal;
    let about = match crystal.is_example {
        true => "INCAR and KPOINTS, without a structure yet".to_owned(),
        false => format!("INCAR and KPOINTS for {}, {} atoms", crystal.formula(), crystal.atoms()),
    };
    Form {
        about,
        groups,
        chosen: chosen.into(),
        details: details(setup, chosen),
        notes: notes(setup),
        files: vec![],
    }
}
