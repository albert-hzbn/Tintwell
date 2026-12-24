//! The file tree.

use testing::{TOP, Test};

#[test]
fn opening_a_folder() {
    let mut t = Test::new("folder", "notes.txt", "notes\n");
    let project = t.folder.join("project");
    std::fs::create_dir_all(project.join("src/deep")).unwrap();
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(project.join("README.md"), "# Read me\n").unwrap();
    let (window, workspace) = (t.window, t.workspace.clone());
    t.cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |w, cx| w.open_folder(&project, window, cx));
    })
    .unwrap();
    t.wait("the files", |t| t.tree() == ["src", "README.md"]);
    t.keys("down enter");
    t.wait("the files inside", |t| t.tree() == ["src", "  deep", "  main.rs", "README.md"]);
    t.keys("down down enter");
    assert_eq!(t.text(), "fn main() {}\n");
    assert_eq!(t.titles(), ["notes.txt", "main.rs"], "open files stay");
    t.screenshot();
    // The focus is in the text now, and the shortcut goes back to the tree and then closes it.
    t.keys("x ctrl-shift-e left left");
    t.wait("only the top", |t| t.tree() == ["src", "README.md"]);
    assert_eq!(t.text(), "xfn main() {}\n");
    // The second line, below the tabs' height and the first.
    t.click_at(60., TOP + 33.);
    assert_eq!(t.text(), "# Read me\n");
    // Hidden files can be hidden, by keyboard and with the button at the top.
    std::fs::write(project.join(".env"), "").unwrap();
    std::fs::create_dir_all(project.join(".config")).unwrap();
    t.click_at(216., TOP - 18.);
    t.wait("the new ones", |t| t.tree() == [".config", "src", ".env", "README.md"]);
    t.screenshot();
    t.keys("ctrl-k h");
    assert_eq!(t.tree(), ["src", "README.md"]);
    t.screenshot();
    t.click_at(194., TOP - 18.);
    assert_eq!(t.tree(), [".config", "src", ".env", "README.md"]);
    // The click has moved the focus there.
    t.keys("ctrl-shift-e");
    assert!(t.tree().is_empty());
    t.keys("ctrl-p");
    t.wait("its files in the list", |t| t.browsing() && t.offered().iter().any(|n| n == "src/main.rs"));
    assert!(!t.offered().iter().any(|n| n.contains("notes")));
}

/// Opens the test's folder `project` in the tree, with a file `a.txt` and a folder `src`.
fn project(name: &str) -> Test {
    let mut t = Test::new(name, "notes.txt", "notes\n");
    let project = t.folder.join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("a.txt"), "a\n").unwrap();
    t.change(|w, window, cx| w.open_folder(&project, window, cx));
    t.wait("the files", |t| t.tree() == ["src", "a.txt"]);
    t
}

/// Chooses from the menu of an entry of the tree, by its place in it.
fn choose(t: &mut Test, row: usize, entry: &str) {
    t.choose(60., TOP + 13. + 26. * row as f32, entry);
}

/// Chooses from the menu of the free space below the entries, which is about the whole folder.
fn choose_below(t: &mut Test, entry: &str) {
    t.choose(60., 440., entry);
}

