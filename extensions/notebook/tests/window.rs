//! Drives the editor's real window with the real extension and a real Python.
#![cfg(target_os = "linux")]

use app::notebook::NotebookView;
use extension::notebook::{Kind, State};
use testing::*;

const EXTENSION: Extension = Extension {
    id: "notebook",
    program: env!("CARGO_BIN_EXE_notebook"),
    manifest: include_str!("../extension.json"),
};
const PHASE: &str = include_str!("fixtures/phase.ipynb");

fn look<T>(t: &mut Test, look: impl FnOnce(&NotebookView, &gpui::App) -> T) -> Option<T> {
    t.work(|w, cx| w.viewer().and_then(|v| v.read(cx).notebook()).map(|n| look(n.read(cx), cx)))
}

fn wait(t: &mut Test) {
    t.wait("the notebook", |t| {
        look(t, |n, _| {
            n.is_settled()
                && n.cells().count() > 0
                && n.about().state != State::Busy
                && n.about().state != State::Starting
        }) == Some(true)
    });
}

fn open(name: &str, content: &str) -> Test {
    let mut t = EXTENSION.added(name);
    std::fs::write(t.folder.join("a.ipynb"), content).unwrap();
    t.open("a.ipynb");
    wait(&mut t);
    t
}

fn saved(t: &Test) -> String {
    std::fs::read_to_string(t.folder.join("a.ipynb")).unwrap()
}

fn titles(t: &mut Test) -> Vec<String> {
    t.work(|w, _| w.titles())
}

fn printed(t: &mut Test, cell: usize) -> Vec<String> {
    look(t, |n, cx| n.printed(cell, cx)).unwrap()
}

#[test]
fn cells_are_written_run_and_saved() {
    let mut t = open("run", PHASE);
    assert_eq!(titles(&mut t), ["a.txt", "a.ipynb"]);
    t.screenshot();
    assert_eq!(look(&mut t, |n, _| n.top()), Some((0, 0.)));
    assert_eq!(printed(&mut t, 1), ["größe 20", "21"]);
    // Down to the first code, to its end, and more of it.
    t.keys("down enter ctrl-end enter");
    t.type_text("print(x * 2)");
    t.screenshot();
    t.keys("ctrl-s");
    t.wait("saving", |t| saved(t).contains("print(x * 2)"));
    wait(&mut t);
    let (new, old) = (saved(&t), PHASE);
    assert_eq!(new.lines().count(), old.lines().count() + 1, "only one line is new");
    assert_eq!(titles(&mut t), ["a.txt", "a.ipynb"]);
    t.keys("ctrl-enter");
    wait(&mut t);
    t.wait("the output", |t| printed(t, 1) == ["größe 20\n40"]);
    assert_eq!(look(&mut t, |n, _| n.cells().nth(1).unwrap().label.clone()).unwrap(), "[1]");
    assert_eq!(titles(&mut t), ["a.txt", "a.ipynb •"]);
    // The next cell fails.
    t.keys("shift-enter shift-enter");
    t.wait("the error", |t| printed(t, 2).iter().any(|text| text.contains("name 'draw' is not defined")));
    wait(&mut t);
    t.screenshot();
    // The program ends with the tab.
    let program = look(&mut t, |n, _| n.program()).flatten().unwrap();
    assert!(is_running(program));
    t.keys("ctrl-s ctrl-w");
    t.wait("its end", |t| {
        t.draw();
        !is_running(program)
    });
}

#[test]
fn cells_come_and_go_with_the_keyboard() {
    let mut t = open("keys", PHASE);
    let kinds = |t: &mut Test| look(t, |n, _| n.cells().map(|cell| cell.kind).collect::<Vec<_>>()).unwrap();
    use Kind::{Code, Raw, Words};
    t.keys("b");
    wait(&mut t);
    assert_eq!(kinds(&mut t), [Words, Code, Code, Code, Raw]);
    t.keys("m");
    wait(&mut t);
    assert_eq!(kinds(&mut t)[1], Words);
    t.keys("enter");
    t.type_text("## Results\nwith *words* and $\\alpha_1$");
    t.keys("escape");
    wait(&mut t);
    // Letters are commands again.
    t.keys("shift-enter down d d");
    wait(&mut t);
    assert_eq!(kinds(&mut t), [Words, Words, Code, Raw]);
    t.screenshot();
    // Undoing brings it back.
    t.keys("ctrl-z");
    wait(&mut t);
    assert_eq!(kinds(&mut t), [Words, Words, Code, Code, Raw]);
    t.keys("alt-up");
    wait(&mut t);
    // Commands of the menu are about the cell that is typed in, and never about the file.
    t.keys("up up up up down down enter ctrl-home ctrl-enter ctrl-/");
    wait(&mut t);
    let texts = look(&mut t, |n, _| n.cells().map(|cell| cell.text.clone()).collect::<Vec<_>>()).unwrap();
    assert!(texts.iter().any(|text| text.starts_with("# ") && !text.starts_with("# Phase")), "{texts:?}");
    let _: serde_json::Value = serde_json::from_str(
        &t.work(|w, cx| w.text_titled("a.ipynb •", cx).or(w.text_titled("a.ipynb", cx))).unwrap(),
    )
    .unwrap();
}

