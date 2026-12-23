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
