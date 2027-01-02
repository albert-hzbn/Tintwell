//! Which controls there are, in groups, and their usual ranges.

use calculation::{
    controls::{between, folded, options, powers, range, spacing, with_own, written},
    crystal::tight_shell,
    points::Points,
    task::{QUALITIES, Quality, Task, cards},
};
use extension::form::{Control, Field, Group};

use super::{algorithm, controls::Maker, is_near, precision};
use crate::settings::{ALL, Setup};

pub fn groups(setup: &Setup) -> Vec<Group> {
    let make = Maker { setup };
    // Those that decide the most come first and are open.
    let mut points = points(&make);
    let by_direction = points.split_off(1);
    let mut electrons = accuracy(&make);
    let mut exact = vec![quality(&make), electrons.remove(0)];
    exact.append(&mut points);
    let open = |name: &str, fields| Group { name: name.into(), fields, ..Default::default() };
    let mut groups =
        vec![open("", basics(&make)), open("Accuracy", exact), open("Magnetism", magnetism(&make))];
    let mut add = |name: &str, fields: Vec<Field>, shows: &[&str]| groups.push(folded(name, fields, shows));
    if setup.moves() {
        let shows: &[&str] = match setup.task() {
            Task::Heat => &["TEBEG", "NSW", "POTIM"],
            Task::Vibrations => &["IBRION", "elastic"],
            _ => &["ISIF", "EDIFFG", "NSW"],
        };
        add("Atom movement", motion(&make), shows);
    }
    if !by_direction.is_empty() {
        add("K-points by direction", by_direction, &["center"]);
    }
    if setup.task() == Task::Optics {
        add("Light", light(&make), &["NBANDS"]);
    }
    add("Bands and smearing", filling(&make), &["ISMEAR", "SIGMA"]);
    add("Functional and corrections", physics(&make), &["functional", "IVDW", "LDAU"]);
    let around = surroundings(&make);
    if !around.is_empty() {
        add("Charge and empty space", around, &["charge", "dipole"]);
    }
    add("Electronic steps", electrons, &["EDIFF", "PREC", "ALGO"]);
    add("Output files", output(&make), &["LWAVE", "LCHARG"]);
    add("Parallel run", speed(&make), &["KPAR", "NCORE"]);
    // Nobody wants to run these without a look at what is special about them.
    let special = match setup.task() {
        Task::Heat | Task::Vibrations => "Atom movement",
        Task::Optics => "Light",
        _ => "",
    };
    if let Some(at) = groups.iter().position(|group| !special.is_empty() && group.name == special) {
        let mut group = groups.remove(at);
        group.is_folded = false;
        groups.insert(1, group);
    }
    groups
}

fn basics(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    let now = ALL.iter().find(|(one, ..)| *one == task).map_or("relax", |(_, id, _)| id);
    let mut fields = vec![];
    if setup.crystal.is_example && !setup.found.is_empty() {
        let mut all = options(&[("none", "None yet")]);
        all.extend(setup.found.iter().map(|name| (name.clone(), name.clone())));
        let hint = "Makes a POSCAR from one of the files in this folder";
        fields.push(make.field("structure", "Structure", hint, Control::Choice(all), "none".into(), true));
    }
    let hint = "Sets everything below to what this needs";
    fields.push(make.field("task", "What to calculate", hint, cards(&ALL), now.into(), true));
    fields
}

fn quality(make: &Maker) -> Field {
    let quality = make.setup.quality();
    let quality = QUALITIES.iter().find(|(one, ..)| Some(*one) == quality).map_or("own", |(_, id, _)| id);
    let control = with_own(options(&QUALITIES.map(|(_, id, name)| (id, name))), quality);
    let hint = "Sets the cutoff, the k-points and when it is done";
    make.field("quality", "Quality", hint, control, quality.into(), true)
}

