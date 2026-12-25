//! Which controls there are, in groups, and their usual ranges.

use calculation::{
    controls::{folded, options, powers, range, with_own, written},
    points::Points,
    task::{QUALITIES, Quality, TASKS, Task},
};
use extension::form::{Control, Field, Group, Range};

use super::{
    attraction,
    controls::{Look, Maker},
};
use crate::{
    pseudo::{Kind, Pseudo},
    settings::Setup,
    shelf,
};

pub fn groups(setup: &Setup) -> Vec<Group> {
    let make = Maker { setup };
    let mut groups = vec![Group { name: "Basics".into(), fields: basics(&make), ..Default::default() }];
    let mut add = |name: &str, fields: Vec<Field>, shows: &[&str]| groups.push(folded(name, fields, shows));
    add("Pseudopotentials", files(&make), &["pseudo_dir"]);
    if setup.moves() {
        let shows: &[&str] = match setup.task() {
            Task::Heat => &["tempw", "nstep", "dt"],
            Task::Cell => &["cell_dofree", "forc_conv_thr", "nstep"],
            _ => &["forc_conv_thr", "nstep"],
        };
        add("Atom movement", motion(&make), shows);
    }
    add("K-points", points(&make), &["line", "own-points"]);
    add("Accuracy", accuracy(&make), &["ecutwfc", "ecutrho", "conv_thr"]);
    add("Bands and smearing", filling(&make), &["filling", "degauss", "nbnd"]);
    if setup.has_spins() {
        add("Magnetism", magnetism(&make), &[]);
    }
    add("Functional and corrections", physics(&make), &["functional", "vdw"]);
    add("Output files", output(&make), &["prefix", "outdir"]);
    let mut summarize = |name: &str, summary: String| {
        if let Some(group) = groups.iter_mut().find(|group| group.name == name) {
            group.summary = summary;
        }
    };
    if let Points::Grid { counts: [a, b, c], .. } = setup.points() {
        summarize("K-points", format!("{a} × {b} × {c}"));
    }
    let starts = setup.species.iter().enumerate().map(|(index, one)| {
        format!(
            "{} {}",
            one.label,
            written(setup.number(&format!("starting_magnetization({})", index + 1), 0.))
        )
    });
    summarize("Magnetism", starts.collect::<Vec<_>>().join(" · "));
    groups
}

/// What the quality has set, in a few words.
fn limits(setup: &Setup) -> String {
    let points = match setup.points() {
        Points::Grid { counts: [a, b, c], .. } => format!("{a} × {b} × {c} k-points, "),
        _ => String::new(),
    };
    let limit = written(setup.number("conv_thr", 1e-6));
    format!("Now {} Ry cutoff, {points}energy to {limit} Ry", written(setup.cutoff()))
}

fn basics(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    let mut fields = vec![];
    if setup.crystal.is_example && setup.trouble.is_none() && !setup.found.is_empty() {
        let mut all = options(&[("none", "None yet")]);
        all.extend(setup.found.iter().map(|name| (name.clone(), name.clone())));
        let hint = "Takes the cell and the atoms from a file in this folder";
        let look = Look { id: "structure", tag: "", name: "Structure", hint };
        fields.push(make.field(look, Control::Choice(all), "none".into()));
    }
    let now = TASKS.iter().find(|(one, ..)| *one == task).map_or("relax", |(_, id, _)| id);
    let hint = "Sets everything below to what this needs";
    let look = Look { id: "task", tag: "", name: "What to calculate", hint };
    let tasks = TASKS.map(|(_, id, name)| (id, name));
    fields.push(make.field(look, Control::Choice(options(&tasks)), now.into()));
    let quality = setup.quality();
    let quality = QUALITIES.iter().find(|(one, ..)| Some(*one) == quality).map_or("own", |(_, id, _)| id);
    let look = Look { id: "quality", tag: "", name: "Quality", hint: &limits(setup) };
    let control = with_own(options(&QUALITIES.map(|(_, id, name)| (id, name))), quality);
    fields.push(make.field(look, control, quality.into()));
    let hint = "Lets spin up and spin down differ. Takes twice as long";
    let look = Look { id: "nspin", tag: "nspin", name: "Magnetic", hint };
    fields.push(make.field(look, Control::Switch, if setup.has_spins() { "on" } else { "off" }.into()));
    fields
}

