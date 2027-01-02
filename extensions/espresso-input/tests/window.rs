//! Drives the editor's real window with the real extension.
#![cfg(target_os = "linux")]

use app::form::FormView;
use gpui::Entity;
use testing::*;

const EXTENSION: Extension = Extension {
    id: "espresso-input",
    program: env!("CARGO_BIN_EXE_espresso-input"),
    manifest: include_str!("../extension.json"),
};

const COPPER: &str = "Cu\n3.6\n0 .5 .5\n.5 0 .5\n.5 .5 0\nCu\n1\nDirect\n0 0 0\n";
/// Two atoms in a layer, which can be magnets against each other.
const LAYER: &str = "Ni\n1\n2.5 0 0\n0 4.3 0\n0 0 15\nNi\n2\nDirect\n0 0 .5\n.5 .5 .5\n";
const PSEUDO: &str = "<UPF version=\"2.0.1\">\n<PP_HEADER element=\"Cu\" pseudo_type=\"PAW\" has_so=\"false\" functional=\"PBE\" z_valence=\"11.0\" wfc_cutoff=\"45.0\" rho_cutoff=\"360.0\"/>\n";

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

fn value(t: &mut Test, id: &str) -> Option<String> {
    let view = form(t);
    t.cx.update(|cx| {
        let groups = &view.read(cx).form().groups;
        groups.iter().flat_map(|g| &g.fields).find(|f| f.id == id).map(|f| f.value.clone())
    })
}

/// A new calculation, for a crystal in the same folder.
fn start(name: &str, poscar: &str) -> Test {
    let mut t = EXTENSION.added(name);
    std::fs::write(t.folder.join("POSCAR"), poscar).unwrap();
    std::fs::write(t.folder.join("Cu.pbe.UPF"), PSEUDO).unwrap();
    t.keys("ctrl-k ctrl-n");
    assert_eq!(t.offered(), ["Quantum ESPRESSO calculation"]);
    t.keys("enter");
    wait(&mut t);
    t.wait("the text", |t| !text(t, "pw.in").is_empty());
    wait(&mut t);
    t
}

#[test]
fn a_new_input_can_be_changed_undone_and_saved() {
    let mut t = start("new", COPPER);
    let first = text(&mut t, "pw.in");
    assert!(first.contains("Cu.pbe.UPF") && first.contains("ecutwfc          = 55"), "{first}");
    assert!(!t.folder.join("pw.in").exists(), "nothing is saved without being asked");
    t.screenshot();
    set(&mut t, "ecutwfc", "30");
    assert!(text(&mut t, "pw.in").contains("ecutwfc          = 30"));
    t.screenshot();
    t.keys("ctrl-s");
    t.wait("the file", |t| t.folder.join("pw.in").exists());
    assert_eq!(t.on_disk("pw.in"), text(&mut t, "pw.in"));
}

/// The ending says little, but the text does.
#[test]
fn an_input_is_known_by_its_text() {
    let mut t = EXTENSION.added("text");
    let own = "&control\n calculation = 'scf'\n/\n&system\n ibrav=2, celldm(1)=6.8, nat=1, ntyp=1, ecutwfc=40\n/\n&electrons\n/\nATOMIC_SPECIES\nCu 63.5 Cu.pbe.UPF\nATOMIC_POSITIONS alat\nCu 0 0 0\nK_POINTS gamma\n";
    std::fs::write(t.folder.join("Cu.pbe.UPF"), PSEUDO).unwrap();
    std::fs::write(t.folder.join("lammps.in"), "units metal\n").unwrap();
    std::fs::write(t.folder.join("scf.in"), own).unwrap();
    t.open("lammps.in");
    t.keys("ctrl-shift-v");
    assert_eq!(t.notices(), ["No extension has a preview for lammps.in"]);
    t.open("scf.in");
    t.keys("ctrl-shift-v");
    wait(&mut t);
    assert_eq!(value(&mut t, "ecutwfc").as_deref(), Some("40"));
    assert_eq!(text(&mut t, "scf.in"), own, "looking changes nothing");
    set(&mut t, "ecutwfc", "50");
    assert_eq!(text(&mut t, "scf.in"), own.replace("ecutwfc=40", "ecutwfc=50"));
}

/// Pictures of everything, to look at.
#[test]
fn every_picture_can_be_drawn() {
    let mut t = start("all", LAYER);
    let view = form(&mut t);
    for (id, value) in [("order", "alternate"), ("dipole", "on"), ("lspinorb", "on"), ("tot_charge", "1")] {
        set(&mut t, id, value);
    }
    assert!(text(&mut t, "pw.in").contains("Ni2"), "{}", text(&mut t, "pw.in"));
    let mut seen = vec![];
    for task in ["relax", "md", "dos", "bands"] {
        set(&mut t, "task", task);
        let ids: Vec<String> = t.cx.update(|cx| {
            view.read(cx).form().groups.iter().flat_map(|g| &g.fields).map(|f| f.id.clone()).collect()
        });
        for id in ids {
            if id != "task" && seen.contains(&id) {
                continue;
            }
            t.cx.update(|cx| view.update(cx, |form, cx| form.choose(&id, cx)));
            wait(&mut t);
            t.screenshot();
            seen.push(id);
        }
    }
    assert!(seen.len() > 25, "{seen:?}");
}
