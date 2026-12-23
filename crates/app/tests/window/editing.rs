//! Typing, selecting, the mouse and files on disk.

use gpui::{Modifiers, PlatformInput, ScrollDelta, ScrollEvent, point, px};
use testing::{TOP, Test};

#[test]
fn typing_undo_and_saving() {
    let mut t = Test::new("typing", "a.txt", "one\ntwo\n");
    t.keys("end x shift-y enter z");
    assert_eq!(t.text(), "oneXy\nz\ntwo\n".replace("Xy", "xY"));
    t.keys("ctrl-s");
    assert_eq!(t.on_disk("a.txt"), "onexY\nz\ntwo\n");
    t.keys("ctrl-z ctrl-z ctrl-z");
    assert_eq!(t.text(), "one\ntwo\n");
    t.keys("ctrl-shift-z");
    assert_eq!(t.text(), "onexY\ntwo\n");
}

#[test]
fn clipboard_and_several_cursors() {
    let mut t = Test::new("cursors", "a.txt", "foo bar\nfoo baz\n");
    t.keys("ctrl-d ctrl-d q");
    assert_eq!(t.text(), "q bar\nq baz\n");
    t.keys("escape ctrl-a ctrl-c ctrl-end ctrl-v");
    assert_eq!(t.text(), "q bar\nq baz\nq bar\nq baz\n");
}

#[test]
fn the_mouse_finds_the_right_text() {
    let mut t = Test::new("mouse", "a.txt", "alpha beta\n\tgamma delta\n");
    // Line 2 is 20 to 40 pixels below the tabs. Far to the right means the end of the line.
    t.click_at(850., TOP + 30.);
    t.keys("!");
    assert_eq!(t.text(), "alpha beta\n\tgamma delta!\n");
    t.click(850., TOP + 10., 2, Modifiers::default());
    assert_eq!(t.selected(), "beta");
    t.click(850., TOP + 10., 3, Modifiers::default());
    assert_eq!(t.selected(), "alpha beta\n");
}

#[test]
fn the_view_follows_the_cursor_and_the_wheel() {
    let mut t = Test::new("scroll", "a.txt", &"line\n".repeat(1_000_000));
    t.keys("ctrl-end");
    let bottom = t.first_line();
    assert!(bottom > 999_900, "{bottom}");
    t.keys("up x");
    assert_eq!(t.first_line(), bottom, "the cursor was still visible");
    t.keys("ctrl-home");
    assert_eq!(t.first_line(), 0);
    t.event(PlatformInput::Scroll(ScrollEvent {
        position: point(px(400.), px(200.)),
        delta: ScrollDelta::Lines(point(0., -30.)),
        ..Default::default()
    }));
    assert_eq!(t.first_line(), 30);
}

#[test]
fn a_file_changed_by_another_program_is_not_overwritten() {
    let mut t = Test::new("conflict", "a.txt", "mine\n");
    t.keys("x");
    std::fs::write(t.folder.join("a.txt"), "changed elsewhere\n").unwrap();
    t.keys("ctrl-s");
    assert_eq!(t.on_disk("a.txt"), "changed elsewhere\n");
    let selected = t.selected();
    t.click_button();
    assert_eq!(t.on_disk("a.txt"), "xmine\n");
    assert_eq!(t.notices(), [""; 0]);
    assert_eq!(t.selected(), selected);
    t.keys("y");
    assert_eq!(t.text(), "xymine\n", "clicking the notice must not move the cursor");
}

/// Input methods first show text that is not final, and replace it as typing goes on.
#[test]
fn composing_with_an_input_method() {
    use gpui::EntityInputHandler;
    let mut t = Test::new("composing", "a.txt", "👋 \n");
    t.keys("end");
    let editor = t.cx.update(|cx| t.workspace.read(cx).editor().clone());
    let mut compose = |text: &str, done: bool| {
        t.cx.update_window(t.window, |_, window, cx| {
            editor.update(cx, |e, cx| {
                if done {
                    e.replace_text_in_range(None, text, window, cx);
                } else {
                    let end = text.encode_utf16().count();
                    e.replace_and_mark_text_in_range(None, text, Some(end..end), window, cx);
                }
                e.marked_text_range(window, cx)
            })
        })
        .unwrap()
    };
    assert_eq!(compose("に", false), Some(3..4));
    assert_eq!(compose("にほん", false), Some(3..6));
    assert_eq!(compose("日本", true), None);
    t.keys("!");
    assert_eq!(t.text(), "👋 日本!\n");
}

#[test]
fn problems_are_underlined() {
    use app::problem::{Diagnostic, Severity};
    let mut t = Test::new("problems", "demo.json", "{\n  \"count\": 12 13,\n}\n");
    let at = |column| text::Utf16Position { line: 1, column };
    let problem = Diagnostic {
        severity: Severity::Error,
        message: "Expected a comma".into(),
        start: at(14),
        end: at(16),
    };
    let workspace = t.workspace.clone();
    t.cx.update(|cx| {
        let editor = workspace.read(cx).editor().clone();
        editor.update(cx, |e, cx| e.set_diagnostics("test", &[problem], cx));
    });
    t.keys("f8");
    assert_eq!(t.position(), (1, 14));
    let image = t.screenshot();
    let red = image.pixels().filter(|p| p.0[0] > 200 && p.0[1] < 130 && p.0[2] < 130).count();
    assert!(red > 20, "no error underline was drawn");
}
