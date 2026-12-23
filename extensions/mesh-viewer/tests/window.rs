//! Drives the editor's real window with the real extension.
#![cfg(target_os = "linux")]

#[path = "../../../tools/extensions/testing.rs"]
mod testing;

use app::viewer::Viewer;
use testing::*;

const EXTENSION: (&str, &str, &str) =
    ("mesh-viewer", env!("CARGO_BIN_EXE_mesh-viewer"), include_str!("../extension.json"));

fn wait(t: &mut Test) {
    t.wait("the picture", |t| t.view(|v| v.is_shown() && v.is_sharp() && v.pictures() > 0) == Some(true));
}

fn open(name: &'static str, files: &[&str]) -> Test {
    let mut t = Test::new(name);
    t.store().add_shipped(EXTENSION.0).unwrap();
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for file in files {
        std::fs::copy(from.join(file), t.folder.join(file)).unwrap();
    }
    t.open(files[0]);
    wait(&mut t);
    t
}

fn choose(t: &mut Test, choice: usize, option: usize) {
    let viewer = t.work(|w, _| w.viewer().cloned()).unwrap();
    t.cx.update(|cx| viewer.update(cx, |v, cx| v.choose(choice, option, cx)));
    t.draw();
    wait(t);
}

fn picture(t: &mut Test) -> Vec<u8> {
    t.screenshot().into_raw()
}

#[test]
fn a_beam_from_all_sides() {
    let mut t = open("beam", &["beam.vtu"]);
    assert!(t.view(Viewer::place).unwrap().starts_with("90 points, 40 cells"), "{:?}", t.view(Viewer::place));
    let mut before = picture(&mut t);
    // Edges, wires, slices, contours and arrows all look different.
    for style in 1..8 {
        choose(&mut t, 1, style);
        let now = picture(&mut t);
        assert!(before != now, "style {style} looks like the one before");
        before = now;
    }
    // Bent, with the edges and the stress.
    choose(&mut t, 1, 1);
    choose(&mut t, 0, 9);
    choose(&mut t, 3, 2);
    assert!(before != picture(&mut t));
}

#[test]
fn steps_of_a_simulation() {
    let mut t = open("steps", &["run.pvd", "run_0.vtu", "run_1.vtu", "run_2.vtu"]);
    assert_eq!(t.view(|v| (v.step(), v.steps())), Some((0, 3)));
    let first = picture(&mut t);
    t.keys("pagedown pagedown");
    wait(&mut t);
    assert_eq!(t.view(Viewer::step), Some(2));
    assert!(first != picture(&mut t));
}

/// The parts of a file on a host are fetched when they are needed.
#[test]
fn a_simulation_on_a_host() {
    let mut t = Test::new("host");
    t.store().add_shipped(EXTENSION.0).unwrap();
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let there = t.folder.join("there");
    std::fs::create_dir(&there).unwrap();
    for file in ["run.pvd", "run_0.vtu", "run_1.vtu", "run_2.vtu"] {
        std::fs::copy(from.join(file), there.join(file)).unwrap();
    }
    let ssh = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/app/tests/fixtures/ssh");
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.use_ssh(ssh, "/dev/null".into())));
    t.keys("ctrl-alt-o");
    t.type_text("box");
    t.keys("enter");
    t.wait("the host's files", |t| t.work(|w, _| w.picker().is_some()));
    t.type_text(&there.join("run.pvd").to_string_lossy());
    t.keys("enter");
    wait(&mut t);
    let first = picture(&mut t);
    t.keys("pagedown pagedown");
    wait(&mut t);
    assert_eq!(t.view(|v| (v.step(), v.steps())), Some((2, 3)));
    assert!(first != picture(&mut t));
}

#[test]
fn flat_things_are_seen_from_the_front() {
    let mut t = open("flat", &["image_flat.vtk"]);
    picture(&mut t);
    // Lines on the surface.
    choose(&mut t, 1, 3);
    picture(&mut t);
    let mut t = open("ball", &["ball.vtp"]);
    choose(&mut t, 2, 1);
    picture(&mut t);
}

#[test]
fn a_broken_file_says_so() {
    let mut t = Test::with("broken", "broken.vtu", b"<VTKFile type=\"UnstructuredGrid\">");
    t.wait("the message", |t| {
        t.view(Viewer::problem).flatten().is_some_and(|p| p.contains("nothing to show"))
    });
}
