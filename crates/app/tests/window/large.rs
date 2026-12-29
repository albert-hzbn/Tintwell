//! Large texts, which are worked on in the background while the window can be used.

use std::fs::{self, File};

use testing::{TEXT, Test};

/// More than is done at once.
fn large(first: &str) -> String {
    format!("{first}{}", "nothing in this line\n".repeat(60_000))
}

fn start_opening(t: &mut Test, name: &str) {
    let path = t.folder.join(name);
    t.change(|w, window, cx| w.open_path(&path, window, cx));
}

#[test]
fn the_window_does_not_wait_for_large_files() {
    let mut t = Test::new("large-open", "a.txt", "one\n");
    fs::write(t.folder.join("large.txt"), large("first\n")).unwrap();
    start_opening(&mut t, "large.txt");
    start_opening(&mut t, "large.txt");
    t.quick_keys("x");
    assert_eq!((t.titles(), t.text()), (vec!["a.txt •".to_owned()], "xone\n".to_owned()));
    t.draw();
    assert_eq!(t.titles(), ["a.txt •", "large.txt"], "opened once");
    assert_eq!(t.text(), large("first\n"));
    // It is there already, so this takes no time.
    t.keys("ctrl-pageup");
    start_opening(&mut t, "large.txt");
    assert_eq!(t.text().len(), large("first\n").len());
    assert!(t.notices().is_empty());
}

#[test]
fn large_files_that_cannot_be_opened_say_why() {
    let mut t = Test::new("large-bad", "a.txt", "one\n");
    fs::write(t.folder.join("binary"), vec![0xff; 2_000_000]).unwrap();
    // It has no content, and takes no room on the disk.
    File::create(t.folder.join("huge")).unwrap().set_len(5 << 30).unwrap();
    t.open("binary");
    t.open("huge");
    let notices = t.notices();
    assert!(notices[0].contains("UTF-8") && notices[1].contains("4 GB"), "{notices:?}");
    assert_eq!(t.titles(), ["a.txt"]);
}

#[test]
fn what_is_typed_while_everything_is_replaced_stays() {
    let mut t = Test::new("large-replace", "a.txt", &large("one\n"));
    t.keys("ctrl-h l i n e tab w o r d");
    t.quick_keys("ctrl-alt-enter escape ctrl-home x");
    assert!(t.text() == large("xone\n"), "not replaced yet");
    t.draw();
    assert!(t.text() == large("xone\n").replace("line", "word"));
    assert_eq!(t.position(), (0, 1), "the cursor stays with what is typed");
    t.keys("ctrl-z");
    assert!(t.text() == large("xone\n"), "one step to undo");
}

