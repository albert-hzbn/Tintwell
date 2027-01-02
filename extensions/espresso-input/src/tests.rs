//! What the form does with inputs, from the first one to all its suggestions.

use calculation::{controls::written, task::TASKS};
use extension::form::{Control, Field};

use super::*;

const NICKEL: &str = "data_NiO\n_cell_length_a 4.2\n_cell_length_b 4.2\n_cell_length_c 4.2\n_cell_angle_alpha 90\n_cell_angle_beta 90\n_cell_angle_gamma 90\nloop_\n_atom_site_label\n_atom_site_type_symbol\n_atom_site_fract_x\n_atom_site_fract_y\n_atom_site_fract_z\nNi1 Ni 0 0 0\nO1 O 0.5 0.5 0.5\n";
const COPPER: &str = "Cu\n3.6\n0 .5 .5\n.5 0 .5\n.5 .5 0\nCu\n1\nDirect\n0 0 0\n";
const LAYER: &str = "C\n1\n2.46 0 0\n-1.23 2.1304 0\n0 0 15\nC\n2\nDirect\n0 0 0.5\n.333333 .666667 0.5\n";

/// The start of a pseudopotential.
fn upf(element: &str, kind: &str, functional: &str, electrons: f64, cutoffs: [f64; 2]) -> String {
    let [waves, density] = cutoffs;
    format!(
        "<UPF version=\"2.0.1\">\n<PP_HEADER element=\"{element}\" pseudo_type=\"{kind}\" has_so=\"false\" \
         functional=\"{functional}\" z_valence=\"{electrons}\" wfc_cutoff=\"{waves}\" rho_cutoff=\"{density}\"/>\n"
    )
}

/// A folder of its own, and what the editor does with the answers.
struct Desk {
    folder: std::path::PathBuf,
    texts: Vec<(String, String)>,
    library: Library,
}

