//! Which controls there are, in groups, and their usual ranges.

use calculation::{
    controls::{folded, options, powers, range, with_own, written},
    crystal::tight_shell,
    points::Points,
    task::{QUALITIES, Quality, TASKS, Task},
};
use extension::form::{Control, Field, Group, Range};

use super::{algorithm, controls::Maker, is_near, precision};
use crate::settings::Setup;

pub fn groups(setup: &Setup) -> Vec<Group> {
    let make = Maker { setup };
    let mut groups = vec![Group { name: "Basics".into(), fields: basics(&make), ..Default::default() }];
    let mut add = |name: &str, fields: Vec<Field>, shows: &[&str]| groups.push(folded(name, fields, shows));
    if setup.moves() {
        let shows: &[&str] =
            if setup.task() == Task::Heat { &["TEBEG", "NSW", "POTIM"] } else { &["ISIF", "EDIFFG", "NSW"] };
        add("Atom movement", motion(&make), shows);
    }
    add("K-points", points(&make), &["line", "own-points"]);
    add("Accuracy", accuracy(&make), &["ENCUT", "EDIFF", "PREC"]);
    add("Smearing", filling(&make), &["ISMEAR", "SIGMA"]);
    if setup.has_spins() {
        add("Magnetism", magnetism(&make), &["order"]);
    }
    add("Functional and corrections", physics(&make), &["functional", "IVDW", "LDAUU"]);
    add("Output files", output(&make), &["LWAVE", "LCHARG"]);
    add("Parallel run", speed(&make), &["KPAR", "NCORE"]);
    if let Points::Grid { counts: [a, b, c], .. } = setup.points
        && let Some(group) = groups.iter_mut().find(|group| group.name == "K-points")
    {
        group.summary = format!("{a} × {b} × {c}");
    }
    groups
}

/// What the quality has set, in a few words.
fn limits(setup: &Setup) -> String {
    let points = match setup.points {
        Points::Grid { counts: [a, b, c], .. } => format!("{a} × {b} × {c} k-points, "),
        _ => String::new(),
    };
    format!(
        "Now {:.0} eV cutoff, {points}energy to {} eV",
        setup.cutoff(),
        written(setup.number("EDIFF", 1e-4))
    )
}

fn basics(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    let tasks = TASKS.map(|(_, id, name)| (id, name));
    let now = TASKS.iter().find(|(one, ..)| *one == task).map_or("relax", |(_, id, _)| id);
    let qualities = QUALITIES.map(|(_, id, name)| (id, name));
    let quality = setup.quality();
    let quality = QUALITIES.iter().find(|(one, ..)| Some(*one) == quality).map_or("own", |(_, id, _)| id);
    let mut fields = vec![];
    if setup.crystal.is_example && !setup.found.is_empty() {
        let mut all = options(&[("none", "None yet")]);
        all.extend(setup.found.iter().map(|name| (name.clone(), name.clone())));
        let hint = "Makes a POSCAR from one of the files in this folder";
        fields.push(make.field("structure", "Structure", hint, Control::Choice(all), "none".into(), true));
    }
    fields.push(make.field(
        "task",
        "What to calculate",
        "Sets everything below to what this needs",
        Control::Choice(options(&tasks)),
        now.into(),
        true,
    ));
    let control = with_own(options(&qualities), quality);
    fields.push(make.field("quality", "Quality", &limits(setup), control, quality.into(), true));
    fields.push(make.field(
        "ISPIN",
        "Magnetic",
        "Lets spin up and spin down differ. Takes twice as long",
        Control::Switch,
        if setup.has_spins() { "on" } else { "off" }.into(),
        setup.incar.get("ISPIN").is_some(),
    ));
    fields
}