/// What a pseudopotential says about itself.
fn said(pseudo: &Pseudo) -> String {
    let kind = match pseudo.kind {
        Kind::Paw => "PAW",
        Kind::Ultrasoft => "Ultrasoft",
        Kind::NormConserving => "Norm-conserving",
    };
    let cutoff = match pseudo.waves {
        waves if waves > 0. => format!(", asks for {waves:.0} Ry"),
        _ => ", does not say its cutoff".into(),
    };
    format!("{kind}, {}, {} electrons{cutoff}", pseudo.functional, written(pseudo.electrons))
}

fn files(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let mut fields =
        vec![make.words("pseudo_dir", "Folder", "Where the files for the elements are", shelf::USUAL)];
    for (index, one) in setup.species.iter().enumerate() {
        let hint = one.look.known().map_or_else(|| "One file for each kind of atom".into(), said);
        let offered = setup.offered.get(index).into_iter().flatten();
        let all = offered.map(|pseudo| (pseudo.file.clone(), pseudo.file.clone())).collect();
        let (id, name) = (format!("file-{index}"), format!("File for {}", one.label));
        let look = Look { id: &id, tag: "", name: &name, hint: &hint };
        fields.push(make.field(look, with_own(all, &one.file), one.file.clone()));
    }
    fields
}

fn points(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let mut points = vec![];
    match setup.points() {
        Points::Grid { counts, shift, .. } => {
            let usual = setup.spacing_for(setup.task(), Quality::Normal);
            let control = Control::Number(Range {
                from: 0.8,
                to: 0.08,
                step: 0.02,
                unit: "1/Å".into(),
                good: Some((usual * 0.7, usual * 1.1)),
                ..Default::default()
            });
            let hint = "To the right: a finer grid in all directions";
            let look = Look { id: "spacing", tag: "", name: "Spacing", hint };
            points.push(make.field(look, control, format!("{:.2}", setup.spacing().unwrap_or(0.3))));
            let usual = setup.crystal.grid(usual);
            for (axis, count) in counts.iter().enumerate() {
                let is_empty = setup.crystal.is_empty_along(axis);
                let good = (usual[axis] as f64, (usual[axis] as f64 * 1.5).ceil());
                let look = Look {
                    id: ["k1", "k2", "k3"][axis],
                    tag: "",
                    name: ["Points along a", "Points along b", "Points along c"][axis],
                    hint: if is_empty { "Empty space: one is enough" } else { "" },
                };
                points.push(make.field(look, range(1., 24., 1., "", good), count.to_string()));
            }
            let now = match shift.map(|shift| shift > 0.) {
                [false, false, false] => "none",
                [true, true, true] => "half",
                _ => "own",
            };
            let hint = "Whether a point is at Γ, the middle of the zone";
            let look = Look { id: "shift", tag: "", name: "Grid position", hint };
            let all = [("none", "Γ-centered"), ("half", "Shifted by half a step")];
            points.push(make.field(look, with_own(options(&all), now), now.into()));
        }
        Points::Lines { count } => {
            let hint = "More make the curves of the bands smoother";
            let look = Look { id: "line", tag: "", name: "Points per line", hint };
            points.push(make.field(look, range(5., 100., 5., "", (20., 60.)), count.to_string()));
        }
        Points::Other => {
            let hint = "These were written by hand. A grid would replace them";
            let look = Look { id: "own-points", tag: "", name: "K-points", hint };
            let all = [("own", "Keep them"), ("grid", "Use an even grid")];
            points.push(make.field(look, Control::Choice(options(&all)), "own".into()));
        }
    }
    points
}