impl Desk {
    /// With pseudopotentials for some elements, and other files.
    fn new(name: &str, files: &[(&str, &str)]) -> Desk {
        let folder = std::env::temp_dir().join(format!("espresso-input-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("pseudo")).unwrap();
        for (element, electrons, cutoffs) in [
            ("Si", 4., [30., 240.]),
            ("Ni", 18., [50., 400.]),
            ("O", 6., [45., 360.]),
            ("Cu", 11., [45., 360.]),
            ("C", 4., [40., 320.]),
        ] {
            let text = upf(element, "PAW", "PBE", electrons, cutoffs);
            std::fs::write(folder.join(format!("pseudo/{element}.pbe.UPF")), text).unwrap();
        }
        std::fs::write(folder.join("pseudo/O.pz.UPF"), upf("O", "NC", "SLA PZ NOGX NOGC", 6., [70., 0.]))
            .unwrap();
        for (name, text) in files {
            std::fs::write(folder.join(name), text).unwrap();
        }
        Desk { folder, texts: vec![], library: Library::default() }
    }

    fn ask(&mut self, chosen: &str, set: Option<(&str, &str)>) -> Form {
        let path = self.folder.join("pw.in");
        let ask = Fill {
            texts: self.texts.clone(),
            chosen: chosen.into(),
            set: set.map(|(id, value)| (id.into(), value.into())),
        };
        let folder = Folder { path: &path, beside: None };
        let Ok(form) = fill(&folder, "pw.in", &mut self.library, ask) else { panic!("no form") };
        for (name, text) in &form.files {
            self.texts.retain(|(old, _)| old != name);
            self.texts.push((name.clone(), text.clone()));
        }
        form
    }

    fn set(&mut self, id: &str, value: &str) -> Form {
        self.ask(id, Some((id, value)))
    }

    fn text(&self) -> &str {
        self.texts.first().map_or("", |(_, text)| text)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn fields(form: &Form) -> impl Iterator<Item = &Field> {
    form.groups.iter().flat_map(|group| &group.fields)
}

fn field(form: &Form, id: &str) -> Field {
    fields(form).find(|field| field.id == id).unwrap_or_else(|| panic!("no {id}")).clone()
}

#[test]
fn an_input_is_made_from_the_only_structure() {
    let mut desk = Desk::new("only", &[("NiO.cif", NICKEL)]);
    let form = desk.ask("", None);
    let text = desk.text();
    for part in [
        "calculation      = 'relax'",
        "pseudo_dir       = './pseudo/'",
        "ecutwfc          = 60 ",
        "ecutrho          = 480 ",
        "nspin            = 2 ",
        "starting_magnetization(1) = 0.3",
        "Ni.pbe.UPF",
        "O.pbe.UPF",
        "CELL_PARAMETERS angstrom",
        "K_POINTS automatic",
    ] {
        assert!(text.contains(part), "{part} is missing in\n{text}");
    }
    assert!(form.notes.iter().all(|note| !note.is_problem), "{:?}", form.notes);
    // Only looking changes nothing.
    assert!(desk.ask("ecutwfc", None).files.is_empty());
}

#[test]
fn a_structure_replaces_the_example() {
    let mut desk = Desk::new("choose", &[("NiO.cif", NICKEL), ("POSCAR", COPPER), ("bad.cif", "data_x\n")]);
    let form = desk.set("task", "energy");
    assert!(form.about.contains("example") && desk.text().starts_with('!'), "{}", desk.text());
    assert!(!field(&form, "structure").problem.is_empty());
    let form = desk.set("structure", "bad.cif");
    assert!(field(&form, "structure").problem.contains("bad.cif") && form.files.is_empty());
    let form = desk.set("structure", "POSCAR");
    // The settings follow the material, and the task stays.
    assert_eq!(
        (field(&form, "task").value.as_str(), field(&form, "filling").value.as_str()),
        ("energy", "cold")
    );
    assert!(!desk.text().contains("example") && form.title == "Cu", "{}", desk.text());

    // Settings of the user do not follow.
    let mut desk = Desk::new("choose-own", &[("NiO.cif", NICKEL), ("POSCAR", COPPER)]);
    desk.set("ecutwfc", "77");
    let form = desk.set("structure", "NiO.cif");
    assert_eq!(field(&form, "ecutwfc").value, "77");
    assert!(desk.text().contains("Ni.pbe.UPF") && !desk.text().contains("Si"), "{}", desk.text());
}

#[test]
fn own_inputs_only_change_where_they_should() {
    let own = "! my notes\n&control\n calculation = 'scf', mykey = 3\n pseudo_dir='pseudo'\n/\n&system\n ibrav=2, celldm(1)=10.26, nat=2, ntyp=1, ecutwfc=40 ! low\n/\n&electrons\n/\nATOMIC_SPECIES\nSi 28.086 Si.pbe.UPF\nATOMIC_POSITIONS alat\nSi 0 0 0\nSi .25 .25 .25\nK_POINTS tpiba\n1\n0 0 0 1\n";
    let mut desk = Desk::new("own", &[]);
    desk.texts.push(("pw.in".into(), own.into()));
    let form = desk.ask("", None);
    assert!(form.files.is_empty(), "it was not asked to change anything");
    assert!(form.title.contains("Si"), "{}", form.title);
    assert!(!field(&form, "conv_thr").is_set && field(&form, "ecutwfc").is_set);
    assert_eq!(field(&form, "own-points").value, "own");
    desk.set("ecutwfc", "45");
    assert_eq!(desk.text(), own.replace("ecutwfc=40", "ecutwfc=45"));
    // A wrong value stays in the field, but not in the input.
    for (id, value) in [("ecutwfc", "much"), ("prefix", "a'b"), ("mixing_beta", "3"), ("file-0", "")] {
        let form = desk.set(id, value);
        assert!(form.files.is_empty() && !field(&form, id).problem.is_empty(), "{id}");
        assert_eq!(field(&form, id).value, value);
    }
}

#[test]
fn cutoffs_follow_the_pseudopotentials() {
    let mut desk = Desk::new("files", &[("NiO.cif", NICKEL)]);
    let form = desk.ask("", None);
    assert_eq!(field(&form, "quality").value, "normal");
    let form = desk.set("file-1", "O.pz.UPF");
    assert!(field(&form, "file-1").problem.contains("LDA"), "{:?}", field(&form, "file-1"));
    assert_eq!(field(&form, "file-1").suggested.as_deref(), Some("O.pbe.UPF"));
    assert_eq!(
        (field(&form, "quality").value.as_str(), field(&form, "ecutwfc").value.as_str()),
        ("normal", "85")
    );
    let form = desk.set("file-1", "Gone.UPF");
    assert!(field(&form, "file-1").problem.contains("not in the folder"));
}

#[test]
fn damaged_inputs_do_no_harm() {
    let mut desk = Desk::new("damaged", &[]);
    let whole = {
        desk.ask("", None);
        desk.text().to_owned()
    };
    for end in (0..whole.len()).step_by(7).filter(|end| whole.is_char_boundary(*end)) {
        desk.texts = vec![("pw.in".into(), whole[..end].into())];
        desk.set("task", "bands");
        desk.set("nspin", "on");
    }
    for (old, new) in [
        ("nat              = 2", "nat = 99999999999"),
        ("0.0000000000", "NaN"),
        ("ibrav            = 0", "ibrav = 77"),
    ] {
        desk.texts = vec![("pw.in".into(), whole.replace(old, new))];
        desk.ask("", None);
    }
}

/// Taking what is suggested never leaves the same problem.
#[test]
fn suggestions_solve_problems() {
    let mut count = 0;
    for (name, text, sets) in [
        ("a.cif", NICKEL, &[("nspin", "off"), ("filling", "mp"), ("degauss", "0.05"), ("ecutwfc", "20")][..]),
        (
            "a.cif",
            NICKEL,
            &[
                ("ecutrho", "100"),
                ("start-0", "0"),
                ("functional", "hse"),
                ("file-1", "O.pz.UPF"),
                ("conv_thr", "0.01"),
            ],
        ),
        ("a.cif", NICKEL, &[("filling", "fixed"), ("task", "md"), ("dt", "70"), ("mixing_beta", "0.9")]),
        ("POSCAR", COPPER, &[("filling", "fixed"), ("task", "bands"), ("nbnd", "3"), ("functional", "hse")]),
        ("POSCAR", COPPER, &[("filling", "tetrahedra"), ("task", "energy"), ("disk_io", "none")]),
        (
            "POSCAR",
            LAYER,
            &[("task", "cell"), ("cell_dofree", "all"), ("shift", "half"), ("pseudo_dir", "nowhere")],
        ),
    ] {
        let mut desk = Desk::new("solve", &[(name, text)]);
        desk.ask("", None);
        for (id, value) in sets {
            let form = desk.set(id, value);
            for field in fields(&form).filter(|field| !field.problem.is_empty()) {
                // Nothing helps if there is no file, except for another folder.
                if desk.text().contains("'nowhere'") && field.id != "pseudo_dir" {
                    continue;
                }
                let better = field.suggested.clone();
                let better =
                    better.unwrap_or_else(|| panic!("nothing better for {}: {}", field.id, field.problem));
                let before = desk.texts.clone();
                let form = desk.set(&field.id, &better);
                let after = fields(&form).find(|other| other.id == field.id);
                assert_eq!(after.map_or("", |after| &after.problem), "", "{} = {better}", field.id);
                desk.texts = before;
                count += 1;
            }
        }
    }
    assert!(count > 15, "only {count} problems");
}

/// What nobody has changed needs no advice.
#[test]
fn fresh_inputs_have_no_problems() {
    for (name, text) in [("a.cif", NICKEL), ("POSCAR", COPPER), ("POSCAR", LAYER)] {
        let mut desk = Desk::new("fresh", &[(name, text)]);
        for (_, task, _) in TASKS {
            for quality in ["quick", "normal", "precise"] {
                desk.set("task", task);
                let form = desk.set("quality", quality);
                assert_eq!(field(&form, "quality").value, quality, "{task}");
                for field in fields(&form) {
                    let (id, better) = (&field.id, (&field.suggested, field.problem.as_str()));
                    assert_eq!(better, (&None, ""), "{id} for {quality} {task}\n{}", desk.text());
                }
            }
        }
    }
}

/// With two nickel atoms, which can point against each other.
const PAIR: &str = "NiO\n1\n4.2 0 0\n0 4.2 0\n0 0 4.2\nNi O\n2 2\nDirect\n0 0 0\n.5 .5 0\n.5 .5 .5\n0 0 .5\n";

#[test]
fn an_antiferromagnet_has_two_kinds_of_an_element() {
    let mut desk = Desk::new("order", &[("POSCAR", PAIR)]);
    let form = desk.ask("", None);
    assert_eq!(field(&form, "order").value, "same");
    desk.set("hubbard-0", "5");
    let before = desk.text().to_owned();
    let form = desk.set("order", "alternate");
    assert_eq!(field(&form, "order").value, "alternate");
    let text = desk.text();
    for part in [
        "ntyp             = 3 ",
        "starting_magnetization(1) = 0.3",
        "starting_magnetization(2) = -0.3",
        "  Ni1 ",
        "  Ni2 ",
        "U Ni1-3d 5",
        "U Ni2-3d 5",
    ] {
        assert!(text.contains(part), "{part} is missing in\n{text}");
    }
    assert!(!text.contains("starting_magnetization(3)"), "{text}");
    assert_eq!(text.matches("Ni.pbe.UPF").count(), 2);
    assert!(form.notes.iter().all(|note| !note.is_problem), "{:?}", form.notes);
    assert!(fields(&form).all(|field| field.problem.is_empty()));
    // And back, without a trace.
    desk.set("order", "same");
    let words = |text: &str| {
        let mut all: Vec<_> =
            text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        all.sort();
        all
    };
    assert_eq!(words(desk.text()), words(&before));
}

#[test]
fn spin_orbit_coupling_takes_the_files_for_it() {
    let mut desk = Desk::new("orbit", &[("POSCAR", COPPER)]);
    let plain = upf("Cu", "PAW", "PBE", 11., [45., 360.]);
    let orbit = upf("Cu", "PAW", "PBE", 11., [60., 400.]).replace("has_so=\"false\"", "has_so=\"true\"");
    let form = desk.set("lspinorb", "on");
    assert!(field(&form, "lspinorb").problem.contains("rel") && desk.text().contains(".pbe.UPF"));
    desk.set("lspinorb", "off");
    std::fs::write(desk.folder.join("pseudo/Cu.pbe.UPF"), plain).unwrap();
    std::fs::write(desk.folder.join("pseudo/Cu.rel-pbe.UPF"), orbit).unwrap();
    desk.set("task", "bands");
    desk.set("nspin", "on");
    let form = desk.set("lspinorb", "on");
    let text = desk.text();
    assert!(text.contains("Cu.rel-pbe.UPF") && !text.contains("nspin"), "{text}");
    assert!(text.contains("noncolin         = .true.") && text.contains("starting_magnetization(1)"));
    // Each band holds one electron now, and the cutoffs are those of the new file.
    assert_eq!((field(&form, "nbnd").value.as_str(), field(&form, "ecutwfc").value.as_str()), ("15", "75"));
    assert_eq!((field(&form, "nspin").value.as_str(), &field(&form, "lspinorb").problem[..]), ("on", ""));
    let form = desk.set("lspinorb", "off");
    assert!(desk.text().contains("Cu.pbe.UPF") && !desk.text().contains("noncolin"), "{}", desk.text());
    assert_eq!((field(&form, "nspin").value.as_str(), field(&form, "nbnd").value.as_str()), ("on", "10"));
}

#[test]
fn a_dipole_is_corrected_in_the_empty_space() {
    let mut desk = Desk::new("dipole", &[("POSCAR", LAYER)]);
    desk.ask("", None);
    let before = desk.text().to_owned();
    let form = desk.set("dipole", "on");
    assert_eq!(field(&form, "dipole").value, "on");
    // The layer is in the middle, so the empty space is around the edge of the cell.
    for part in ["edir             = 3 ", "emaxpos          = 0.95 ", "eopreg           = 0.1 "] {
        assert!(desk.text().contains(part), "{part} is missing in\n{}", desk.text());
    }
    assert!(field(&desk.set("assume_isolated", "2d"), "dipole").problem.contains("not both"));
    desk.set("assume_isolated", "none");
    desk.set("dipole", "off");
    assert_eq!(desk.text(), before);
}

#[test]
fn charges_limits_and_mixing_are_written_as_pw_x_wants_them() {
    let mut desk = Desk::new("charge", &[("POSCAR", PAIR)]);
    desk.ask("", None);
    let before = desk.text().to_owned();
    for (id, value, usual, wanted) in [
        ("tot_charge", "-1", "0", "tot_charge       = -1 "),
        ("hours", "11.5", "0", "max_seconds      = 41400 "),
        ("mixing", "slow", "usual", "mixing_beta      = 0.1 "),
    ] {
        let form = desk.set(id, value);
        assert_eq!(field(&form, id).value, value);
        assert!(desk.text().contains(wanted), "{wanted} is missing in\n{}", desk.text());
        desk.set(id, usual);
        assert_eq!(desk.text(), before, "{id}");
    }
    assert!(field(&desk.set("tot_charge", "99"), "tot_charge").problem.contains("More than"));
}

#[test]
fn the_form_says_in_a_sentence_what_it_does() {
    let mut desk = Desk::new("summary", &[("POSCAR", COPPER)]);
    desk.ask("", None);
    let form = desk.set("quality", "quick");
    let wanted = "Relaxes the atoms of Cu with PBE, 45 Ry and 11×11×11 k-points.";
    assert_eq!(form.summary, wanted);
}

/// Every field in every task can be explained and moved to both ends, and the editor can draw it.
#[test]
fn every_field_has_its_picture() {
    // Each task has a folder and a thread of its own.
    std::thread::scope(|scope| {
        for (name, files) in [
            ("none", &[][..]),
            ("salt", &[("NiO.cif", NICKEL)]),
            ("layer", &[("POSCAR", LAYER)]),
            ("pair", &[("POSCAR", PAIR)]),
        ] {
            for (_, task, _) in TASKS {
                scope.spawn(move || look_at_every_field(name, files, task));
            }
        }
    });
}

fn look_at_every_field(name: &str, files: &[(&str, &str)], task: &str) {
    let mut desk = Desk::new(&format!("all-{name}-{task}"), files);
    let form = desk.set("task", task);
    assert_eq!(field(&form, "task").value, task);
    let start = desk.texts.clone();
    for field in fields(&form).cloned().collect::<Vec<_>>() {
        let values = match &field.control {
            Control::Switch => vec!["on".into(), "off".into()],
            Control::Choice(all) => all.iter().map(|(value, _)| value.clone()).collect(),
            Control::Cards(all) => all.iter().map(|card| card.value.clone()).collect(),
            Control::Number(range) => vec![written(range.from), written(range.to)],
            Control::Words => vec![field.value.clone()],
        };
        for value in values {
            desk.texts = start.clone();
            let form = desk.set(&field.id, &value);
            let details = &form.details;
            assert!(!details.title.is_empty() && !details.caption.is_empty(), "{}", field.id);
            assert!(!details.pictures.is_empty() && !details.paragraphs.is_empty(), "{}", field.id);
            let picture = format!("{:?}", details.pictures);
            assert!(!picture.contains("NaN") && !picture.contains("inf"), "{} = {value}", field.id);
            assert!(picture.len() < 3_000_000, "{} = {value} is too large", field.id);
            if value == field.value && field.id != "task" {
                let same = desk.texts == start;
                assert!(same || !field.is_set, "{} = {value} changed something else", field.id);
            }
        }
    }
}

/// Asks the real program whether it accepts the inputs. `PW` is the path of pw.x, and `PSEUDO` that of a folder
/// with pseudopotentials for Si, Ni, O, Cu and C.
#[test]
#[ignore = "needs pw.x"]
fn pw_x_accepts_all_inputs() {
    let (program, pseudo) = (std::env::var("PW").unwrap(), std::env::var("PSEUDO").unwrap());
    let sets: [&[(&str, &str)]; 10] = [
        &[],
        &[("nspin", "on"), ("vdw", "d3bj"), ("diagonalization", "cg")],
        &[("hubbard-0", "5"), ("filling", "fd"), ("shift", "half")],
        &[("assume_isolated", "2d"), ("vdw", "d3")],
        &[("functional", "hse"), ("filling", "gaussian")],
        &[("nspin", "on"), ("order", "alternate"), ("hubbard-0", "5")],
        &[("lspinorb", "on"), ("order", "alternate"), ("mixing", "slow")],
        &[("dipole", "on"), ("nspin", "on"), ("mixing_mode", "local-tf")],
        &[("tot_charge", "1"), ("hours", "2"), ("mixing", "gentle"), ("tstress", "on")],
        &[("lspinorb", "on"), ("dipole", "on"), ("tot_charge", "-1")],
    ];
    let materials = [("Si", ""), ("a.cif", NICKEL), ("POSCAR", COPPER), ("POSCAR", LAYER), ("POSCAR", PAIR)];
    // Each material has a folder and a thread of its own.
    let failed: Vec<String> = std::thread::scope(|scope| {
        let start = |(at, (name, text))| {
            let (program, pseudo) = (&program, &pseudo);
            scope.spawn(move || refused(program, pseudo, &format!("real-{at}"), name, text, &sets))
        };
        let threads: Vec<_> = materials.into_iter().enumerate().map(start).collect();
        threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
    });
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// What pw.x says against the inputs for one material.
fn refused(
    program: &str,
    pseudo: &str,
    desk: &str,
    name: &str,
    text: &str,
    sets: &[&[(&str, &str)]],
) -> Vec<String> {
    let mut failed = vec![];
    for (_, task, _) in TASKS {
        for set in sets {
            let mut desk = Desk::new(desk, &[]);
            if !text.is_empty() {
                std::fs::write(desk.folder.join(name), text).unwrap();
            }
            desk.set("pseudo_dir", pseudo);
            desk.set("task", task);
            for (id, value) in *set {
                let form = desk.ask("", None);
                // Not every material has every field.
                if fields(&form).any(|field| field.id == *id) {
                    desk.set(id, value);
                }
            }
            let form = desk.ask("", None);
            let known: Vec<_> = fields(&form).filter(|field| !field.problem.is_empty()).collect();
            // With this file it reads everything and stops before the first step. `nstep = 0` would do so only
            // if the atoms move.
            let stop = desk.folder.join("out").join(format!("{}.EXIT", field(&form, "prefix").value));
            std::fs::create_dir_all(desk.folder.join("out")).unwrap();
            std::fs::write(stop, "").unwrap();
            let input = desk.folder.join("pw.in");
            std::fs::write(&input, desk.text()).unwrap();
            let mut run = std::process::Command::new(program);
            let run = run.arg("-in").arg(&input).current_dir(&desk.folder);
            let run = run.env("OMP_NUM_THREADS", "1");
            let output = run.output().unwrap();
            let output = String::from_utf8_lossy(&output.stdout).into_owned();
            let lines: Vec<_> = output.lines().collect();
            let error = lines.iter().position(|line| line.contains("Error in routine"));
            let error = error.map(|at| lines[at..(at + 2).min(lines.len())].join(" "));
            // The second steps have nothing to go on with here.
            let is_next = error
                .as_ref()
                .is_some_and(|e| ["read_file", "read_conf", "charge"].iter().any(|word| e.contains(word)));
            let is_done =
                output.contains("JOB DONE") || (error.is_none() && output.contains("number of k points"));
            if !is_next && !is_done && known.is_empty() {
                let end = lines[lines.len().saturating_sub(12)..].join("\n");
                failed.push(format!("{name} {text:.2} {task} {set:?}: {}", error.unwrap_or(end)));
            }
        }
    }
    failed
}

/// Runs a first step and what follows it, with the same variables as above.
#[test]
#[ignore = "needs pw.x"]
fn pw_x_goes_on_after_an_energy() {
    let (program, pseudo) = (std::env::var("PW").unwrap(), std::env::var("PSEUDO").unwrap());
    let mut desk = Desk::new("steps", &[]);
    desk.set("pseudo_dir", &pseudo);
    desk.set("quality", "quick");
    for task in ["energy", "bands", "dos"] {
        desk.set("task", task);
        let input = desk.folder.join("pw.in");
        std::fs::write(&input, desk.text()).unwrap();
        let mut run = std::process::Command::new(&program);
        let run = run.arg("-in").arg(&input).current_dir(&desk.folder).env("OMP_NUM_THREADS", "1");
        let output = String::from_utf8_lossy(&run.output().unwrap().stdout).into_owned();
        assert!(output.contains("JOB DONE"), "{task}: {output}");
        let wanted = if task == "energy" { "convergence has been achieved" } else { "End of band structure" };
        assert!(output.contains(wanted), "{task}: {output}");
    }
}
