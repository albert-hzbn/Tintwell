//! Shortcuts that the user chose, from the list and from the file.

use testing::Test;

fn with_file(name: &str) -> Test {
    let mut t = Test::new(name, "a.txt", "b\na\n");
    let file = t.folder.join("keys.json");
    t.change(|w, _, cx| w.use_shortcuts(file, cx));
    t
}

/// The shortcut that the menus show.
fn shown(t: &mut Test, action: &dyn gpui::Action) -> String {
    t.cx.update(|_| app::commands::shortcut_of(action)).unwrap()
}

#[test]
fn a_command_gets_other_keys_from_the_list() {
    let mut t = with_file("keys-list");
    t.keys("ctrl-k shift-s");
    t.type_text("select line");
    assert_eq!(t.offered()[0], "Selection: Select Line");
    t.keys("enter");
    t.type_text("Ctrl+Y");
    t.keys("enter");
    assert_eq!(shown(&mut t, &app::commands::SelectLine), "Ctrl+Y");
    assert_eq!(t.on_disk("keys.json"), "{\n  \"Selection: Select Line\": \"Ctrl+Y\"\n}");
    // It wins over what the text itself does with these keys, and the old ones are free.
    t.keys("ctrl-y");
    assert_eq!(t.selected(), "b\n");
    t.keys("ctrl-home ctrl-l");
    assert_eq!(t.selected(), "");
    // A shortcut that cannot work is not taken.
    t.keys("ctrl-k shift-s");
    t.type_text("select line");
    t.keys("enter");
    t.type_text("Ctrl+K");
    t.keys("enter");
    assert!(t.notices()[0].starts_with("The shortcut stays as it is. Selection: Select Line: Ctrl+K"));
    t.keys("ctrl-y");
    assert_eq!(t.selected(), "b\n");
    // And back to the usual one.
    t.keys("ctrl-k shift-s");
    t.type_text("select line");
    t.keys("enter enter ctrl-home ctrl-l");
    assert_eq!((t.selected().as_str(), t.on_disk("keys.json").as_str()), ("b\n", "{}"));
}

#[test]
fn the_file_with_shortcuts_counts_once_it_is_saved() {
    let mut t = with_file("keys-file");
    t.keys("ctrl-k shift-f");
    assert_eq!(t.titles(), ["a.txt", "keys.json"]);
    assert_eq!(t.text(), "{\n  \"File: Save All\": \"Ctrl+K S\"\n}", "an example that changes nothing");
    t.keys("ctrl-a");
    t.set_clipboard(
        r#"{ "New File": "F7", "File Tree": "ctrl+n", "Go to File": ["Alt+F", "F9"], "Svae": "F8" }"#,
    );
    t.keys("ctrl-v");
    assert_eq!(shown(&mut t, &app::commands::NewFile), "Ctrl+N", "not before it is saved");
    t.keys("ctrl-s");
    t.wait("the shortcuts", |t| shown(t, &app::commands::NewFile) == "F7");
    assert_eq!(t.notices(), ["There is no command \"Svae\"."]);
    t.keys("f7");
    assert_eq!(t.titles().len(), 3);
    t.keys("ctrl-n");
    assert_eq!(t.titles().len(), 3, "these keys belong to the file tree now");
    // Also over a menu, and with a second one.
    for keys in ["alt-f", "f9"] {
        t.keys(keys);
        assert!(t.work(|w, _| w.picker().is_some()) && t.menu().is_none(), "{keys}");
        t.keys("escape");
    }
    assert!(!t.work(|w, _| w.picker().is_some()));
}

#[test]
fn a_file_with_mistakes_leaves_the_shortcuts_alone() {
    let mut t = Test::new("keys-broken", "a.txt", "");
    std::fs::write(t.folder.join("keys.json"), "{ \"Save\": ").unwrap();
    let file = t.folder.join("keys.json");
    t.change(|w, _, cx| w.use_shortcuts(file, cx));
    assert!(t.notices()[0].starts_with("Cannot read"), "{:?}", t.notices());
    t.keys("ctrl-n");
    assert_eq!(t.titles().len(), 2);
}