#[test]
fn large_texts_are_cleaned_up_before_they_are_saved() {
    let mut t = Test::new("large-save", "a.txt", &large("one\n"));
    let place = t.folder.join("settings.json");
    fs::write(&place, r#"{ "files.trimTrailingWhitespace": true }"#).unwrap();
    t.change(|w, _, cx| w.use_settings(place, cx));
    t.quick_keys("end space space down ctrl-s end x");
    t.draw();
    let wanted = large("one\n").replacen("line\n", "linex\n", 1);
    assert!(t.text() == wanted && t.on_disk("a.txt") == wanted);
    assert_eq!((t.titles(), t.position().0), (vec!["a.txt".to_owned()], 1));
}

#[test]
fn reverting_a_large_text_does_not_take_what_is_typed_meanwhile() {
    let mut t = Test::new("large-revert", "a.txt", &large("one\n"));
    t.keys("x");
    t.quick_keys("ctrl-k u y");
    t.draw();
    assert!(t.text() == large("xyone\n"));
    assert!(t.notices()[0].starts_with("Not reverted"), "{:?}", t.notices());
    t.keys("ctrl-k u");
    assert!(t.text() == large("one\n"));
    assert_eq!(t.titles(), ["a.txt"]);
}

#[test]
fn a_session_with_large_files_keeps_their_order() {
    let mut t = Test::new("large-session", "a.txt", "one\ntwo\n");
    fs::write(t.folder.join("large.txt"), large("first\n")).unwrap();
    let folder = t.folder.clone();
    let path = |name: &str| folder.join(name).canonicalize().unwrap();
    let files = serde_json::json!({ "active": 1, "files": [
        { "path": path("large.txt"), "line": 7, "column": 2 },
        { "path": path("a.txt"), "line": 1, "column": 1 },
    ]});
    let session = folder.join("session.json");
    fs::write(&session, files.to_string()).unwrap();
    t.keys("ctrl-w");
    let place = session.clone();
    t.change(|w, window, cx| w.use_session(place, true, window, cx));
    // Closing now does not forget what was not open yet.
    assert_eq!(t.titles().len(), 1);
    t.change(|w, window, cx| w.use_session(folder.join("other.json"), false, window, cx));
    t.draw();
    assert_eq!((t.titles(), t.position()), (vec!["large.txt".into(), "a.txt".into()], (1, 1)));
    t.keys("ctrl-pageup");
    assert_eq!(t.position(), (7, 2));
}

#[test]
fn commands_on_much_text_keep_their_order() {
    let mut t = Test::new("large-order", "a.rs", &large("one\n"));
    let lines =
        |text: &str, before: &str| text.lines().map(|line| format!("{before}{line}\n")).collect::<String>();
    t.quick_keys("ctrl-a ctrl-/");
    assert!(t.text() == large("one\n"), "the window did not wait");
    t.draw();
    assert!(t.text() == lines(&large("one\n"), "// "));
    // One after the other, and what is typed comes last.
    t.quick_keys("tab ctrl-/ ctrl-home x");
    assert!(t.text() == lines(&large("one\n"), "// "), "the window did not wait for them");
    t.draw();
    let text = t.text();
    assert!(text == format!("x{}", lines(&large("one\n"), "    ")), "{:?}", &text[..60]);
    t.quick_keys("ctrl-z ctrl-z ctrl-z ctrl-z");
    t.draw();
    assert!(t.text() == large("one\n"));
    assert_eq!(t.position(), (60_000, 0), "one cursor, at the last change");
    // A second command waits for the first.
    t.quick_keys("ctrl-a tab tab");
    t.draw();
    assert!(t.text() == lines(&large("one\n"), "        "));
    // Copying takes the text as it is after what was done before.
    t.quick_keys("shift-tab ctrl-a ctrl-c");
    t.draw();
    assert!(t.clipboard() == lines(&large("one\n"), "    "));
}

#[test]
fn a_large_paste_is_there_when_something_is_typed_after_it() {
    let mut t = Test::new("large-paste", "a.txt", "ab\n");
    let much = large("one\n");
    t.set_clipboard(&much);
    t.quick_keys("right ctrl-v");
    assert_eq!(t.text(), "ab\n");
    t.quick_keys("x y left z");
    assert_eq!(t.text(), "ab\n", "the window did not wait");
    t.draw();
    assert!(t.text() == format!("a{much}xzyb\n"));
    t.quick_keys("ctrl-end ctrl-shift-home");
    t.draw();
    assert!(t.selected() == t.text());
    t.quick_keys("ctrl-z ctrl-z ctrl-z ctrl-v x");
    // Copying needs the text, so that it is all there now.
    t.quick_keys("ctrl-c");
    t.draw();
    assert!(t.text() == format!("a{much}xb\n"), "not pasted twice");
}

#[test]
fn copying_and_moving_by_rows_wait_their_turn() {
    let mut t = Test::new("large-turn", "a.txt", &large("one\n"));
    let lines = large("one\n").lines().map(|line| format!("    {line}\n")).collect::<String>();
    // Indenting leaves the first spaces out of the selection.
    t.keys("ctrl-a tab ctrl-c");
    let wanted = t.clipboard();
    assert!(wanted == lines[4..]);
    t.keys("ctrl-z");
    t.quick_keys("ctrl-a tab ctrl-c");
    t.draw();
    assert!(t.clipboard() == wanted);
    t.keys("ctrl-z");
    t.set_clipboard("before");
    t.quick_keys("ctrl-a tab ctrl-a ctrl-c");
    assert_eq!(
        (t.clipboard(), t.text() == large("one\n")),
        ("before".into(), true),
        "the window did not wait"
    );
    t.draw();
    assert!(t.clipboard() == lines);
    // Pasting before it is there pastes this, and not what was copied before.
    t.set_clipboard("before");
    t.quick_keys("ctrl-z ctrl-a tab ctrl-a ctrl-c ctrl-end ctrl-v x");
    t.draw();
    assert!(t.text() == lines.repeat(2) + "x");
    // Another place asks for it.
    t.set_clipboard("before");
    t.quick_keys("ctrl-a shift-tab ctrl-a ctrl-c ctrl-f ctrl-v");
    t.draw();
    assert!(t.clipboard() == large("one\n").repeat(2) + "x");
    // What is copied last counts, and cutting takes the text away.
    t.quick_keys("escape ctrl-a tab ctrl-a ctrl-c ctrl-home shift-right ctrl-c");
    t.draw();
    assert_eq!(t.clipboard(), " ");
    t.quick_keys("ctrl-a tab ctrl-a ctrl-x");
    t.draw();
    assert_eq!(t.text(), "");
    assert!(t.clipboard().starts_with("        one\n"));

    // Rows of wrapped lines, after a paste and without waiting for it, are where they are otherwise.
    let long = "word ".repeat(300) + "\n" + &large("one\n");
    t.set_clipboard(&long);
    t.keys("alt-z ctrl-v ctrl-home down down end");
    let wanted = t.position();
    assert!(wanted.0 == 0 && (100..1400).contains(&wanted.1), "in the third row: {wanted:?}");
    // Over a text with as many lines, since the width of their numbers matters too.
    let other = long.replace("word", "text");
    t.set_clipboard(&other);
    t.quick_keys("ctrl-a ctrl-v ctrl-home down down end");
    assert!(t.text() == long, "the window did not wait");
    t.draw();
    assert!(t.text() == other);
    assert_eq!(t.position(), wanted);
}

#[test]
fn saving_and_closing_wait_for_what_runs_in_the_background() {
    let mut t = Test::new("large-close", "a.txt", &large("one\n"));
    t.quick_keys("ctrl-a tab ctrl-s ctrl-w");
    t.draw();
    assert!(t.on_disk("a.txt").starts_with("    one\n    nothing"));
    assert_eq!(t.titles(), ["Untitled-1"], "closed without a question");
    // Without saving there is a question, as if it had been done at once.
    t.open("a.txt");
    t.quick_keys("ctrl-a tab ctrl-w");
    t.draw();
    assert_eq!(t.titles(), ["a.txt •"]);
}

#[test]
fn copying_much_text_does_not_hold_up_the_window() {
    let mut t = Test::new("large-copy", "a.txt", &large("one\n"));
    t.set_clipboard("before");
    t.quick_keys("ctrl-a ctrl-c");
    assert_eq!(t.clipboard(), "before");
    t.draw();
    assert!(t.clipboard() == large("one\n"));
    // Pasting at once pastes this, and not what was copied before.
    t.set_clipboard("before");
    t.quick_keys("ctrl-c ctrl-end ctrl-v x");
    t.draw();
    assert!(t.text() == large("one\n").repeat(2) + "x");
    // What is copied last stays, though the first one takes longer.
    t.quick_keys("ctrl-a ctrl-c ctrl-home shift-right ctrl-c");
    t.draw();
    assert_eq!(t.clipboard(), "o");
    // Cutting takes the text away and keeps it.
    t.quick_keys("ctrl-a ctrl-x");
    t.draw();
    assert_eq!(t.text(), "");
    assert!(t.clipboard() == large("one\n").repeat(2) + "x");
}

#[test]
fn a_click_does_not_change_what_a_running_command_is_about() {
    let lines = |before: &str| large("one\n").lines().map(|l| format!("{before}{l}\n")).collect::<String>();
    for keys in ["tab", "tab tab"] {
        let before = " ".repeat(4 * keys.split(' ').count());
        for finishes_first in [true, false] {
            let mut t = Test::new("large-click", "a.txt", &large("one\n"));
            t.quick_keys("ctrl-a");
            t.quick_keys(keys);
            // At the end of a line, without waiting as `click_at` does.
            let at = gpui::point(gpui::px(600.), gpui::px(TEXT + 11.));
            let down = gpui::MouseDownEvent { position: at, click_count: 1, ..Default::default() };
            let window = t.window;
            let press = gpui::PlatformInput::MouseDown(down);
            t.cx.update_window(window, |_, window, cx| window.dispatch_event(press, cx)).unwrap();
            let line = t.position().0 as usize;
            assert_eq!((t.selected(), line < 60_000), (String::new(), true));
            if finishes_first {
                t.draw();
            }
            t.quick_keys("x");
            t.draw();
            let mut wanted: Vec<_> = lines(&before).lines().map(str::to_owned).collect();
            wanted[line].push('x');
            let wanted = wanted.join("\n") + "\n";
            assert!(t.text() == wanted, "{keys} {finishes_first}: {:?}", &t.text()[..60]);
        }
    }
}

#[test]
fn undoing_back_to_the_saved_text_is_noticed_in_large_texts() {
    let mut t = Test::new("large-same", "a.txt", &large("one\n"));
    t.keys("x");
    assert_eq!(t.titles(), ["a.txt •"]);
    t.quick_keys("ctrl-z");
    assert_eq!(t.titles(), ["a.txt •"], "not compared yet");
    t.draw();
    assert_eq!(t.titles(), ["a.txt"]);
    // As long as before, but not the same.
    t.keys("shift-right x");
    assert_eq!(t.titles(), ["a.txt •"]);
    // What is typed while the texts are compared counts.
    t.quick_keys("ctrl-z ctrl-z y");
    t.draw();
    assert_eq!(t.titles(), ["a.txt •"]);
}
