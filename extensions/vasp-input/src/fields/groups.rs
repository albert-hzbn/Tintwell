//! Which controls there are, in groups, and their usual ranges.

use extension::form::{Control, Field, Group, Range};

use super::{
    algorithm,
    controls::{Maker, options, powers, range, with_own},
    is_near, precision,
};
use crate::{
    kpoints::Points,
    settings::{QUALITIES, Quality, Setup, TASKS, Task, written},
};

/// Only there if atoms move at all.
const MOTION: &str = "Motion of the atoms";

pub fn groups(setup: &Setup) -> Vec<Group> {
    let make = Maker { setup };
    type Fields = fn(&Maker) -> Vec<Field>;
    let all: [(&str, Fields); 9] = [
        ("What to calculate", tasks),
        ("K-points (KPOINTS)", points),
        ("Accuracy", accuracy),
        ("Filling of the levels", filling),
        ("Magnetism", magnetism),
        ("Physics", physics),
        (MOTION, motion),
        ("Output", output),
        ("Speed", speed),
    ];
    let there = all.into_iter().filter(|(name, _)| setup.moves() || *name != MOTION);
    there.map(|(name, fields)| Group { name: name.into(), fields: fields(&make) }).collect()
}

fn tasks(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    let tasks = TASKS.map(|(_, id, name)| (id, name));
    let now = TASKS.iter().find(|(one, ..)| *one == task).map_or("relax", |(_, id, _)| id);
    let qualities = QUALITIES.map(|(_, id, name)| (id, name));
    let quality = setup.quality();
    let quality = QUALITIES.iter().find(|(one, ..)| Some(*one) == quality).map_or("own", |(_, id, _)| id);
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
    ]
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
    ]
}

fn filling(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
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
    filling
}

fn magnetism(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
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
    magnetism
}

fn physics(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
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
        let all =
            [("2", "Atoms"), ("4", "Atoms and shape"), ("3", "Atoms, shape and size"), ("7", "Size only")];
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
    motion
}

fn output(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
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
    output
}

fn speed(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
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
    ]
}
