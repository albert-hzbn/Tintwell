//! Drives the editor's real window with the real extension.
#![cfg(target_os = "linux")]

use app::form::FormView;
use gpui::Entity;
use testing::*;

const EXTENSION: Extension = Extension {
    id: "vasp-input",
    program: env!("CARGO_BIN_EXE_vasp-input"),
    manifest: include_str!("../extension.json"),
};

const OXIDE: &str = "NiO\n1\n0 2.1 2.1\n2.1 0 2.1\n2.1 2.1 0\nNi O\n1 1\nDirect\n0 0 0\n.5 .5 .5\n";

fn form(t: &mut Test) -> Entity<FormView> {
    t.view(|v| v.form().cloned()).flatten().expect("a form")
}

fn wait(t: &mut Test) {
    t.wait("the form", |t| {
        let form = t.view(|v| v.form().cloned()).flatten();
        form.is_some_and(|form| t.cx.update(|cx| form.read(cx).is_ready()))
    });
    t.draw();
}

fn text(t: &mut Test, name: &str) -> String {
    t.work(|w, cx| w.text_titled(name, cx)).unwrap_or_default()
}

fn set(t: &mut Test, id: &str, value: &str) {
    let form = form(t);
    t.cx.update(|cx| form.update(cx, |form, cx| form.set(id, value, false, cx)));
    wait(t);
}

fn start(name: &str) -> Test {
    let mut t = EXTENSION.added(name);
    std::fs::write(t.folder.join("POSCAR"), OXIDE).unwrap();
    t.keys("ctrl-k ctrl-n");
    assert_eq!(t.offered(), ["VASP calculation"]);
    t.keys("enter");
    wait(&mut t);
    t.wait("both texts", |t| !text(t, "INCAR").is_empty() && !text(t, "KPOINTS").is_empty());
    wait(&mut t);
    t
}

#[test]
fn a_new_calculation_can_be_changed_undone_and_saved() {
    let mut t = start("new");
    assert!(text(&mut t, "INCAR").contains("ENCUT    = 520"), "{}", text(&mut t, "INCAR"));
    assert!(text(&mut t, "INCAR").contains("MAGMOM"));
    assert!(!t.folder.join("INCAR").exists(), "nothing is saved without being asked");
    t.screenshot();

    // The slider changes the text once it is let go.
    let place = form(&mut t);
    let slider = |t: &mut Test, id: &str| t.cx.update(|cx| place.read(cx).slider(id)).expect("a slider");
    let show = |t: &mut Test, id: &str| {
        // Its group may be folded.
        t.cx.update(|cx| place.update(cx, |form, cx| form.choose(id, cx)));
        wait(t);
        t.cx.update(|cx| place.read(cx).show_field(id));
        t.draw();
        t.draw();
    };
    show(&mut t, "spacing");
    let (left, right, y) = slider(&mut t, "spacing");
    let before = text(&mut t, "KPOINTS");
    t.drag(((left + right) / 2., y), (left + 1., y), 1);
    wait(&mut t);
    assert!(text(&mut t, "KPOINTS").contains("\n4 4 4\n"), "{}", text(&mut t, "KPOINTS"));
    assert_ne!(text(&mut t, "KPOINTS"), before);
    t.screenshot();

    // Saving in the form saves both texts.
    t.keys("ctrl-s");
    t.wait("the files", |t| t.folder.join("INCAR").exists() && t.folder.join("KPOINTS").exists());
    let saved = std::fs::read_to_string(t.folder.join("INCAR")).unwrap();
    assert_eq!(saved, text(&mut t, "INCAR"));

    // The keys change the chosen field.
    let choose = |t: &mut Test, id: &str| {
        t.cx.update(|cx| place.update(cx, |form, cx| form.choose(id, cx)));
        wait(t);
    };
    choose(&mut t, "ENCUT");
    t.keys("right");
    wait(&mut t);
    assert!(text(&mut t, "INCAR").contains("ENCUT    = 530"));
    t.keys("enter ctrl-a");
    t.type_text("610");
    t.keys("enter");
    wait(&mut t);
    assert!(text(&mut t, "INCAR").contains("ENCUT    = 610"), "{}", text(&mut t, "INCAR"));
    t.screenshot();
}

#[test]
fn changes_by_hand_show_in_the_form() {
    let mut t = start("hand");
    let view = form(&mut t);
    let value = |t: &mut Test, id: &str| {
        t.cx.update(|cx| {
            let groups = &view.read(cx).form().groups;
            groups.iter().flat_map(|g| &g.fields).find(|f| f.id == id).map(|f| f.value.clone())
        })
    };
    assert_eq!(value(&mut t, "ISPIN").as_deref(), Some("on"));
    // The text on the right, with its own undo.
    set(&mut t, "ISPIN", "off");
    assert!(text(&mut t, "INCAR").contains("ISPIN    = 1") && !text(&mut t, "INCAR").contains("MAGMOM"));
    for _ in 0..4 {
        t.keys("ctrl-tab");
        if t.work(|w, _| w.active_path().is_some_and(|path| path.ends_with("INCAR")) && w.viewer().is_none())
        {
            break;
        }
    }
    t.keys("ctrl-z");
    t.wait("the form", |t| value(t, "ISPIN").as_deref() == Some("on"));
    assert!(text(&mut t, "INCAR").contains("MAGMOM"));
    t.keys("ctrl-home");
    t.type_text("NSW=0;");
    t.wait("the form", |t| value(t, "task").as_deref() == Some("energy"));
}