fn points(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    let mut points = vec![];
    match &setup.points {
        Points::Grid { counts, has_gamma, .. } => {
            let usual = setup.spacing_for(task, Quality::Normal);
            let value = format!("{:.2}", setup.spacing().unwrap_or(0.3));
            points.push(make.field(
                "spacing",
                "K-point grid",
                &format!("{} × {} × {} points", counts[0], counts[1], counts[2]),
                spacing(usual),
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
            between("faster", range(5., 100., 5., "", (20., 60.)), "smoother"),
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
            "The main setting for accuracy",
            setup.cutoff(),
            between("faster", range(200., 900., 10., "eV", good), "more exact"),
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
            between("faster", powers(1e-2, 1e-9, 1., "eV", (1e-5, 1e-7)), "more exact"),
        ),
        make.number(
            "NELM",
            "Max. electronic steps",
            "Gives up after so many",
            60.,
            range(20., 300., 10., "", (60., 200.)),
        ),
        mixing(make),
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

/// For those whose electrons do not find their place.
fn mixing(make: &Maker) -> Field {
    let way = make.setup.mixing();
    let all = [
        ("usual", "Usual mixing"),
        ("gentle", "Gentle (magnets, surfaces)"),
        ("slow", "Very gentle (the last try)"),
    ];
    let hint = "Takes less of the new density in each step";
    make.field("mixing", "If it does not converge", hint, with_own(options(&all), way), way.into(), true)
}

fn bands(make: &Maker) -> Field {
    let usual = make.setup.bands_for_light();
    let most = usual.map_or(400., |usual| usual as f64 * 3.).max(64.);
    let good = usual.map_or((1., most), |usual| (usual as f64 * 0.8, usual as f64 * 2.));
    let hint = match usual {
        Some(_) => "With empty ones, which light lifts electrons to",
        None => "2 to 3 times as many as VASP takes by itself",
    };
    make.number("NBANDS", "Bands", hint, 0., range(8., most, 8., "", good))
}

fn light(make: &Maker) -> Vec<Field> {
    vec![
        bands(make),
        make.number(
            "CSHIFT",
            "Width of the lines",
            "Less shows more, but needs more k-points",
            0.1,
            range(0.02, 0.5, 0.02, "eV", (0.05, 0.2)),
        ),
        make.number(
            "NEDOS",
            "Energy points",
            "More show sharper lines",
            301.,
            range(301., 5001., 100., "", (1501., 5001.)),
        ),
    ]
}

/// A charge needs to know the electrons, and a correction a direction.
fn surroundings(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let mut fields = vec![];
    if let Some(charge) = setup.charge() {
        let control = range(-3., 3., 1., "e", (0., 0.));
        let hint = "1: one electron is missing. -1: one more";
        let is_set = setup.incar.get("NELECT").is_some();
        fields.push(make.field("charge", "Charge", hint, control, written(charge), is_set));
    }
    if setup.crystal.across_layer().is_some() || setup.has_dipole() {
        let hint = "For a layer or surface whose two sides differ";
        let value = if setup.has_dipole() { "on" } else { "off" };
        let is_set = setup.incar.get("LDIPOL").is_some();
        fields.push(make.field("dipole", "Dipole correction", hint, Control::Switch, value.into(), is_set));
    }
    fields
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
    if setup.task() != Task::Optics && setup.incar.get("NBANDS").is_some() {
        filling.push(bands(make));
    }
    filling
}

fn magnetism(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let order = setup.moment_order();
    let all = [("same", "Ferromagnetic"), ("alternate", "Alternating (antiferromagnetic)")];
    let text = setup.incar.get("MAGMOM").unwrap_or_default().to_owned();
    let hint = match setup.has_orbit() {
        true => "Three numbers for each atom: its direction. 6*0 stands for six zeros",
        false => "In the order of POSCAR. 4*0.6 stands for four atoms",
    };
    let is_set = !text.is_empty();
    let spins = make.field(
        "ISPIN",
        "Magnetic",
        "Lets spin up and spin down differ. Takes twice as long",
        Control::Switch,
        if setup.has_spins() { "on" } else { "off" }.into(),
        setup.incar.get("ISPIN").is_some(),
    );
    let orbit = make.field(
        "LSORBIT",
        "Spin-orbit coupling",
        "For heavy elements, such as Pt, Bi or I. Much slower",
        Control::Switch,
        if setup.has_orbit() { "on" } else { "off" }.into(),
        setup.incar.get("LSORBIT").is_some(),
    );
    if !setup.has_spins() {
        return vec![spins, orbit];
    }
    vec![
        spins,
        make.field(
            "order",
            "Starting order",
            "VASP finds the magnetic state that is nearest to this",
            with_own(options(&all), order),
            order.into(),
            true,
        ),
        make.field("MAGMOM", "Starting moments", hint, Control::Words, text, is_set),
        orbit,
    ]
}

fn physics(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let functional = setup.functional().to_owned();
    let all = [
        ("pbe", "PBE (the usual one)"),
        ("pbesol", "PBEsol (better cells of solids)"),
        ("r2scan", "r²SCAN (more exact, a bit slower)"),
        ("mbj", "mBJ (good gaps, no forces)"),
        ("hse", "HSE06 (good gaps, very slow)"),
    ];
    let mut physics = vec![
        make.field(
            "functional",
            "Functional",
            "The rule for how electrons avoid each other",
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
    for (index, energy) in setup.hubbard().into_iter().flatten().enumerate() {
        let kind = &setup.crystal.kinds[index];
        if tight_shell(kind.number).is_some() || energy != 0. {
            let control = range(0., 10., 0.5, "eV", (2., 6.));
            let (id, name) = (format!("U-{index}"), format!("U of {}", kind.symbol));
            let hint = "Take it from work on similar materials";
            physics.push(make.field(&id, &name, hint, control, written(energy), true));
        }
    }
    physics
}

fn motion(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    if task == Task::Vibrations {
        return vibrating(make);
    }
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
            between("cold", range(0., 3000., 50., "K", (100., 1500.)), "hot"),
        ));
        motion.push(make.number(
            "TEEND",
            "Temperature at the end",
            "Another one heats it up or cools it down",
            setup.number("TEBEG", 0.),
            between("cold", range(0., 3000., 50., "K", (100., 1500.)), "hot"),
        ));
        let way = setup.thermostat();
        let all = [
            ("nose", "Nosé-Hoover (the usual one)"),
            ("langevin", "Langevin (good for the start)"),
            ("none", "None (keeps the energy)"),
        ];
        let hint = "What keeps the temperature";
        let control = with_own(options(&all), way);
        motion.push(make.field("thermostat", "Thermostat", hint, control, way.into(), true));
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
            between("faster", range(-0.1, -0.005, 0.005, "eV/Å", (-0.03, -0.01)), "more exact"),
        ));
    }
    if task == Task::Cell {
        let control = range(-100., 500., 10., "kbar", (0., 0.));
        motion.push(make.number("PSTRESS", "Pressure", "0 for the cell as it is in air", 0., control));
    }
    let (name, control) = match is_hot {
        true => ("Time step", range(0.25, 5., 0.25, "fs", (0.5, 2.))),
        false => ("Step size", range(0.05, 1.5, 0.05, "", (0.2, 0.6))),
    };
    motion.push(make.number("POTIM", name, "Too large ones jump over the best place", 0.5, control));
    motion
}

/// How the atoms are moved to find their frequencies.
fn vibrating(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let way = setup.way();
    let all = [
        ("6", "Moving atoms (uses the symmetry)"),
        ("5", "Moving all atoms (without symmetry)"),
        ("8", "Response (only PBE and the like)"),
    ];
    let hint = "How the springs between the atoms are found";
    let mut fields = vec![make.choice("IBRION", "Method", hint, &all, way.to_string())];
    if way < 7 {
        let control = range(0.005, 0.05, 0.005, "Å", (0.01, 0.02));
        fields.push(make.number("POTIM", "Distance", "How far each atom is moved", 0.5, control));
        let all = [("2", "To both sides"), ("4", "Twice to both sides")];
        let now = written(setup.number("NFREE", 0.));
        fields.push(make.choice(
            "NFREE",
            "Steps of each atom",
            "More are slower, and rarely needed",
            &all,
            now,
        ));
        let now = if setup.freedom() >= 3 { "on" } else { "off" };
        let hint = "How stiff the crystal is. Also bends the cell";
        fields.push(make.field("elastic", "Elastic constants", hint, Control::Switch, now.into(), true));
    }
    fields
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
    output.push(make.switch("LVHAR", "Potential", "LOCPOT. For the work function of a surface", false));
    output.push(make.switch(
        "LAECHG",
        "Density with the inner electrons",
        "AECCAR. For Bader charges",
        false,
    ));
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
