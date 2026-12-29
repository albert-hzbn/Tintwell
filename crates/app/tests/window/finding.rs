//! Finding and replacing.

use testing::Test;

#[test]
fn finding_and_replacing() {
    let mut t = Test::new("find", "a.txt", "one two\none ONE\n");
    t.keys("ctrl-f o n e");
    let count = |t: &mut Test| t.work(|w, _| w.match_count());
    assert_eq!((count(&mut t), t.selected().as_str()), (3, "one"));
    t.keys("alt-c");
    assert_eq!(count(&mut t), 2);
    t.keys("ctrl-h tab 1");
    t.screenshot();
    t.keys("ctrl-alt-enter");
    assert_eq!(t.text(), "1 two\n1 ONE\n");
    assert_eq!(count(&mut t), 0);
    t.keys("escape ctrl-z");
    assert_eq!(t.text(), "one two\none ONE\n");
    t.keys("ctrl-home f3 f3");
    assert_eq!(t.position(), (1, 3), "F3 works with the bar closed");
    t.keys("shift-f3 x");
    assert_eq!(t.text(), "x two\none ONE\n");
}

#[test]
fn replacing_one_at_a_time() {
    let mut t = Test::new("replace-one", "a.txt", "a a a\n");
    t.keys("ctrl-h a tab b enter enter");
    assert_eq!(t.text(), "b b a\n");
    t.keys("escape");
    assert_eq!(t.selected(), "a");
}

/// More than is searched at once.
fn large(first: &str) -> String {
    format!("{first}{}", "nothing in this line\n".repeat(60_000))
}

#[test]
fn large_texts_are_searched_in_the_background() {
    let mut t = Test::new("find-large", "a.txt", &large("one a\none b\none c\n"));
    let count = |t: &mut Test| t.work(|w, _| w.match_count());
    // Enter is pressed before there are any matches, and counts anyway.
    t.quick_keys("ctrl-f o n e enter");
    assert_eq!(count(&mut t), 0);
    t.draw();
    assert_eq!((count(&mut t), t.selected(), t.position()), (3, "one".to_owned(), (1, 3)));
    // What was typed last counts, not what is found last.
    t.quick_keys("ctrl-a n o t h enter");
    t.draw();
    assert_eq!((count(&mut t), t.position().0), (20_000, 4));
    // An edit moves the matches.
    t.keys("ctrl-a o n e");
    let editor = t.work(|w, _| w.editor().clone());
    t.change(|_, _, cx| editor.update(cx, |e, cx| e.update(cx, |e| e.replace(0..0, "one\n"))));
    t.draw();
    assert_eq!(count(&mut t), 4);
    // With the bar closed, and closed while it searches.
    t.keys("escape ctrl-home f3 f3");
    assert_eq!(t.position(), (1, 3));
    t.quick_keys("ctrl-f o n e escape");
    t.draw();
    assert_eq!(count(&mut t), 0);
}

#[test]
fn replacing_quickly_in_a_large_text_skips_nothing() {
    let mut t = Test::new("replace-large", "a.txt", &large("one a\none b\none c\n"));
    t.keys("ctrl-h o n e tab 1");
    t.quick_keys("enter enter enter");
    t.draw();
    assert!(t.text().starts_with("1 a\n1 b\n1 c\n"), "{}", &t.text()[..20]);
}