fn accuracy(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let good = setup.needed_cutoff().map_or((40., 80.), |needed| (needed, needed * 1.6));
    let needed = setup.needed_density();
    let david = setup.word("diagonalization");
    vec![
        make.number(
            "ecutwfc",
            "Energy cutoff",
            "The main setting for accuracy. Higher is better and slower",
            setup.cutoff(),
            range(20., 150., 5., "Ry", good),
        ),
        make.number(
            "ecutrho",
            "Density cutoff",
            "4 times the other one, or 8 to 12 times for ultrasoft and PAW",
            setup.density_cutoff(),
            range(80., 1200., 20., "Ry", (needed, needed * 1.6)),
        ),
        make.number(
            "conv_thr",
            "Electronic convergence",
            "Done when the energy is this near to its end",
            1e-6,
            powers(1e-4, 1e-13, 1., "Ry", (1e-7, 1e-10)),
        ),
        make.number(
            "electron_maxstep",
            "Max. electronic steps",
            "Gives up after so many",
            100.,
            range(20., 300., 10., "", (60., 200.)),
        ),
        make.number(
            "mixing_beta",
            "Mixing",
            "How much of the new density is taken. Less is safer",
            0.7,
            range(0.05, 0.9, 0.05, "", (0.3, 0.7)),
        ),
        make.choice(
            "diagonalization",
            "Electronic algorithm",
            "Davidson is the fastest. The others need less memory",
            &[("david", "Davidson"), ("cg", "Conjugate gradient"), ("paro", "ParO")],
            if david.is_empty() || david == "davidson" { "david".into() } else { david },
        ),
    ]
}

fn filling(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let way = setup.filling();
    let all = [
        ("fixed", "Fixed (only with a gap)"),
        ("gaussian", "Gaussian (always safe)"),
        ("cold", "Cold smearing (metals)"),
        ("mp", "Methfessel-Paxton (metals)"),
        ("fd", "Fermi-Dirac (real temperature)"),
        ("tetrahedra_opt", "Tetrahedra (exact energies)"),
    ];
    let look = Look {
        id: "filling",
        tag: "occupations",
        name: "Occupations",
        hint: "How levels are filled. Depends on whether it is a metal",
    };
    let mut fields = vec![make.field(look, with_own(options(&all), &way), way.clone())];
    if setup.is_smeared() {
        let good = if matches!(way.as_str(), "cold" | "mp") { (0.01, 0.03) } else { (0.002, 0.01) };
        let control = range(0.002, 0.05, 0.002, "Ry", good);
        let hint = "Wider converges faster, but is less exact";
        fields.push(make.number("degauss", "Smearing width", hint, 0., control));
    }
    if matches!(setup.task(), Task::Dos | Task::Bands) || setup.input.get("nbnd").is_some() {
        let usual = setup.usual_bands().unwrap_or(20) as f64;
        let control = range(1., (usual * 3.).max(20.), 1., "", (usual, usual * 2.));
        let hint = "With empty ones, or there is nothing above the gap";
        fields.push(make.number("nbnd", "Bands", hint, (usual / 1.3).round(), control));
    }
    fields
}

fn magnetism(make: &Maker) -> Vec<Field> {
    let start = |(index, one): (usize, &crate::atoms::Species)| {
        let (id, tag) = (format!("start-{index}"), format!("starting_magnetization({})", index + 1));
        let look = Look {
            id: &id,
            tag: &tag,
            name: &format!("Start of {}", one.label),
            hint: "1: all its electrons have spin up. -1: spin down",
        };
        let value = written(make.setup.number(&tag, 0.));
        make.field(look, range(-1., 1., 0.1, "", (-1., 1.)), value)
    };
    make.setup.species.iter().enumerate().map(start).collect()
}

fn physics(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let functional = setup.functional();
    let files =
        setup.files_functional().map_or("As the files say".into(), |name| format!("{name} (as the files)"));
    let all = [("files", files.as_str()), ("pbesol", "PBEsol"), ("hse", "HSE06")];
    let look = Look {
        id: "functional",
        tag: "input_dft",
        name: "Functional",
        hint: "It is best to take the one that the pseudopotentials were made for",
    };
    let mut field = make.field(look, with_own(options(&all), &functional), functional);
    // What the files say is as good as a value.
    field.is_set = true;
    let way = attraction(setup);
    let look = Look {
        id: "vdw",
        tag: "vdw_corr",
        name: "Van der Waals correction",
        hint: "For layers, molecules and surfaces",
    };
    let all = [("none", "None"), ("d3", "D3"), ("d3bj", "D3-BJ")];
    let mut fields = vec![field, make.field(look, with_own(options(&all), &way), way)];
    for (index, one) in setup.species.iter().enumerate() {
        let Some(shell) = setup.shell(index) else { continue };
        let (id, name) = (format!("hubbard-{index}"), format!("Hubbard U of {} {shell}", one.label));
        let hint = "0: none. Take it from work on similar materials";
        let look = Look { id: &id, tag: "", name: &name, hint };
        fields.push(make.field(look, range(0., 10., 0.5, "eV", (0., 6.)), written(setup.hubbard(index))));
    }
    if setup.crystal.is_empty_along(2) || setup.input.get("assume_isolated").is_some() {
        let now = setup.word("assume_isolated");
        let now = if now.is_empty() { "none".into() } else { now };
        let hint = "Keeps a layer from feeling its copies above and below";
        let all = [("none", "As a crystal"), ("2d", "As a single layer")];
        fields.push(make.choice("assume_isolated", "Around the layer", hint, &all, now));
    }
    fields
}

