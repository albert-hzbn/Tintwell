//! What the form does with the files, from the first ones to all its suggestions.

use calculation::controls::written;
use extension::form::{Control, Field};

use super::{settings::ALL, *};

const SALT: &str = "NiO\n1\n0 2.1 2.1\n2.1 0 2.1\n2.1 2.1 0\nNi O\n1 1\nDirect\n0 0 0\n.5 .5 .5\n";

/// A folder of its own, and what the editor does with the answers.
struct Desk {
    folder: std::path::PathBuf,
    texts: Vec<(String, String)>,
    kept: Kept,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let folder = std::env::temp_dir().join(format!("vasp-input-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Desk { folder, texts: vec![], kept: Kept::default() }
    }

    fn ask(&mut self, chosen: &str, set: Option<(&str, &str)>) -> Form {
        let path = self.folder.join("INCAR");
        let ask = Fill {
            texts: self.texts.clone(),
            chosen: chosen.into(),
            set: set.map(|(id, value)| (id.into(), value.into())),
        };
        let folder = Folder { path: &path, beside: None };
        let names = names(&path);
        let Ok(form) = fill(&folder, &names, &mut self.kept, ask) else { panic!("no form") };
        for (name, text) in &form.files {
            self.texts.retain(|(old, _)| old != name);
            self.texts.push((name.clone(), text.clone()));
        }
        form
    }

    fn text(&self, name: &str) -> &str {
        self.texts.iter().find(|(open, _)| open == name).map_or("", |(_, text)| text)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn both_files_are_made_from_nothing() {
    let mut desk = Desk::new("new");
    std::fs::write(desk.folder.join("POSCAR"), SALT).unwrap();
    let form = desk.ask("", None);
    assert_eq!(form.files.len(), 2);
    let incar = desk.text("INCAR");
    for part in ["SYSTEM", "ENCUT    = 520", "ISPIN    = 2", "MAGMOM   = 5 0.6", "IBRION   = 2"] {
        assert!(incar.contains(part), "{part} is missing in\n{incar}");
    }
    assert!(desk.text("KPOINTS").contains("Gamma"));
    // Only looking changes nothing.
    assert!(desk.ask("ENCUT", None).files.is_empty());
}

#[test]
fn own_files_only_change_where_they_should() {
    let mut desk = Desk::new("own");
    let own = "# my notes\r\nencut = 400 ! low\r\nMYTAG = 7\r\nISMEAR = 2\r\nIBRION = 5\r\nNSW = 1\r\n";
    desk.texts.push(("INCAR".into(), own.into()));
    let form = desk.ask("", None);
    assert!(form.files.is_empty() && form.notes[0].is_problem, "it was not asked to change anything");
    // Values that are not in the list are still shown.
    let field = |form: &Form, id: &str| {
        form.groups.iter().flat_map(|g| &g.fields).find(|f| f.id == id).cloned().unwrap()
    };
    assert_eq!((field(&form, "ISMEAR").value.as_str(), field(&form, "IBRION").value.as_str()), ("2", "5"));
    assert!(!field(&form, "k1").is_set && !field(&form, "EDIFF").is_set && field(&form, "ENCUT").is_set);

    let form = desk.ask("ENCUT", Some(("ENCUT", "500")));
    assert_eq!(form.files.len(), 1, "KPOINTS was not touched");
    let text = desk.text("INCAR");
    assert!(text.contains("encut = 500 ! low") && text.contains("MYTAG = 7") && text.contains("# my notes"));
    // A wrong value stays in the field, but not in the file.
    let form = desk.ask("ENCUT", Some(("ENCUT", "much")));
    assert!(form.files.is_empty());
    assert_eq!(
        (field(&form, "ENCUT").value.as_str(), field(&form, "ENCUT").problem.is_empty()),
        ("much", false)
    );
    // KPOINTS comes with the first change to it.
    let form = desk.ask("k2", Some(("k2", "7")));
    assert!(form.files.iter().any(|(name, text)| name == "KPOINTS" && text.contains(" 7 ")));
    // Taking a setting out.
    desk.ask("EDIFF", Some(("ISMEAR", "")));
    assert!(!desk.text("INCAR").contains("ISMEAR"));
}

#[test]
fn points_by_hand_stay() {
    let mut desk = Desk::new("hand");
    let own = "mine\n2\nReciprocal\n0 0 0 1\n.5 0 0 1\n";
    desk.texts.push(("KPOINTS".into(), own.into()));
    desk.ask("", None);
    assert_eq!(desk.text("KPOINTS"), own);
    desk.ask("", Some(("ENCUT", "450")));
    assert_eq!(desk.text("KPOINTS"), own);
    desk.ask("", Some(("own-points", "grid")));
    assert!(desk.text("KPOINTS").contains("Gamma"));
}

#[test]
fn warnings_come_where_they_belong() {
    let mut desk = Desk::new("warn");
    std::fs::write(desk.folder.join("POSCAR"), "Cu\n3.6\n0 .5 .5\n.5 0 .5\n.5 .5 0\nCu\n1\nDirect\n0 0 0\n")
        .unwrap();
    desk.ask("", None);
    let mut problem = |id: &str, set: (&str, &str)| {
        let form = desk.ask(id, Some(set));
        let mut fields = form.groups.into_iter().flat_map(|g| g.fields);
        fields.find(|f| f.id == id).unwrap_or_else(|| panic!("no {id}")).problem
    };
    assert!(problem("ISMEAR", ("ISMEAR", "1")).is_empty());
    assert!(problem("ISMEAR", ("ISMEAR", "-5")).contains("Forces in metals"));
    assert!(problem("center", ("center", "around")).contains("symmetry"));
    assert!(problem("ISPIN", ("ISPIN", "on")).is_empty());
    assert!(problem("MAGMOM", ("MAGMOM", "2*1")).contains("2 moments for 1 atoms"));
    assert!(problem("ENCUT", ("ENCUT", "250")).contains("Too low"));
}

#[test]
fn a_poscar_is_made_from_another_file() {
    let mut desk = Desk::new("structure");
    let cif = "data_NiO\n_cell_length_a 4.2\n_cell_length_b 4.2\n_cell_length_c 4.2\n_cell_angle_alpha 90\n_cell_angle_beta 90\n_cell_angle_gamma 90\n_symmetry_space_group_name_H-M 'F m -3 m'\nloop_\n_atom_site_label\n_atom_site_type_symbol\n_atom_site_fract_x\n_atom_site_fract_y\n_atom_site_fract_z\nNi1 Ni 0 0 0\nO1 O 0.5 0.5 0.5\n";
    std::fs::write(desk.folder.join("NiO.cif"), cif).unwrap();
    std::fs::write(desk.folder.join("broken.cif"), "data_x\n").unwrap();
    let form = desk.ask("", Some(("task", "energy")));
    assert_eq!(form.groups[0].fields[0].id, "structure");
    assert!(!form.groups[0].fields[0].problem.is_empty());
    let form = desk.ask("structure", Some(("structure", "broken.cif")));
    assert!(form.groups[0].fields[0].problem.contains("broken.cif") && form.files.is_empty());
    // The settings follow the material, and the task stays.
    let form = desk.ask("structure", Some(("structure", "NiO.cif")));
    assert_eq!(form.groups[0].fields[0].value, "energy");
    assert!(desk.text("POSCAR").contains("Ni O\n4 4\nDirect\n"), "{}", desk.text("POSCAR"));
    assert!(desk.text("INCAR").contains("MAGMOM   = 4*5 4*0.6"), "{}", desk.text("INCAR"));
    // Settings of the user do not follow.
    let mut desk = Desk::new("structure-own");
    std::fs::write(desk.folder.join("NiO.cif"), cif).unwrap();
    desk.ask("", None);
    desk.ask("", Some(("ENCUT", "444")));
    let before = desk.text("INCAR").to_owned();
    desk.ask("", Some(("structure", "NiO.cif")));
    assert_eq!(desk.text("INCAR"), before);
    assert!(!desk.text("POSCAR").is_empty());
}

/// Taking what is suggested never leaves the same problem.
#[test]
fn suggestions_solve_problems() {
    const COPPER: &str = "Cu\n3.6\n0 .5 .5\n.5 0 .5\n.5 .5 0\nCu\n1\nDirect\n0 0 0\n";
    let mut count = 0;
    for (poscar, sets) in [
        (COPPER, &[("ISMEAR", "-5"), ("center", "around"), ("SIGMA", "0.5"), ("ENCUT", "250")][..]),
        (COPPER, &[("functional", "hse"), ("ALGO", "Fast"), ("LREAL", "Auto"), ("EDIFFG", "0.01")]),
        (SALT, &[("ISMEAR", "1"), ("ISPIN", "off"), ("EDIFF", "0.01"), ("ENCUT", "250")]),
        (SALT, &[("MAGMOM", "3*1"), ("SIGMA", "0.4"), ("task", "cell"), ("ENCUT", "400")]),
        (SALT, &[("task", "energy"), ("LCHARG", "off"), ("task", "md"), ("POTIM", "5")]),
        (
            SALT,
            &[("task", "vibrations"), ("POTIM", "0.3"), ("NCORE", "4"), ("LREAL", "Auto"), ("EDIFF", "1e-4")],
        ),
        (SALT, &[("LSORBIT", "on"), ("MAGMOM", "2*1"), ("functional", "mbj"), ("IBRION", "8")]),
    ] {
        let mut desk = Desk::new("solve");
        std::fs::write(desk.folder.join("POSCAR"), poscar).unwrap();
        desk.ask("", None);
        for (id, value) in sets {
            let form = desk.ask(id, Some((id, value)));
            let fields = form.groups.iter().flat_map(|group| &group.fields);
            for field in fields.filter(|field| !field.problem.is_empty()) {
                let better = field.suggested.clone();
                let better = better.unwrap_or_else(|| panic!("nothing better for {}", field.id));
                let before = desk.texts.clone();
                let form = desk.ask(&field.id, Some((&field.id, &better)));
                let mut after = form.groups.iter().flat_map(|group| &group.fields);
                let after = after.find(|other| other.id == field.id);
                let problem = after.map_or("", |after| &after.problem);
                assert_eq!(problem, "", "{} = {better}", field.id);
                desk.texts = before;
                count += 1;
            }
        }
    }
    assert!(count > 10, "only {count} problems");
    // What nobody has changed needs no advice.
    let mut desk = Desk::new("fresh");
    std::fs::write(desk.folder.join("POSCAR"), SALT).unwrap();
    for (_, task, _) in ALL {
        let form = desk.ask("task", Some(("task", task)));
        for field in form.groups.iter().flat_map(|group| &group.fields) {
            assert_eq!((&field.suggested, field.problem.as_str()), (&None, ""), "{} for {task}", field.id);
        }
    }
}

fn field(form: &Form, id: &str) -> Field {
    let mut fields = form.groups.iter().flat_map(|group| &group.fields);
    fields.find(|field| field.id == id).unwrap_or_else(|| panic!("no {id}")).clone()
}

/// What a POTCAR says about nickel and oxygen.
const FILES: &str = "   VRHFIN =Ni:\n   ENMAX  =  269.532; ENMIN  =  202.149 eV\n   POMASS =   58.690; ZVAL   =   10.000\n   VRHFIN =O: s2p4\n   ENMAX  =  400.000; ENMIN  =  300.000 eV\n   POMASS =   16.000; ZVAL   =    6.000\n";

#[test]
fn light_and_vibrations_have_what_they_need() {
    let mut desk = Desk::new("light");
    std::fs::write(desk.folder.join("POSCAR"), SALT).unwrap();
    std::fs::write(desk.folder.join("POTCAR"), FILES).unwrap();
    desk.ask("", None);
    let form = desk.ask("", Some(("task", "optics")));
    for part in ["LOPTICS  = .TRUE.", "NBANDS   = 32 ", "CSHIFT   = 0.1 ", "NEDOS    = 2001 "] {
        assert!(desk.text("INCAR").contains(part), "{part} is missing in\n{}", desk.text("INCAR"));
    }
    assert!(form.groups[1].name == "Light" && !form.groups[1].is_folded);
    assert!(field(&desk.ask("", Some(("NBANDS", "12"))), "NBANDS").problem.contains("Too few"));
    let form = desk.ask("", Some(("task", "vibrations")));
    let text = desk.text("INCAR");
    for part in ["IBRION   = 6 ", "NFREE    = 2 ", "POTIM    = 0.015 ", "EDIFF    = 1E-07 ", "ISIF     = 2 "]
    {
        assert!(text.contains(part), "{part} is missing in\n{text}");
    }
    assert!(!text.contains("LOPTICS") && !text.contains("NBANDS"), "{text}");
    assert_eq!(field(&form, "elastic").value, "off");
    desk.ask("", Some(("elastic", "on")));
    // It is still the same task, although the cell may change.
    assert_eq!(field(&desk.ask("", None), "task").value, "vibrations");
    assert!(desk.text("INCAR").contains("ISIF     = 3 "));
    assert!(field(&desk.ask("", Some(("NCORE", "4"))), "NCORE").problem.contains("stops"));
    desk.ask("", Some(("task", "relax")));
    assert!(!desk.text("INCAR").contains("NFREE"), "{}", desk.text("INCAR"));
}

#[test]
fn heating_up_keeps_both_temperatures() {
    let mut desk = Desk::new("heat");
    std::fs::write(desk.folder.join("POSCAR"), SALT).unwrap();
    desk.ask("", None);
    desk.ask("", Some(("task", "md")));
    desk.ask("", Some(("TEBEG", "500")));
    assert!(desk.text("INCAR").contains("TEEND    = 500 "), "{}", desk.text("INCAR"));
    desk.ask("", Some(("TEEND", "1500")));
    desk.ask("", Some(("TEBEG", "300")));
    assert!(
        desk.text("INCAR").contains("TEBEG    = 300 ") && desk.text("INCAR").contains("TEEND    = 1500 ")
    );
    desk.ask("", Some(("thermostat", "langevin")));
    assert!(desk.text("INCAR").contains("LANGEVIN_GAMMA = 10 10") && !desk.text("INCAR").contains("SMASS"));
}

#[test]
fn only_a_layer_has_a_dipole_correction() {
    let mut desk = Desk::new("dipole");
    let layer = "C\n1\n2.46 0 0\n-1.23 2.13 0\n0 0 20\nC\n2\nDirect\n0 0 .5\n.333333 .666667 .5\n";
    std::fs::write(desk.folder.join("POSCAR"), layer).unwrap();
    desk.ask("", None);
    let before = desk.text("INCAR").to_owned();
    desk.ask("", Some(("dipole", "on")));
    assert!(desk.text("INCAR").contains("LDIPOL   = .TRUE.") && desk.text("INCAR").contains("IDIPOL   = 3 "));
    desk.ask("", Some(("dipole", "off")));
    assert_eq!(desk.text("INCAR"), before);
    std::fs::write(desk.folder.join("POSCAR"), SALT).unwrap();
    let form = desk.ask("", None);
    assert!(form.groups.iter().flat_map(|group| &group.fields).all(|field| field.id != "dipole"));
}

#[test]
fn the_form_says_in_a_sentence_what_it_does() {
    let mut desk = Desk::new("summary");
    std::fs::write(desk.folder.join("POSCAR"), SALT).unwrap();
    std::fs::write(desk.folder.join("POTCAR"), FILES).unwrap();
    desk.ask("", None);
    desk.ask("", Some(("LDAU", "on")));
    let form = desk.ask("", Some(("charge", "1")));
    let wanted = "Relaxes the atoms of NiO with PBE + U, 520 eV, 9×9×9 k-points, spins and a charge of 1 e.";
    assert_eq!(form.summary, wanted);
    let form = desk.ask("", Some(("LSORBIT", "on")));
    assert!(
        form.summary.contains("spin-orbit") && form.notes.iter().any(|note| note.text.contains("vasp_ncl"))
    );
    assert!(field(&form, "MAGMOM").problem.is_empty(), "{}", field(&form, "MAGMOM").value);
}

/// Every field in every task can be explained and moved to both ends, and the editor can draw it.
#[test]
fn every_field_has_its_picture() {
    // Each task has a folder and a thread of its own.
    std::thread::scope(|scope| {
        for (name, poscar) in [("none", ""), ("salt", SALT)] {
            for (_, task, _) in ALL {
                scope.spawn(move || look_at_every_field(name, poscar, task));
            }
        }
    });
}

fn look_at_every_field(name: &str, poscar: &str, task: &str) {
    let mut desk = Desk::new(&format!("all-{name}-{task}"));
    if !poscar.is_empty() {
        std::fs::write(desk.folder.join("POSCAR"), poscar).unwrap();
        std::fs::write(desk.folder.join("POTCAR"), FILES).unwrap();
    }
    let form = desk.ask("task", Some(("task", task)));
    assert_eq!(form.groups[0].fields[0].value, task);
    let start = desk.texts.clone();
    for field in form.groups.iter().flat_map(|group| group.fields.clone()) {
        let values = match &field.control {
            Control::Switch => vec!["on".into(), "off".into()],
            Control::Choice(all) => all.iter().map(|(value, _)| value.clone()).collect(),
            Control::Cards(all) => all.iter().map(|card| card.value.clone()).collect(),
            Control::Number(range) => {
                vec![written(range.from), written(range.to)]
            }
            Control::Words => vec![field.value.clone()],
        };
        for value in values {
            desk.texts = start.clone();
            let form = desk.ask(&field.id, Some((&field.id, &value)));
            let details = &form.details;
            assert!(!details.title.is_empty() && !details.caption.is_empty(), "{}", field.id);
            assert!(!details.pictures.is_empty() && !details.paragraphs.is_empty(), "{}", field.id);
            let size = extension_size(&form);
            assert!(size < 1_500_000, "{} = {value} needs {size} bytes", field.id);
            if value == field.value && !["task", "quality"].contains(&field.id.as_str()) {
                let same = desk.texts == start;
                assert!(same || !field.is_set, "{} = {value} changed something else", field.id);
            }
        }
    }
}

/// About how much is sent.
fn extension_size(form: &Form) -> usize {
    let text = format!("{:?}", form.details.pictures);
    assert!(!text.contains("NaN") && !text.contains("inf"), "{} cannot be drawn", form.chosen);
    text.len() / 2
}
