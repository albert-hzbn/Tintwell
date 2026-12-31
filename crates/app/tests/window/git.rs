//! What has changed since the last commit, with the real `git`.

use std::{path::Path, process::Command};

use app::git::lines::Side;
use testing::{TOP, Test};

fn git(folder: &Path, args: &str) {
    let settings = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
    let mut command = Command::new("git");
    let done = command.current_dir(folder).args(settings).args(args.split(' ')).output().unwrap();
    assert!(done.status.success(), "{args}: {}", String::from_utf8_lossy(&done.stderr));
}

const CODE: &str = "fn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\nfn five() {}\n";

/// A repository with `a.rs`, which is open, and `src/b.txt`, all of it committed.
fn repository(name: &str) -> Test {
    let mut t = Test::new(name, "a.rs", CODE);
    std::fs::create_dir(t.folder.join("src")).unwrap();
    std::fs::write(t.folder.join("src/b.txt"), "b\n").unwrap();
    git(&t.folder, "init -q -b main");
    git(&t.folder, "add -A");
    git(&t.folder, "commit -q -m first");
    let folder = t.folder.clone();
    t.change(|w, window, cx| {
        w.open_folder(&folder, window, cx);
        window.focus(&gpui::Focusable::focus_handle(w, cx), cx);
    });
    t.wait("the branch", |t| status(t).as_deref() == Some("main"));
    t.wait("the last commit", |t| t.work(|w, cx| w.editor().read(cx).is_committed()));
    t
}

fn status(t: &mut Test) -> Option<String> {
    t.work(|w, _| w.git_status())
}

/// Which lines differ: from the last commit, and here.
fn hunks(t: &mut Test) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    t.draw();
    t.draw();
    t.work(|w, cx| w.editor().read(cx).hunks().iter().map(|h| (h.old.clone(), h.new.clone())).collect())
}

fn marks(t: &mut Test) -> Vec<String> {
    t.work(|w, cx| w.file_tree().map_or(vec![], |tree| tree.read(cx).marks()))
}

#[test]
fn lines_that_changed_are_marked_while_typing() {
    let mut t = repository("git-marks");
    let color = |color: gpui::Rgba| [color.r, color.g, color.b].map(|part| (part * 255.).round() as i32);
    let is_like = move |pixel: [u8; 4], wanted: [i32; 3]| {
        wanted.iter().zip(pixel).all(|(wanted, part)| (wanted - part as i32).abs() <= 3)
    };
    let [added, changed, removed] =
        [app::theme::added(), app::theme::changed(), app::theme::removed()].map(color);
    // The tree and the branch have other colors than the marks, or are the same before and after.
    let count = |t: &mut Test| [added, changed, removed].map(|c| t.count(|pixel| is_like(pixel, c)));
    let before = count(&mut t);
    assert_eq!(hunks(&mut t), []);
    // Line 2 is changed, one comes after line 3, and the last one goes away.
    t.keys("down x down ctrl-enter n e w down down ctrl-shift-k");
    assert_eq!(t.text(), "fn one() {}\nxfn two() {}\nfn three() {}\nnew\nfn four() {}\n");
    assert_eq!(hunks(&mut t), [(1..2, 1..2), (3..3, 3..4), (4..5, 5..5)]);
    let after = count(&mut t);
    assert!(after.iter().zip(before).all(|(after, before)| *after > before), "{before:?} and {after:?}");
    t.keys("ctrl-home alt-f5");
    assert_eq!(t.position(), (1, 0));
    t.keys("alt-f5");
    assert_eq!(t.position(), (3, 0));
    t.keys("alt-f5 alt-f5");
    assert_eq!(t.position(), (1, 0), "it starts over");
    t.keys("shift-alt-f5 shift-alt-f5");
    assert_eq!(t.position(), (3, 0));
}

#[test]
fn a_change_can_be_undone_where_the_cursor_is() {
    let mut t = repository("git-undo");
    t.keys("down x down ctrl-enter n e w down down ctrl-shift-k");
    t.keys("ctrl-home alt-f5 alt-f5 ctrl-k ctrl-r");
    assert_eq!(t.text(), "fn one() {}\nxfn two() {}\nfn three() {}\nfn four() {}\n");
    // Without a change at the cursor nothing happens.
    t.keys("ctrl-home ctrl-k ctrl-r");
    assert_eq!(hunks(&mut t), [(1..2, 1..2), (4..5, 4..4)]);
    t.keys("ctrl-a ctrl-k ctrl-r");
    assert_eq!(t.text(), CODE);
    assert_eq!(t.titles(), ["a.rs"], "it is as it was saved");
    t.keys("ctrl-z");
    assert_eq!(t.text(), "fn one() {}\nxfn two() {}\nfn three() {}\nfn four() {}\n");
}

