//! Writes the input files of VASP, INCAR and KPOINTS, with pictures of what each setting does.

mod crystal;
mod draw;
mod fields;
mod incar;
mod kpoints;
mod settings;

use std::{path::Path, time::SystemTime};

use crystal::{Crystal, Potential};
use extension::{
    Answer, Ask, Session, Text,
    form::{Fill, Form},
    serve,
};
use incar::Incar;
use kpoints::Points;
use settings::Setup;

fn main() {
    serve(view);
}

/// Why there is no form.
enum Trouble {
    /// The editor has to get this file first.
    Needs(String),
    Failed(String),
}

/// The files beside the one that was opened.
struct Folder<'a> {
    path: &'a Path,
    /// The names on the host, if they come from one and have to be asked for.
    beside: Option<&'a [String]>,
}

enum Found {
    Text(String),
    None,
    /// The editor has to get it first.
    Missing(String),
}

impl Folder<'_> {
    fn read(&self, name: &str, texts: &[(String, String)]) -> Result<Found, String> {
        if let Some((_, text)) = texts.iter().find(|(open, _)| open == name) {
            return Ok(Found::Text(text.clone()));
        }
        let path = self.path.with_file_name(name);
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Found::Text(String::from_utf8_lossy(&bytes).into_owned())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match self.beside.is_some_and(|names| names.iter().any(|other| other == name)) {
                    true => Ok(Found::Missing(name.to_owned())),
                    false => Ok(Found::None),
                }
            }
            Err(error) => Err(format!("{name} cannot be read: {error}")),
        }
    }
}

/// The names of the INCAR and the KPOINTS. The one that was opened may be called `INCAR.relax`.
fn names(path: &Path) -> [String; 2] {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match name.to_ascii_lowercase().contains("kpoints") {
        true => ["INCAR".into(), name],
        false => [name, "KPOINTS".into()],
    }
}

/// POTCAR is large, so it is only read when it has changed.
#[derive(Default)]
struct Kept(Option<(Option<SystemTime>, Vec<Potential>)>);

impl Kept {
    fn get(&mut self, folder: &Folder) -> Result<Vec<Potential>, Trouble> {
        let time = std::fs::metadata(folder.path.with_file_name("POTCAR")).and_then(|m| m.modified()).ok();
        if let Some((old, all)) = &self.0
            && *old == time
            && time.is_some()
        {
            return Ok(all.clone());
        }
        let all = match folder.read("POTCAR", &[]).map_err(Trouble::Failed)? {
            Found::Text(text) => crystal::potentials(&text),
            Found::None => vec![],
            Found::Missing(name) => return Err(Trouble::Needs(name)),
        };
        self.0 = Some((time, all.clone()));
        Ok(all)
    }
}

fn fill(folder: &Folder, names: &[String; 2], kept: &mut Kept, fill: Fill) -> Result<Form, Trouble> {
    let read = |name: &str| -> Result<Option<String>, Trouble> {
        match folder.read(name, &fill.texts).map_err(Trouble::Failed)? {
            // An empty one is as good as none.
            Found::Text(text) => Ok(Some(text).filter(|text| !text.trim().is_empty())),
            Found::None => Ok(None),
            Found::Missing(name) => Err(Trouble::Needs(name)),
        }
    };
    let (incar, points) = (read(&names[0])?, read(&names[1])?);
    let mut trouble = None;
    let crystal = match read("POSCAR")? {
        None => Crystal::example(),
        Some(text) => Crystal::read(&text).unwrap_or_else(|reason| {
            trouble = Some(format!("POSCAR cannot be read: {}.", reason.trim_end_matches('.')));
            Crystal::example()
        }),
    };
    let potentials = kept.get(folder)?;
    let mut setup = match &incar {
        None => {
            let mut setup = Setup::suggested(crystal, potentials);
            // What is there already stays.
            if let Some(text) = &points {
                setup.points = kpoints::read(text);
            }
            setup
        }
        Some(text) => {
            let incar = Incar::new(text);
            let has_points = points.is_some();
            let spacing = incar.number("KSPACING").filter(|v| *v > 0.).unwrap_or(0.5);
            let has_gamma = incar.is_on("KGAMMA").unwrap_or(true);
            let points = match &points {
                Some(text) => kpoints::read(text),
                // What VASP does without the file.
                None => Points::Grid { has_gamma, counts: crystal.grid(spacing), shift: [0.; 3] },
            };
            Setup { incar, points, has_points, crystal, potentials }
        }
    };
    let before = setup.points.clone();
    let mut wrong = None;
    if let Some((id, value)) = &fill.set {
        let mut changed = setup.clone();
        match fields::apply(&mut changed, id, value) {
            Ok(()) => setup = changed,
            Err(why) => wrong = Some((id.clone(), value.clone(), why)),
        }
    }
    let mut form = fields::form(&setup, &fill.chosen, wrong);
    if let Some(text) = trouble {
        form.notes.insert(0, extension::form::Note { text, is_problem: true });
    }
    let text = setup.incar.text();
    // Line ends and the like do not make it another text.
    let is_same = incar.as_deref().is_some_and(|old| Incar::new(old) == setup.incar);
    if !is_same {
        form.files.push((names[0].clone(), text));
    }
    if setup.has_points
        && (points.is_none() || setup.points != before)
        && let Some(text) = setup.points_text()
    {
        form.files.push((names[1].clone(), text));
    }
    Ok(form)
}

