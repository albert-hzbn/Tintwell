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
