//! Typing, selecting, the mouse and files on disk.

use gpui::{Modifiers, PlatformInput, ScrollDelta, ScrollEvent, point, px};
use testing::{TEXT, Test};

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
fn lines_and_nothing_are_copied_well() {
    let mut t = Test::new("copy-lines", "a.txt", "one\r\ntwo\r\n");
    // A line that was not selected goes above the current one, and not into it.
    t.keys("ctrl-c down right ctrl-v");
    assert_eq!(t.text(), "one\r\none\r\ntwo\r\n");
    assert_eq!(t.position(), (2, 1), "the cursor stays in its line");
    // From another program, with other line breaks.
    t.set_clipboard("x\ny");
    t.keys("ctrl-v");
    assert_eq!(t.text(), "one\r\none\r\ntx\r\nywo\r\n");
    // Nothing to copy or cut leaves the clipboard alone.
    t.keys("ctrl-n ctrl-c ctrl-x");
    assert_eq!(t.clipboard(), "x\ny");
}

#[test]
fn the_mouse_finds_the_right_text() {
    let mut t = Test::new("mouse", "a.txt", "alpha beta\n\tgamma delta\n");
    // Line 2 is 20 to 40 pixels below the tabs. Far to the right means the end of the line.
    t.click_at(850., TEXT + 30.);
    t.keys("!");
    assert_eq!(t.text(), "alpha beta\n\tgamma delta!\n");
    t.click(850., TEXT + 10., 2, Modifiers::default());
    assert_eq!(t.selected(), "beta");
    t.click(850., TEXT + 10., 3, Modifiers::default());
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

/// Turns wrapping on for a window that is 900 pixels wide.
fn wrapped(name: &str, content: &str) -> Test {
    let mut t = Test::new(name, "a.txt", content);
    t.keys("alt-z");
    t.draw();
    t
}

#[test]
fn long_lines_are_wrapped() {
    let long = "    ".to_owned() + &"seven77 ".repeat(40);
    let mut t = wrapped("wrap", &format!("{long}\nshort\n"));
    t.screenshot();
    // Down and up go by rows, and keep the column.
    t.keys("ctrl-home end");
    let (line, end) = t.position();
    assert!(line == 0 && (50..200).contains(&end), "the end of the row, not of the line: {end}");
    t.keys("end");
    assert_eq!(t.position(), (0, long.len() as u32), "then that of the line");
    t.keys("ctrl-home right right right right right right down");
    let (line, second) = t.position();
    assert_eq!(line, 0);
    assert!(second > end, "{second}");
    t.keys("home");
    let start = t.position().1;
    assert!(start > end && start <= second && long[start as usize..].starts_with("seven77"), "{start}");
    assert_eq!(second, start + 2, "rows start under the text of the line");
    t.keys("right right up");
    assert_eq!(t.position(), (0, 6));
    t.keys("ctrl-end up");
    assert_eq!(t.position(), (1, 0));
    t.keys("up");
    assert_eq!(t.position().0, 0);
    assert!(t.position().1 > second, "the last row of the long line");
    // The mouse finds the second row, and what is right of its end.
    t.click_at(890., TEXT + 33.);
    let clicked = t.position();
    assert!(clicked.0 == 0 && clicked.1 > second, "{clicked:?}");
    t.keys("x");
    assert_eq!(t.text().find('x'), Some(clicked.1 as usize));
    t.keys("ctrl-z alt-z");
    t.click_at(300., TEXT + 33.);
    assert_eq!(t.position().0, 1, "one row for each line again");
}

#[test]
fn one_very_long_line_can_be_read_to_its_end() {
    let mut t = wrapped("wrap-long", &"\twörter 👋 und mehr ".repeat(800));
    t.keys("ctrl-end");
    let end = t.position();
    t.screenshot();
    let mut last = end;
    // Never stuck, and never back.
    for _ in 0..60 {
        t.keys("up");
        assert!(t.position() < last, "{last:?}");
        last = t.position();
    }
    t.keys("pageup pageup pagedown shift-pagedown");
    assert!(!t.selected().is_empty());
    t.keys("ctrl-home");
    t.draw();
    t.wheel((300., TEXT + 100.), -100_000., false);
    t.draw();
    t.click_at(870., TEXT + 11.);
    assert!(end.1 - t.position().1 < 200, "scrolled to the last row: {:?} of {end:?}", t.position());
}

#[test]
fn typing_goes_on_while_a_file_is_written() {
    let mut t = Test::new("saving", "a.txt", "one\n");
    let (changed, unchanged) = (["a.txt •"], ["a.txt"]);
    t.quick_keys("a ctrl-s b");
    assert_eq!((t.on_disk("a.txt").as_str(), &t.titles()[..]), ("one\n", &changed.map(String::from)[..]));
    t.draw();
    assert_eq!((t.on_disk("a.txt").as_str(), &t.titles()[..]), ("aone\n", &changed.map(String::from)[..]));
    // The second one waits for the first, and nothing thinks that another program was there.
    t.quick_keys("ctrl-s c ctrl-s d ctrl-s");
    t.draw();
    assert_eq!(
        (t.on_disk("a.txt").as_str(), &t.titles()[..]),
        ("abcdone\n", &unchanged.map(String::from)[..])
    );
    assert!(t.notices().is_empty());
    // A tab that is closed at once is saved too, without a question.
    t.quick_keys("e ctrl-s ctrl-w");
    t.draw();
    assert_eq!((t.on_disk("a.txt").as_str(), t.titles().len()), ("abcdeone\n", 1));
    assert_eq!(t.titles(), ["Untitled-1"]);
}
