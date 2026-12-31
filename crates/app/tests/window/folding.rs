//! Blocks that are folded: what is hidden, how the cursor goes over it, and what opens it again.

use gpui::{Modifiers, MouseMoveEvent, PlatformInput, point, px};
use testing::{TEXT, Test, WIDTH};

const CODE: &str = "fn one() {\n    if a {\n        b();\n    }\n}\nfn two() {\n    c();\n}\nend\n";
const ROW: f32 = 22.;

fn hidden(t: &mut Test) -> Vec<usize> {
    t.change(|w, _, cx| w.editor().clone().update(cx, |view, _| view.hidden_lines()))
}

/// The middle of a row on screen.
fn row(row: usize) -> f32 {
    TEXT + ROW * (row as f32 + 0.5)
}

#[test]
fn a_block_is_folded_and_the_cursor_goes_over_it() {
    let mut t = Test::new("fold", "a.rs", CODE);
    t.keys("down down ctrl-shift-[");
    assert_eq!((hidden(&mut t), t.position()), (vec![2], (1, 10)), "the cursor stays where it can be seen");
    t.keys("ctrl-{");
    assert_eq!(hidden(&mut t), [1, 2, 3], "the next time it is the block around it, as real keys say it");
    t.screenshot();
    assert_eq!(t.position(), (0, 10));
    t.keys("down");
    assert_eq!(t.position(), (4, 1));
    t.keys("left left");
    assert_eq!(t.position(), (0, 10));
    t.keys("right");
    assert_eq!(t.position(), (4, 0));
    t.keys("up");
    assert_eq!(t.position(), (0, 0));
    t.keys("pagedown");
    assert_eq!(t.position().0, 9);
    t.keys("pageup");
    assert_eq!((t.position().0, hidden(&mut t).len()), (0, 3));
    // What was folded within it stays so.
    t.keys("ctrl-shift-]");
    assert_eq!(hidden(&mut t), [2]);
    t.keys("ctrl-k ctrl-0");
    assert_eq!(hidden(&mut t), [1, 2, 3, 6]);
    t.keys("ctrl-k ctrl-j");
    assert!(hidden(&mut t).is_empty());
    assert_eq!(t.titles(), ["a.rs"], "nothing was changed");
}

#[test]
fn folds_stay_with_their_lines_and_nothing_hidden_is_lost() {
    let mut t = Test::new("fold-edit", "a.rs", CODE);
    t.keys("ctrl-shift-[ ctrl-home enter x");
    assert_eq!(hidden(&mut t), [2, 3, 4]);
    // Typing in the first line keeps it folded.
    t.keys("end y");
    assert_eq!((t.text().lines().nth(1), hidden(&mut t)), (Some("xfn one() {y"), vec![2, 3, 4]));
    // A new line below it would be hidden, so the block opens.
    t.keys("enter");
    assert!(hidden(&mut t).is_empty());
    t.keys("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(t.text(), CODE);
    t.keys("ctrl-home ctrl-shift-[");
    assert_eq!(hidden(&mut t), [1, 2, 3]);
    t.keys("ctrl-shift-k");
    assert_eq!((t.text(), hidden(&mut t)), (CODE.split_once('\n').unwrap().1.to_owned(), vec![]));
    t.keys("ctrl-z ctrl-home ctrl-k ctrl-0 ctrl-a");
    assert_eq!(t.copied(), CODE, "a selection has what is hidden in it");
    // Three clicks take the line with what is folded into it.
    t.click(150., row(0), 3, Modifiers::default());
    assert_eq!(t.selected(), CODE.lines().take(4).map(|line| format!("{line}\n")).collect::<String>());
}

#[test]
fn what_leads_into_a_folded_block_opens_it() {
    let mut t = Test::new("fold-open", "a.rs", CODE);
    t.keys("ctrl-k ctrl-0 ctrl-g 7 enter");
    assert_eq!((t.position().0, hidden(&mut t)), (6, vec![1, 2, 3]));
    t.keys("ctrl-home ctrl-f b ( enter escape");
    assert_eq!((t.position().0, hidden(&mut t)), (2, vec![]));
}

#[test]
fn arrows_and_marks_are_clicked() {
    let mut t = Test::new("fold-mouse", "a.rs", CODE);
    let before = t.screenshot();
    let left = t.change(|w, _, cx| w.editor().read(cx).text_left().unwrap());
    let arrow = f32::from(left) - 10.;
    let position = point(px(arrow), px(row(3)));
    let modifiers = Modifiers::default();
    t.event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }));
    assert!(t.screenshot() != before, "the arrows are shown");
    t.click_at(arrow, row(2));
    assert_eq!((hidden(&mut t), t.position()), (vec![], (2, 0)), "no block starts there");
    t.click_at(arrow, row(0));
    assert_eq!(hidden(&mut t), [1, 2, 3]);
    t.screenshot();
    // The next row is another line now.
    t.click_at(arrow, row(2));
    assert_eq!(hidden(&mut t), [1, 2, 3, 6]);
    t.click_at(arrow, row(2));
    assert_eq!(hidden(&mut t), [1, 2, 3]);
    // "fn one() {" has ten letters, and the mark is behind them.
    let letter = t.change(|w, _, cx| w.editor().read(cx).letter().unwrap());
    t.click_at(f32::from(left + letter * 10.) + 15., row(0));
    assert!(hidden(&mut t).is_empty());
}

#[test]
fn long_texts_scroll_over_what_is_folded() {
    let block = |i: usize| format!("fn f{i}() {{\n{}}}\n", "    work();\n".repeat(50));
    let mut t = Test::new("fold-scroll", "a.rs", &(0..100).map(block).collect::<String>());
    for wrap in [false, true] {
        t.keys("ctrl-home ctrl-k ctrl-0");
        assert_eq!(hidden(&mut t).len(), 5000);
        t.wheel((300., row(2)), -ROW * 10., false);
        assert_eq!(t.first_line(), 5 * 52, "two rows for each block");
        t.screenshot();
        t.wheel((300., row(2)), -1e6, false);
        assert_eq!(t.first_line(), 5200, "until only the last line is left");
        // The bar is as long as what is shown, and so is the minimap.
        t.drag((WIDTH - 7., 465.), (WIDTH - 7., TEXT), 1);
        assert_eq!(t.first_line(), 0);
        t.keys("ctrl-end up up");
        assert_eq!(t.position().0, 5200 - 52);
        t.keys("ctrl-g 2 0 0 0 enter");
        let first = t.first_line();
        assert!((1900..2000).contains(&first), "{first}");
        assert_eq!(hidden(&mut t).len(), 4950);
        t.keys("ctrl-k ctrl-j");
        if !wrap {
            t.keys("alt-z");
        }
    }
}
