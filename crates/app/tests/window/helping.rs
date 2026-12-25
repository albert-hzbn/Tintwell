//! What the editor does by itself while typing and saving, and what it shows besides the text.

use testing::Test;

/// A window that uses these settings.
fn with(name: &str, file: &str, content: &str, settings: &str) -> Test {
    let mut t = Test::new(name, file, content);
    let place = t.folder.join("settings.json");
    std::fs::write(&place, settings).unwrap();
    t.change(|w, _, cx| w.use_settings(place, cx));
    t.draw();
    t
}

/// Lets a pause pass, as after typing.
fn pause(t: &mut Test) {
    t.cx.advance_clock(std::time::Duration::from_secs(2));
    t.draw();
}

#[test]
fn pairs_and_new_lines_while_typing() {
    let mut t = Test::new("pairs", "a.rs", "");
    t.type_text("fn f(a: &'a str) {");
    t.keys("enter g ( \" x");
    assert_eq!(t.text(), "fn f(a: &'a str) {\n    g(\"x\")\n}");
    t.keys("ctrl-a backspace ( backspace");
    assert_eq!(t.text(), "");
    // A notebook, a field or a file with other settings is another matter.
    t.keys("ctrl-f (");
    assert_eq!(t.text(), "");
    let settings = r#"{ "editor.autoClosingBrackets": "never", "editor.autoIndent": "keep" }"#;
    let mut t = with("no-pairs", "a.rs", "", settings);
    t.keys("{ enter x");
    assert_eq!(t.text(), "{\nx");
}

#[test]
fn a_file_keeps_its_indentation() {
    let mut t = with("tabs", "a.c", "{\n\tone;\n}\n", r#"{ "editor.tabSize": 2 }"#);
    t.keys("ctrl-home down end enter tab x");
    assert_eq!(t.text(), "{\n\tone;\n\t\tx\n}\n");
    let own = r#"{ "editor.tabSize": 2, "editor.detectIndentation": false }"#;
    let mut t = with("no-tabs", "a.c", "{\n\tone;\n}\n", own);
    t.keys("tab");
    assert_eq!(t.text(), "  {\n\tone;\n}\n");
    t.keys("ctrl-k shift-i");
    assert_eq!(t.text(), "\t{\n\tone;\n}\n");
}

#[test]
fn saving_cleans_up_if_that_is_wanted() {
    let settings = r#"{ "files.trimTrailingWhitespace": true, "files.insertFinalNewline": true }"#;
    let mut t = with("tidy", "a.txt", "one  \ntwo", settings);
    t.keys("ctrl-end x ctrl-s");
    assert_eq!(t.on_disk("a.txt"), "one\ntwox\n");
    assert_eq!((t.position(), t.titles()), ((1, 4), vec!["a.txt".to_owned()]));
    let mut t = with("tidy-markdown", "a.md", "one  \ntwo", settings);
    t.keys("x ctrl-s");
    assert_eq!(t.on_disk("a.md"), "xone  \ntwo\n", "two spaces are a line break there");
}

#[test]
fn texts_are_saved_after_a_pause() {
    let mut t = Test::new("auto-save", "a.txt", "one\n");
    t.keys("x");
    pause(&mut t);
    assert_eq!(t.on_disk("a.txt"), "one\n", "not without being asked to");
    t.keys("ctrl-k f y");
    pause(&mut t);
    assert_eq!(t.on_disk("a.txt"), "xyone\n");
    assert_eq!(t.titles(), ["a.txt"]);
    // What another program wrote stays, and there is one question and not one for each letter.
    std::fs::write(t.folder.join("a.txt"), "changed elsewhere\n").unwrap();
    for keys in ["a", "b"] {
        t.keys(keys);
        pause(&mut t);
    }
    assert_eq!(t.on_disk("a.txt"), "changed elsewhere\n");
    assert_eq!(t.notices().len(), 1);
    t.click_button();
    assert_eq!(t.on_disk("a.txt"), "xyabone\n");
    t.keys("c");
    pause(&mut t);
    assert_eq!(t.on_disk("a.txt"), "xyabcone\n", "it goes on after that");
    // A text without a file asks for nothing.
    t.keys("ctrl-n z");
    pause(&mut t);
    assert_eq!(t.titles()[1], "Untitled-1 •");
}

#[test]
fn half_a_setting_does_not_count() {
    let mut t = with("auto-save-settings", "a.txt", "", r#"{ "files.autoSave": "afterDelay" }"#);
    t.open("settings.json");
    t.keys("x");
    pause(&mut t);
    assert_eq!(t.on_disk("settings.json"), r#"{ "files.autoSave": "afterDelay" }"#);
}

#[test]
fn guides_whitespace_and_cursors_are_drawn() {
    let code = "fn main() {\n    if x {\n\n        same(1);\n\tsame(2);\n    }\n}\n";
    let plain = r#"{ "editor.guides.indentation": false, "editor.matchBrackets": "never",
        "editor.selectionHighlight": false }"#;
    let mut t = with("guides", "a.rs", code, plain);
    // The brackets of main, and then a word that is there twice.
    let look = |t: &mut Test| {
        t.keys("ctrl-home end");
        let brackets = t.screenshot();
        t.keys("down down down home ctrl-shift-right");
        (brackets, t.screenshot())
    };
    let before = look(&mut t);
    let file = t.folder.join("settings.json");
    let mut seen = vec![before];
    for settings in [
        r#"{ "editor.matchBrackets": "never", "editor.selectionHighlight": false }"#,
        "{}",
        r#"{ "editor.renderWhitespace": "all" }"#,
        r#"{ "editor.renderWhitespace": "all", "editor.rulers": [40] }"#,
        r#"{ "editor.renderWhitespace": "all", "editor.rulers": [40], "editor.cursorStyle": "block" }"#,
        r#"{ "editor.renderWhitespace": "all", "editor.rulers": [40], "editor.cursorStyle": "block",
            "editor.lineNumbers": "relative" }"#,
        r#"{ "editor.renderWhitespace": "all", "editor.rulers": [40], "editor.cursorStyle": "underline",
            "editor.lineNumbers": "relative", "editor.lineHeight": 2, "editor.renderLineHighlight": "none" }"#,
    ] {
        std::fs::write(&file, settings).unwrap();
        let place = file.clone();
        t.change(|w, _, cx| w.use_settings(place, cx));
        let now = look(&mut t);
        let last = seen.last().unwrap();
        assert!(now.0 != last.0 && now.1 != last.1, "nothing changed with {settings}");
        seen.push(now);
    }
}

#[test]
fn everything_is_drawn_in_wrapped_and_strange_texts() {
    let all = r#"{ "editor.renderWhitespace": "all", "editor.rulers": [10], "editor.cursorStyle": "block",
        "editor.wordWrap": "on" }"#;
    let long = "\t wörter 👋 (und) mehr ".repeat(1500);
    let mut t = with("strange", "a.txt", &format!("{long}\n\r\n  \n\u{7}(\n{long}"), all);
    t.keys("ctrl-d ctrl-end shift-left shift-left shift-left pageup ctrl-home end down right");
    t.screenshot();
    t.keys("alt-z ctrl-end shift-left shift-left shift-left ctrl-home end left");
    t.screenshot();
}