#[test]
fn the_tree_and_the_status_bar_follow_files_and_commits() {
    let mut t = repository("git-tree");
    assert_eq!(marks(&mut t), [""; 0]);
    t.keys("x ctrl-s");
    t.wait("the mark", |t| marks(t) == ["a.rs M"]);
    assert_eq!(status(&mut t).as_deref(), Some("main · 1 changed"));
    std::fs::write(t.folder.join("src/b.txt"), "c\n").unwrap();
    std::fs::write(t.folder.join("new.txt"), "new\n").unwrap();
    t.keys("ctrl-shift-e f5");
    t.wait("the others", |t| marks(t) == ["src •", "a.rs M", "new.txt U"]);
    t.screenshot();
    // A commit in the terminal is noticed without doing anything else.
    t.use_plain_shell();
    t.keys("ctrl-`");
    t.type_text("git add -A; git -c user.name=T -c user.email=t@example.com commit -qm second");
    t.keys("enter");
    t.wait("the commit", |t| status(t).as_deref() == Some("main"));
    assert_eq!(marks(&mut t), [""; 0]);
    t.wait("no marks", |t| hunks(t).is_empty());
    git(&t.folder, "checkout -q -b other");
    t.type_text("true");
    t.keys("enter");
    t.wait("the new branch", |t| status(t).as_deref() == Some("other"));
}

#[test]
fn a_tab_shows_what_has_changed() {
    let mut t = repository("git-diff");
    t.keys("down x down ctrl-enter n e w down down ctrl-shift-k ctrl-k shift-g");
    t.wait("the tab", |t| t.titles().len() == 2);
    assert_eq!(t.titles(), ["a.rs •", "a.rs (changes)"], "also what is not saved");
    let both = "fn one() {}\nfn two() {}\nxfn two() {}\nfn three() {}\nnew\nfn four() {}\nfn five() {}\n";
    assert_eq!(t.text(), both);
    use Side::*;
    let sides = t.work(|w, cx| w.editor().read(cx).sides().to_vec());
    assert_eq!(sides, [(Both, 0), (Old, 1), (New, 1), (Both, 2), (New, 3), (Both, 4), (Old, 4)]);
    assert_eq!(t.position(), (1, 0), "the first change");
    t.screenshot();
    t.keys("alt-f5");
    assert_eq!(t.position(), (4, 0));
    // Nothing can be changed or saved in it.
    t.keys("y backspace ctrl-x ctrl-/ ctrl-k ctrl-r ctrl-s");
    assert_eq!(t.text(), both);
    assert_eq!(t.titles(), ["a.rs •", "a.rs (changes)"]);
    // Back to the same line of the file.
    t.keys("ctrl-k shift-g");
    assert_eq!((t.titles().len(), t.position()), (2, (3, 0)));
    t.keys("ctrl-shift-k ctrl-k shift-g");
    t.wait("the new text", |t| !t.text().contains("new"));
    assert_eq!(t.titles().len(), 2, "the same tab");
    t.keys("ctrl-w");
    assert_eq!(t.titles(), ["a.rs •"]);
}

#[test]
fn changed_files_are_listed() {
    let mut t = repository("git-list");
    std::fs::remove_file(t.folder.join("src/b.txt")).unwrap();
    std::fs::write(t.folder.join("new.txt"), "new\n").unwrap();
    t.keys("x ctrl-s");
    t.wait("the files", |t| status(t).as_deref() == Some("main · 3 changed"));
    t.keys("ctrl-shift-g");
    assert_eq!(t.offered(), ["a.rs", "new.txt", "src/b.txt"]);
    t.screenshot();
    // A deleted file shows what was in it.
    t.keys("down down enter");
    t.wait("what is gone", |t| t.titles() == ["a.rs", "b.txt (changes)"]);
    assert_eq!(t.text(), "b\n");
    t.keys("ctrl-k shift-g");
    assert_eq!(t.notices(), ["b.txt is deleted"]);
    // Of a new one there is nothing to compare.
    t.keys("ctrl-shift-g down enter");
    assert_eq!((t.titles().len(), t.text().as_str()), (3, "new\n"));
    // From the menu of the tree, where `src` is first.
    t.choose(60., TOP + 13. + 26., "Show Changes");
    t.wait("the changes", |t| t.titles().last().unwrap() == "a.rs (changes)");
}

#[test]
fn without_a_repository_commands_say_so() {
    let mut t = Test::new("git-none", "a.txt", "one\n");
    t.keys("x alt-f5 ctrl-k ctrl-r ctrl-k shift-g");
    assert_eq!((t.text().as_str(), status(&mut t)), ("xone\n", None));
    assert_eq!(t.notices(), ["There is no text of a.txt in a last commit"]);
    t.keys("ctrl-shift-g");
    assert_eq!(t.notices().last().unwrap(), "This folder is not in a Git repository");
}