fn motion(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let task = setup.task();
    if task == Task::Heat {
        let way = setup.word("ion_temperature");
        return vec![
            make.number(
                "tempw",
                "Temperature",
                "How strongly the atoms move",
                300.,
                range(0., 3000., 50., "K", (100., 1500.)),
            ),
            make.number(
                "nstep",
                "Number of steps",
                "Stops after so many",
                50.,
                range(500., 20000., 500., "", (2000., 20000.)),
            ),
            make.number(
                "dt",
                "Time step",
                "20 are 0.97 fs. Hydrogen needs about 10",
                20.,
                range(5., 80., 5., "", (10., 40.)),
            ),
            make.choice(
                "ion_temperature",
                "Thermostat",
                "What keeps the temperature",
                &[
                    ("svr", "Stochastic rescaling"),
                    ("berendsen", "Berendsen"),
                    ("andersen", "Andersen"),
                    ("initial", "Only at the start"),
                    ("not_controlled", "None"),
                ],
                if way.is_empty() { "not_controlled".into() } else { way },
            ),
        ];
    }
    let mut fields = vec![];
    if task == Task::Cell {
        let all = [
            ("all", "Shape and size"),
            ("volume", "Size only"),
            ("shape", "Shape only"),
            ("2dxy", "Only in the plane"),
        ];
        let now = setup.word("cell_dofree");
        let now = if now.is_empty() { "all".into() } else { now };
        fields.push(make.choice(
            "cell_dofree",
            "What of the cell may change",
            "Besides the atoms",
            &all,
            now,
        ));
        let control = range(-100., 500., 10., "kbar", (0., 0.));
        fields.push(make.number("press", "Pressure", "0 for the cell as it is in air", 0., control));
    }
    fields.push(make.number(
        "forc_conv_thr",
        "Force convergence",
        "Done when all forces are smaller. 0.001 is 0.026 eV/Å",
        1e-3,
        powers(1e-2, 1e-5, 1., "Ry/bohr", (1e-4, 1e-3)),
    ));
    fields.push(make.number(
        "etot_conv_thr",
        "Energy convergence",
        "The energy also has to change less than this",
        1e-4,
        powers(1e-3, 1e-7, 1., "Ry", (1e-6, 1e-4)),
    ));
    let steps = range(0., 300., 10., "", (50., 200.));
    fields.push(make.number("nstep", "Max. ionic steps", "Stops after so many", 50., steps));
    let way = setup.word("ion_dynamics");
    let mut all = vec![("bfgs", "BFGS (fast)"), ("damp", "Damped")];
    if task == Task::Relax {
        all.push(("fire", "FIRE (steady)"));
    }
    let way = if way.is_empty() { "bfgs".into() } else { way };
    fields.push(make.choice(
        "ion_dynamics",
        "Relaxation method",
        "How the atoms follow the forces",
        &all,
        way,
    ));
    fields
}

fn output(make: &Maker) -> Vec<Field> {
    let setup = make.setup;
    let way = setup.word("disk_io");
    let usual = if setup.task() == Task::Energy { "low" } else { "medium" };
    vec![
        make.words("prefix", "Name", "All steps of one material need the same", "pwscf"),
        make.words("outdir", "Folder of the results", "All steps need the same", "./"),
        make.choice(
            "disk_io",
            "What gets saved",
            "The next step reads the density and the orbitals",
            &[
                ("low", "At the end (more memory)"),
                ("medium", "On the way (less memory)"),
                ("none", "Nothing"),
            ],
            if way.is_empty() { usual.into() } else { way },
        ),
    ]
}
