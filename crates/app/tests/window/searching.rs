//! Finding text in all files of the folder.

use testing::Test;

fn labels(t: &mut Test) -> Vec<String> {
    t.work(|w, cx| w.search_panel().map(|panel| panel.read(cx).labels()).unwrap_or_default())
}

fn state(t: &mut Test) -> String {
    t.work(|w, cx| w.search_panel().map(|panel| panel.read(cx).state(cx)).unwrap_or_default())
}

fn start(name: &str) -> Test {
    let mut t = Test::new(name, "a.txt", "one word\ntwo\n");
    std::fs::create_dir(t.folder.join("sub")).unwrap();
    std::fs::write(t.folder.join("sub/b.rs"), "fn a() {}\n\n    let Word = 1; // word\n").unwrap();
    t.draw();
    t
}

#[test]
fn text_is_found_in_all_files() {
    let mut t = start("search");
    // What is selected is searched, and changes count that are not saved.
    t.keys("ctrl-end w o r d space m o r e ctrl-home end ctrl-d ctrl-shift-f");
    t.wait("the results", |t| state(t) == "4 places in 2 files");
    let b = format!("sub{}b.rs", std::path::MAIN_SEPARATOR);
    let line = "3: let Word = 1; // word";
    assert_eq!(labels(&mut t), ["a.txt", "1: one word", "3: word more", b.as_str(), line, line]);
    t.screenshot();
    // Down goes over the name of the file.
    t.keys("down down down enter");
    assert_eq!((t.titles()[1].as_str(), t.selected().as_str(), t.position()), ("b.rs", "word", (2, 25)));
    // Back in the panel, with the word that is selected now.
    t.keys("ctrl-shift-f");
    t.wait("the results again", |t| state(t) == "4 places in 2 files");
    t.keys("alt-c");
    t.wait("only small letters", |t| state(t) == "3 places in 2 files");
    t.keys("alt-r");
    t.type_text("(");
    t.wait("a problem", |t| state(t).contains("unclosed"));
    t.keys("ctrl-a");
    t.type_text("^(two|zzz)");
    t.wait("a pattern", |t| state(t) == "1 place in 1 file");
    t.keys("ctrl-a n o t h i n g x");
    t.wait("nothing", |t| state(t) == "Nothing found");
    t.keys("escape");
    assert!(t.work(|w, _| w.search_panel().is_none()));
}

#[test]
fn the_panel_and_the_tree_take_turns() {
    let mut t = start("search-tree");
    t.keys("ctrl-shift-e");
    t.wait("the tree", |t| !t.tree().is_empty());
    t.keys("ctrl-shift-f t w o");
    t.wait("the result", |t| state(t) == "1 place in 1 file");
    assert!(t.work(|w, _| w.file_tree().is_none()));
    t.keys("ctrl-shift-e");
    assert!(t.work(|w, _| w.search_panel().is_none() && w.file_tree().is_some()));
    t.keys("ctrl-shift-f escape");
    assert!(t.work(|w, _| w.file_tree().is_some()), "the tree is there again");
    // A file that changed since then opens at the line.
    t.keys("ctrl-shift-f");
    t.wait("the result", |t| state(t) == "1 place in 1 file");
    std::fs::write(t.folder.join("sub/b.rs"), "two two\n").unwrap();
    t.keys("ctrl-a l e t");
    t.wait("nothing", |t| state(t) == "Nothing found");
}