#[test]
fn long_work_can_be_stopped() {
    let code = "import time\nfor i in range(1000):\n    print(i)\n    time.sleep(0.05)\n";
    let mut t = open("stop", "");
    t.keys("enter");
    // As pasted, since typing would indent.
    t.cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.into())));
    t.keys("ctrl-v ctrl-enter");
    t.wait("numbers", |t| printed(t, 0).first().is_some_and(|text| text.lines().count() > 5));
    t.keys("escape i i");
    wait(&mut t);
    assert!(printed(&mut t, 0)[1].contains("KeyboardInterrupt"), "{:?}", printed(&mut t, 0));
    // What is known stays, until it starts anew.
    t.keys("b enter");
    t.wait("the cell", |t| look(t, |n, _| n.cells().count()) == Some(2));
    wait(&mut t);
    t.type_text("i > 1");
    t.keys("ctrl-enter");
    t.wait("the answer", |t| {
        let all = printed(t, 1);
        assert!(all.is_empty() || all == ["True"], "{all:?}");
        all.len() == 1
    });
    wait(&mut t);
    t.keys("escape 0 0");
    t.wait("its end", |t| look(t, |n, _| n.about().state) == Some(State::Off));
    t.keys("ctrl-enter");
    t.wait("the error", |t| printed(t, 1).first().is_some_and(|text| text.contains("not defined")));
}

#[test]
fn a_notebook_on_a_host() {
    let mut t = EXTENSION.added("host");
    let there = t.folder.join("there");
    std::fs::create_dir(&there).unwrap();
    std::fs::write(there.join("b.ipynb"), PHASE).unwrap();
    let ssh = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/app/tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(ssh, "/dev/null".into()));
    t.keys("ctrl-alt-o");
    t.type_text("box");
    t.keys("enter");
    t.wait("the host's files", |t| t.work(|w, _| w.picker().is_some()));
    t.type_text(&there.join("b.ipynb").to_string_lossy());
    t.keys("enter");
    wait(&mut t);
    t.keys("down enter ctrl-a");
    t.type_text("import os; os.getcwd()");
    t.keys("ctrl-enter");
    let folder = format!("'{}'", there.canonicalize().unwrap().display());
    t.wait("the folder", |t| printed(t, 1) == [folder.clone()]);
    wait(&mut t);
    t.keys("ctrl-s");
    t.wait("saving", |_| std::fs::read_to_string(there.join("b.ipynb")).unwrap().contains("os.getcwd()"));
}

#[test]
fn long_lines_are_wrapped_in_cells() {
    let mut t = open("wrap", "");
    let at = |t: &mut Test| {
        t.draw();
        let (workspace, window) = (t.workspace.clone(), t.window);
        t.cx.update_window(window, |_, window, cx| {
            let notebook = workspace.read(cx).viewer().and_then(|v| v.read(cx).notebook()).unwrap();
            let typed_in = notebook.read(cx).typed_in(window, cx).expect("a cell is typed in");
            let position = typed_in.read(cx).editor().position();
            (position.line, position.column)
        })
        .unwrap()
    };
    t.keys("alt-z enter");
    let words = "a = '".to_owned() + &"word ".repeat(60) + "'";
    let code = format!("{words}\nprint(a * 40)\nprint('short')");
    t.set_clipboard(&code);
    t.keys("ctrl-v ctrl-enter");
    t.wait("the output", |t| printed(t, 0).first().is_some_and(|text| text.contains("short")));
    wait(&mut t);
    t.keys("ctrl-home");
    t.screenshot();
    // By rows within the cell.
    t.keys("down");
    let (line, column) = at(&mut t);
    assert!(line == 0 && column > 40, "{line} {column}");
    t.keys("up");
    assert_eq!(at(&mut t), (0, 0));
    // The output has two lines, but far more rows than are shown at first.
    let place = look(&mut t, |n, _| n.top());
    t.wheel((450., 300.), -3000., false);
    t.screenshot();
    assert_ne!(look(&mut t, |n, _| n.top()), place, "there is more than fits");
    t.wheel((450., 300.), 9000., false);
    // Off again, a line is a row.
    t.keys("alt-z down");
    assert_eq!(at(&mut t).0, 1);
    t.screenshot();
}

#[test]
fn it_can_be_seen_as_text() {
    let mut t = open("text", PHASE);
    t.keys("ctrl-shift-v");
    t.wait("the text", |t| t.work(|w, _| w.viewer().is_none()));
    t.screenshot();
    t.keys("ctrl-shift-v");
    wait(&mut t);
    assert_eq!(look(&mut t, |n, _| n.cells().count()), Some(4));
    // One that is broken says so, and stays a text.
    let mut t = EXTENSION.with("broken", "b.ipynb", b"{ \"cells\": ");
    t.wait("the message", |t| {
        t.view(|v| v.problem()).flatten().is_some_and(|p| p.contains("not valid JSON"))
    });
    t.keys("ctrl-shift-v");
    t.wait("the text", |t| t.work(|w, _| w.viewer().is_none()));
}

#[test]
fn the_editor_starts_with_a_notebook() {
    let mut t = EXTENSION.start("first", "a.ipynb", PHASE.as_bytes(), true);
    wait(&mut t);
    assert_eq!(titles(&mut t), ["a.ipynb"]);
    assert_eq!(look(&mut t, |n, _| n.cells().count()), Some(4));
}