#[test]
fn a_setting_is_found_by_typing() {
    let mut t = start("find");
    let view = form(&mut t);
    let chosen = |t: &mut Test| t.cx.update(|cx| view.read(cx).form().chosen.clone());
    // Spaces, arrows and digits belong to the text here, not to the fields.
    let before = text(&mut t, "INCAR");
    t.keys("/");
    t.type_text("max ionic");
    t.draw();
    t.screenshot();
    t.keys("left right enter");
    wait(&mut t);
    assert_eq!(chosen(&mut t), "NSW");
    assert_eq!(text(&mut t, "INCAR"), before, "looking changes nothing");
    t.keys("right");
    wait(&mut t);
    assert!(text(&mut t, "INCAR").contains("NSW      = 110"), "{}", text(&mut t, "INCAR"));
    // Escape shows everything again, and the arrows go on to the next field.
    t.keys("/ escape down");
    wait(&mut t);
    assert_eq!(chosen(&mut t), "ISIF");
    t.keys("/");
    t.type_text("nothing like it");
    t.draw();
    t.screenshot();
}

#[test]
fn all_problems_are_solved_at_once() {
    let mut t = start("mend");
    let view = form(&mut t);
    let problems = |t: &mut Test| -> Vec<String> {
        t.cx.update(|cx| {
            let fields = view.read(cx).form().groups.iter().flat_map(|group| &group.fields);
            fields.filter(|field| !field.problem.is_empty()).map(|field| field.id.clone()).collect()
        })
    };
    for (id, value) in [("ENCUT", "200"), ("EDIFF", "0.01"), ("SIGMA", "0.5"), ("center", "around")] {
        set(&mut t, id, value);
    }
    assert_eq!(problems(&mut t).len(), 4);
    t.screenshot();
    t.click_button();
    t.wait("the solutions", |t| problems(t).is_empty());
    wait(&mut t);
    let incar = text(&mut t, "INCAR");
    assert!(incar.contains("ENCUT    = 520") && incar.contains("SIGMA    = 0.05"), "{incar}");
    assert!(text(&mut t, "KPOINTS").contains("Gamma"));
    t.screenshot();
}

/// With enough room, the explanation is beside the settings.
#[test]
fn a_wide_form_and_a_light_one_can_be_drawn() {
    let mut t = start("wide");
    t.screenshot();
    app::theme::set_current(app::theme::find("Tintwell Light").unwrap());
    t.draw();
    t.screenshot();
    // Without the text beside it.
    t.click_at(WIDTH - 17., TOP + 12.);
    t.draw();
    t.draw();
    t.screenshot();
    let view = form(&mut t);
    // Without the explanations, there is more room for the cards.
    t.click_at(WIDTH - 50., TOP + 78.);
    t.draw();
    t.screenshot();
    t.click_at(WIDTH - 50., TOP + 78.);
    for id in ["spacing", "ISMEAR", "functional"] {
        t.cx.update(|cx| view.update(cx, |form, cx| form.choose(id, cx)));
        wait(&mut t);
        t.cx.update(|cx| view.read(cx).show_field(id));
        t.draw();
        t.draw();
        t.screenshot();
    }
}

/// On a host, everything comes from there and is saved there.
#[test]
fn a_calculation_on_a_host() {
    let mut t = EXTENSION.added("host");
    let there = t.folder.join("there");
    std::fs::create_dir(&there).unwrap();
    std::fs::write(there.join("POSCAR"), OXIDE).unwrap();
    std::fs::write(there.join("notes.txt"), "hello\n").unwrap();
    let ssh = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/app/tests/fixtures/ssh");
    let (workspace, config) = (t.workspace.clone(), t.folder.join("config"));
    std::fs::write(&config, "Host box\n").unwrap();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.use_ssh(ssh, config)));
    t.keys("ctrl-alt-o enter");
    t.wait("the host's files", |t| t.work(|w, _| w.picker().is_some()));
    // The new file goes where the text beside it is.
    t.type_text(&there.join("notes.txt").to_string_lossy());
    t.keys("enter");
    t.wait("the text", |t| text(t, "notes.txt") == "hello\n");
    t.keys("ctrl-k ctrl-n enter");
    wait(&mut t);
    t.wait("both texts", |t| !text(t, "INCAR").is_empty() && !text(t, "KPOINTS").is_empty());
    wait(&mut t);
    // Only POSCAR on the host knows that.
    assert!(text(&mut t, "INCAR").contains("SYSTEM   = NiO"), "{}", text(&mut t, "INCAR"));
    set(&mut t, "ENCUT", "450");
    t.keys("ctrl-s");
    t.wait("the files", |_| there.join("INCAR").exists() && there.join("KPOINTS").exists());
    t.wait("the end of saving", |t| !t.work(|w, _| w.titles()).iter().any(|title| title.contains('•')));
    assert!(std::fs::read_to_string(there.join("INCAR")).unwrap().contains("ENCUT    = 450"));
}

/// Pictures of everything, to look at.
#[test]
fn every_picture_can_be_drawn() {
    let mut t = start("all");
    let view = form(&mut t);
    let mut seen = vec![];
    for task in ["relax", "md", "dos", "bands", "optics", "vibrations"] {
        set(&mut t, "task", task);
        let ids: Vec<String> = t.cx.update(|cx| {
            view.read(cx).form().groups.iter().flat_map(|g| &g.fields).map(|f| f.id.clone()).collect()
        });
        for id in ids
            .into_iter()
            .filter(|id| ["task", "NSW", "POTIM"].contains(&id.as_str()) || !seen.contains(id))
            .collect::<Vec<_>>()
        {
            t.cx.update(|cx| view.update(cx, |form, cx| form.choose(&id, cx)));
            wait(&mut t);
            t.screenshot();
            seen.push(id);
        }
    }
    assert!(seen.len() > 30, "{seen:?}");
}