fn points(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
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
                "Spacing",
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
                    ["Points along a", "Points along b", "Points along c"][axis],
                    if setup.crystal.is_empty_along(axis) { "Empty space: one is enough" } else { "" },
                    range(1., 24., 1., "", good),
                    count.to_string(),
                    setup.has_points,
                ));
            }
            points.push(make.field(
                "center",
                "Grid type",
                "Whether a point is always at Γ, the middle of the zone",
                Control::Choice(options(&[("gamma", "Γ-centered"), ("around", "Monkhorst-Pack")])),
                if *has_gamma { "gamma" } else { "around" }.into(),
                setup.has_points,
            ));
        }
        Points::Lines { count } => points.push(make.field(
            "line",
            "Points per line",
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
    points
}

fn accuracy(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let needed = setup.needed_cutoff();
    let good = needed.map_or((450., 620.), |needed| (needed * 1.25, needed * 1.6));
    vec![
        make.number(
            "ENCUT",
            "Energy cutoff",
            "The main setting for accuracy. Higher is better and slower",
            setup.cutoff(),
            range(200., 900., 10., "eV", good),
        ),
        make.choice(
            "PREC",
            "Precision",
            "How dense the grid in space is",
            &[("Normal", "Normal"), ("Accurate", "Accurate")],
            precision(setup),
        ),
        make.number(
            "EDIFF",
            "Electronic convergence",
            "Done when the energy changes less than this",
            1e-4,
            powers(1e-2, 1e-9, 1., "eV", (1e-5, 1e-7)),
        ),
        make.number(
            "NELM",
            "Max. electronic steps",
            "Gives up after so many",
            60.,
            range(20., 300., 10., "", (60., 200.)),
        ),
        make.choice(
            "ALGO",
            "Electronic algorithm",
            "Normal nearly always works",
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
            "Real-space projection",
            "A short cut for more than about 30 atoms",
            &[(".FALSE.", "Off (exact)"), ("Auto", "Auto (fast)")],
            match is_near(setup) {
                Some(true) => "Auto".into(),
                Some(false) => ".FALSE.".into(),
                None => setup.incar.get("LREAL").unwrap_or_default().to_owned(),
            },
        ),
    ]
}

fn filling(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let smearing = setup.number("ISMEAR", 1.) as i32;
    let mut filling = vec![make.choice(
        "ISMEAR",
        "Smearing method",
        "Depends on whether it is a metal",
        &[
            ("0", "Gaussian (always safe)"),
            ("1", "Methfessel-Paxton (metals)"),
            ("-5", "Tetrahedron (exact energies)"),
            ("-1", "Fermi-Dirac (real temperature)"),
        ],
        smearing.to_string(),
    )];
    if smearing != -5 {
        let good = if smearing > 0 { (0.1, 0.2) } else { (0.03, 0.1) };
        let control = range(0.01, 0.5, 0.01, "eV", good);
        filling.push(make.number(
            "SIGMA",
            "Smearing width",
            "Wider converges faster, but is less exact",
            0.2,
            control,
        ));
    }
    filling
}

fn magnetism(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let order = setup.moment_order();
    let all = [("same", "Ferromagnetic"), ("alternate", "Alternating (antiferromagnetic)")];
    let text = setup.incar.get("MAGMOM").unwrap_or_default().to_owned();
    let hint = "In the order of POSCAR. 4*0.6 stands for four atoms";
    let is_set = !text.is_empty();
    vec![
        make.field(
            "order",
            "Starting order",
            "VASP finds the magnetic state that is nearest to this",
            with_own(options(&all), order),
            order.into(),
            true,
        ),
        make.field("MAGMOM", "Starting moments", hint, Control::Words, text, is_set),
    ]
}

fn physics(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let functional = setup.functional().to_owned();
    let all = [("pbe", "PBE"), ("pbesol", "PBEsol"), ("r2scan", "r²SCAN"), ("hse", "HSE06")];
    let mut physics = vec![
        make.field(
            "functional",
            "Functional",
            "PBE is the usual choice",
            with_own(options(&all), &functional),
            functional,
            true,
        ),
        make.choice(
            "IVDW",
            "Van der Waals correction",
            "For layers, molecules and surfaces",
            &[("0", "None"), ("11", "D3"), ("12", "D3-BJ")],
            (setup.number("IVDW", 0.) as i64).to_string(),
        ),
    ];
    let has_tight = setup.crystal.kinds.iter().any(|kind| tight_shell(kind.number).is_some());
    if has_tight || setup.hubbard().is_some() {
        physics.push(make.switch(
            "LDAU",
            "Hubbard U (DFT+U)",
            "For d and f electrons, which PBE spreads too much",
            false,
        ));
    }
    if let Some(energy) = setup.hubbard() {
        let control = range(0., 10., 0.5, "eV", (2., 6.));
        physics.push(make.field(
            "LDAUU",
            "U value",
            "Take it from work on similar materials",
            control,
            written(energy),
            true,
        ));
    }
    physics
}

fn motion(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    let is_hot = task == Task::Heat;
    let mut motion = vec![];
    if !is_hot {
        motion.push(make.choice(
            "IBRION",
            "Relaxation method",
            "How the atoms follow the forces",
            &[("2", "Conjugate gradient (safe)"), ("1", "Quasi-Newton (fast near the end)"), ("3", "Damped")],
            setup.way().to_string(),
        ));
    }
    let steps = match is_hot {
        true => range(500., 20000., 500., "", (2000., 20000.)),
        false => range(0., 300., 10., "", (50., 200.)),
    };
    motion.push(make.number("NSW", "Max. ionic steps", "Stops after so many", 0., steps));
    if is_hot {
        motion.push(make.number(
            "TEBEG",
            "Temperature",
            "How strongly the atoms move",
            0.,
            range(0., 3000., 50., "K", (100., 1500.)),
        ));
    } else {
        let all =
            [("2", "Atoms"), ("4", "Atoms and shape"), ("3", "Atoms, shape and size"), ("7", "Size only")];
        let now = setup.freedom().to_string();
        motion.push(make.choice("ISIF", "What may change", "The atoms, or the cell too", &all, now));
        motion.push(make.number(
            "EDIFFG",
            "Force convergence",
            "Done when all are smaller. Negative: a force",
            setup.number("EDIFF", 1e-4) * 10.,
            range(-0.1, -0.005, 0.005, "eV/Å", (-0.03, -0.01)),
        ));
    }
    let (name, control) = match is_hot {
        true => ("Time step", range(0.25, 5., 0.25, "fs", (0.5, 2.))),
        false => ("Step size", range(0.05, 1.5, 0.05, "", (0.2, 0.6))),
    };
    motion.push(make.number("POTIM", name, "Too large ones jump over the best place", 0.5, control));
    motion
}

fn output(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    let mut output = vec![make.field(
        "LORBIT",
        "Projected states",
        "Which atoms and orbitals the levels belong to",
        Control::Switch,
        if setup.number("LORBIT", 0.) >= 10. { "on" } else { "off" }.into(),
        setup.incar.get("LORBIT").is_some(),
    )];
    if task == Task::Dos {
        let control = range(301., 5001., 100., "", (1501., 5001.));
        output.push(make.number("NEDOS", "Energy points", "More show sharper peaks", 301., control));
    }
    output.push(make.switch("LWAVE", "Wavefunctions", "WAVECAR, large. To go on later", true));
    output.push(make.switch("LCHARG", "Charge density", "CHGCAR. Band structures need it", true));
    output
}

fn speed(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    vec![
        make.number(
            "KPAR",
            "K-point groups",
            "The best speed-up, but needs more memory",
            1.,
            range(1., 16., 1., "", (1., (setup.points.worked_out(&setup.crystal) as f64).clamp(1., 8.))),
        ),
        make.number(
            "NCORE",
            "Cores per band",
            "Often about the square root of all cores",
            1.,
            range(1., 32., 1., "", (2., 8.)),
        ),
    ]
}