fn view(session: Session) {
    let path = session.path.to_owned();
    let beside = session.beside.map(<[String]>::to_vec);
    let names = names(&path);
    let mut kept = Kept::default();
    session.show_form(names.to_vec(), move |ask| match ask {
        Ask::Fill(ask) => {
            let folder = Folder { path: &path, beside: beside.as_deref() };
            match fill(&folder, &names, &mut kept, ask) {
                Ok(form) => Answer::Form(Box::new(form)),
                Err(Trouble::Needs(name)) => Answer::Needs { name },
                Err(Trouble::Failed(reason)) => Answer::failed(reason),
            }
        }
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}

#[cfg(test)]
mod tests {
    use extension::form::Control;

    use super::*;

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
        for part in ["SYSTEM", "ENCUT    = 520", "ISPIN    = 2", "MAGMOM   = 1*5 1*0.6", "IBRION   = 2"] {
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
        assert_eq!(
            (field(&form, "ISMEAR").value.as_str(), field(&form, "IBRION").value.as_str()),
            ("2", "5")
        );
        assert!(!field(&form, "k1").is_set && !field(&form, "EDIFF").is_set && field(&form, "ENCUT").is_set);

        let form = desk.ask("ENCUT", Some(("ENCUT", "500")));
        assert_eq!(form.files.len(), 1, "KPOINTS was not touched");
        let text = desk.text("INCAR");
        assert!(
            text.contains("encut = 500 ! low") && text.contains("MYTAG = 7") && text.contains("# my notes")
        );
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
        std::fs::write(
            desk.folder.join("POSCAR"),
            "Cu\n3.6\n0 .5 .5\n.5 0 .5\n.5 .5 0\nCu\n1\nDirect\n0 0 0\n",
        )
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

    /// Every field in every task can be explained and moved to both ends, and the editor can draw it.
    #[test]
    fn every_field_has_its_picture() {
        for poscar in ["", SALT] {
            let mut desk = Desk::new(if poscar.is_empty() { "all-none" } else { "all-salt" });
            if !poscar.is_empty() {
                std::fs::write(desk.folder.join("POSCAR"), poscar).unwrap();
            }
            for (_, task, _) in settings::TASKS {
                let form = desk.ask("task", Some(("task", task)));
                assert_eq!(form.groups[0].fields[0].value, task);
                let start = desk.texts.clone();
                for field in form.groups.iter().flat_map(|group| group.fields.clone()) {
                    let values = match &field.control {
                        Control::Switch => vec!["on".into(), "off".into()],
                        Control::Choice(all) => all.iter().map(|(value, _)| value.clone()).collect(),
                        Control::Number(range) => {
                            vec![settings::written(range.from), settings::written(range.to)]
                        }
                        Control::Words => vec![field.value.clone()],
                    };
                    for value in values {
                        desk.texts = start.clone();
                        let form = desk.ask(&field.id, Some((&field.id, &value)));
                        let details = &form.details;
                        assert!(!details.title.is_empty() && !details.caption.is_empty(), "{}", field.id);
                        assert!(
                            !details.pictures.is_empty() && !details.paragraphs.is_empty(),
                            "{}",
                            field.id
                        );
                        let size = extension_size(&form);
                        assert!(size < 1_500_000, "{} = {value} needs {size} bytes", field.id);
                        if value == field.value && !["task", "quality"].contains(&field.id.as_str()) {
                            let same = desk.texts == start;
                            assert!(same || !field.is_set, "{} = {value} changed something else", field.id);
                        }
                    }
                }
                desk.texts = start;
            }
        }
    }

    /// About how much is sent.
    fn extension_size(form: &Form) -> usize {
        let text = format!("{:?}", form.details.pictures);
        assert!(!text.contains("NaN") && !text.contains("inf"), "{} cannot be drawn", form.chosen);
        text.len() / 2
    }
}