#[test]
fn files_are_created_renamed_and_copied_in_the_tree() {
    let mut t = project("tree-menu");
    t.press(gpui::MouseButton::Right, 60., TOP + 13.);
    t.screenshot();
    t.keys("escape");
    choose(&mut t, 0, "New File…");
    t.type_text("new.rs");
    t.keys("enter");
    t.wait("the new file", |t| t.titles().contains(&"new.rs".to_owned()));
    t.wait("it in the tree", |t| t.tree() == ["src", "  new.rs", "a.txt"]);
    // Its tab follows when the folder gets another name, with what is not saved.
    t.keys("x");
    choose(&mut t, 0, "Rename…");
    t.type_text("lib");
    t.keys("enter");
    t.wait("the new name", |t| t.tree() == ["lib", "  new.rs", "a.txt"]);
    t.keys("ctrl-s");
    assert_eq!(t.on_disk("project/lib/new.rs"), "x");
    assert!(!t.folder.join("project/src").exists());

    // The ending is not selected, so it stays. A name that is taken is refused.
    choose(&mut t, 2, "Rename…");
    t.type_text("b");
    t.keys("enter");
    t.wait("the other name", |t| t.tree() == ["lib", "  new.rs", "b.txt"]);
    t.keys("f2 ctrl-a");
    t.type_text("lib");
    t.keys("enter");
    t.wait("the refusal", |t| t.notices().iter().any(|n| n.contains("a file with this name")));

    // Copies get names of their own, and what is cut moves.
    t.keys("ctrl-c ctrl-v");
    t.wait("the copy", |t| t.tree() == ["lib", "  new.rs", "b copy.txt", "b.txt"]);
    choose(&mut t, 2, "Cut");
    choose(&mut t, 0, "Paste");
    t.wait("the move", |t| t.tree() == ["lib", "  b copy.txt", "  new.rs", "b.txt"]);
    assert_eq!(t.on_disk("project/lib/b copy.txt"), "a\n");

    // Files that a file manager has copied, whose paths are on the clipboard.
    let outside = t.folder.join("notes.txt").display().to_string();
    t.set_clipboard(&outside);
    choose_below(&mut t, "Paste");
    t.wait("the pasted file", |t| t.tree().contains(&"notes.txt".to_owned()));
    t.set_clipboard("just words");
    choose_below(&mut t, "Paste");
    assert!(t.notices().iter().any(|n| n.contains("no files to paste")));
}

#[test]
fn deleting_asks_first() {
    let mut t = project("tree-delete");
    t.open("project/a.txt");
    choose(&mut t, 1, "Delete…");
    assert_eq!(t.offered(), ["Move to Trash", "Delete Permanently", "Cancel"]);
    t.screenshot();
    t.keys("up enter");
    assert!(t.folder.join("project/a.txt").exists(), "the last answer is to cancel");
    t.keys("delete down enter");
    t.wait("the file to go", |t| t.tree() == ["src"]);
    assert!(!t.folder.join("project/a.txt").exists());
    assert!(!t.titles().contains(&"a.txt".to_owned()), "and its tab with it");
}

#[test]
fn a_tab_is_shown_in_the_tree() {
    let mut t = project("reveal");
    std::fs::write(t.folder.join("project/src/deep.txt"), "").unwrap();
    t.open("project/src/deep.txt");
    t.keys("ctrl-k l");
    t.wait("the folder around it", |t| t.tree() == ["src", "  deep.txt", "a.txt"]);
    choose(&mut t, 1, "Copy Relative Path");
    assert_eq!(t.clipboard(), "src/deep.txt");
}

#[cfg(unix)]
#[test]
fn files_are_copied_between_here_and_a_host() {
    let mut t = project("tree-hosts");
    std::fs::write(t.folder.join("project/src/it's.bin"), [0, 159, 146, 150]).unwrap();
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::create_dir_all(host.join("in")).unwrap();
    let program = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    // A folder with a file that is not text goes there.
    choose(&mut t, 0, "Copy");
    t.keys("ctrl-alt-o");
    t.type_text("box");
    t.keys("enter");
    t.wait("the home folder", |t| t.browsing());
    t.type_text(host.to_str().unwrap());
    t.keys("enter");
    t.wait("the folder", |t| t.browsing() && t.offered().iter().any(|n| n == "in/"));
    t.keys("enter");
    t.wait("its files", |t| t.tree() == ["in"]);
    choose(&mut t, 0, "Paste");
    t.wait("the copy", |t| t.tree() == ["in", "  src"]);
    assert_eq!(std::fs::read(host.join("in/src/it's.bin")).unwrap(), [0, 159, 146, 150]);

    choose_below(&mut t, "New File…");
    t.type_text("there.txt");
    t.keys("enter");
    t.wait("the file on the host", |t| t.titles().contains(&"there.txt".to_owned()));
    t.keys("h i ctrl-s");
    t.wait("the save", |t| t.on_disk("host/there.txt") == "hi");
    // And a file comes back.
    t.wait("it in the tree", |t| t.tree() == ["in", "  src", "there.txt"]);
    choose(&mut t, 2, "Copy");
    t.keys("ctrl-alt-d");
    t.wait("this computer's files", |t| t.tree() == ["src", "a.txt"]);
    choose_below(&mut t, "Paste");
    t.wait("the file from the host", |t| t.tree() == ["src", "a.txt", "there.txt"]);
    assert_eq!(t.on_disk("project/there.txt"), "hi");
}
