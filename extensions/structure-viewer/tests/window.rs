//! Drives the editor's real window with the real extension.
#![cfg(target_os = "linux")]

#[path = "../../../tools/extensions/testing.rs"]
mod testing;

use app::viewer::Viewer;
use testing::*;

const EXTENSION: (&str, &str, &str) =
    ("structure-viewer", env!("CARGO_BIN_EXE_structure-viewer"), include_str!("../extension.json"));

const SALT: &str = "NaCl\n5.64\n1 0 0\n0 1 0\n0 0 1\nNa Cl\n4 4\nDirect\n0 0 0\n0.5 0.5 0\n0.5 0 0.5\n0 0.5 0.5\n0.5 0 0\n0 0.5 0\n0 0 0.5\n0.5 0.5 0.5\n";

fn wait(t: &mut Test) {
    t.wait("the picture", |t| t.view(|v| v.is_shown() && v.is_sharp() && v.pictures() > 0) == Some(true));
}

fn about(t: &mut Test) -> String {
    t.view(Viewer::place).expect("a viewer")
}

/// The picture without the bars around it.
fn picture(t: &mut Test) -> Vec<[u8; 4]> {
    let image = t.screenshot();
    let (width, height) = image.dimensions();
    let middle = image
        .enumerate_pixels()
        .filter(|(x, y, _)| (width / 3..width).contains(x) && (height / 5..height * 4 / 5).contains(y));
    middle.map(|(_, _, p)| p.0).collect()
}

#[test]
fn a_structure_is_text_until_its_preview_is_wanted() {
    let mut t = Test::with("structure", "POSCAR", SALT.as_bytes());
    assert!(t.view(|_| ()).is_none(), "it should open as text, to edit it");
    t.keys("ctrl-shift-v");
    wait(&mut t);
    assert_eq!(about(&mut t), "Na4 Cl4, 8 atoms, 5.640 × 5.640 × 5.640 Å");
    let front = picture(&mut t);

    // Dragging turns it, and a double click turns it back.
    t.drag((500., 300.), (640., 340.), 1);
    wait(&mut t);
    let turned = picture(&mut t);
    assert!(front != turned, "it did not turn");
    t.drag((500., 300.), (500., 300.), 2);
    wait(&mut t);
    assert!(front == picture(&mut t), "it is not as it was before");
    // So do the arrow keys, there and back.
    t.keys("right");
    wait(&mut t);
    assert!(front != picture(&mut t));
    t.keys("left");
    wait(&mut t);

    t.wheel((500., 300.), 200., false);
    wait(&mut t);
    assert!(t.view(Viewer::percent).unwrap() > 120);
    t.keys("ctrl-0");
    wait(&mut t);
    assert_eq!(t.view(Viewer::percent), Some(100));

    // The view stays when the file changes.
    t.keys("right right");
    wait(&mut t);
    let before = picture(&mut t);
    let changed = SALT.replace("Cl\n", "Br\n");
    std::fs::write(t.folder.join("POSCAR"), changed).unwrap();
    // Coming back to the tab is when that matters.
    t.keys("ctrl-tab ctrl-tab");
    if t.view(|_| ()).is_none() {
        t.keys("ctrl-tab");
    }
    t.wait("the change", |t| t.view(Viewer::place).is_some_and(|about| about.contains("Br4")));
    wait(&mut t);
    assert!(before != picture(&mut t));
}

#[test]
fn steps_and_choices() {
    let frame = |z: u32| format!("2\n\nC 0 0 0\nO 0 {}.2 0\n", 1 + z);
    let mut t = Test::with("steps", "run.xyz", format!("{}{}{}", frame(0), frame(1), frame(2)).as_bytes());
    t.keys("ctrl-shift-v");
    wait(&mut t);
    assert_eq!(t.view(|v| (v.step(), v.steps())), Some((0, 3)));
    let first = picture(&mut t);
    t.keys("pagedown pagedown pagedown");
    wait(&mut t);
    assert_eq!(t.view(Viewer::step), Some(2));
    assert!(first != picture(&mut t));
    t.keys("home");
    wait(&mut t);
    assert!(first == picture(&mut t));
    let viewer = t.work(|w, _| w.viewer().cloned()).unwrap();
    t.cx.update(|cx| viewer.update(cx, |v, cx| v.choose(0, 1, cx)));
    t.draw();
    wait(&mut t);
    assert!(first != picture(&mut t), "large balls should look different");
    drop(viewer);
}

#[test]
fn a_file_without_a_structure_says_so() {
    let mut t = Test::with("none", "run.log", b"nothing here\n");
    t.keys("ctrl-shift-v");
    t.wait("the message", |t| t.view(Viewer::problem).flatten().is_some_and(|p| p.contains("no structure")));
}
