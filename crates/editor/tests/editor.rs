//! Typing, moving and commands on lines, written with marks in the text for the cursors.

use editor::*;
use text::{Author, Buffer, Edit};

/// Builds an editor from text where `|` is a cursor and `[x|` or `|x]` a selection.
fn editor(marked: &str) -> Editor {
    let mut text = String::new();
    let mut selections = vec![];
    let mut open: Option<usize> = None;
    let mut head: Option<usize> = None;
    for c in marked.chars() {
        match c {
            '[' => open = Some(text.len()),
            '|' => match open.take() {
                Some(anchor) => selections.push(Selection::new(anchor, text.len())),
                None => {
                    if let Some(at) = head.replace(text.len()) {
                        selections.push(Selection::cursor(at));
                    }
                }
            },
            ']' => selections.push(Selection::new(text.len(), head.take().unwrap())),
            c => text.push(c),
        }
    }
    selections.extend(head.map(Selection::cursor));
    let mut editor = Editor::new(Buffer::new(&text));
    editor.select(selections);
    editor
}

fn marked(e: &Editor) -> String {
    let mut text = e.buffer().text();
    for s in e.selections().iter().rev() {
        if s.is_empty() {
            text.insert(s.head, '|');
        } else if s.anchor < s.head {
            text.insert(s.head, '|');
            text.insert(s.anchor, '[');
        } else {
            text.insert(s.anchor, ']');
            text.insert(s.head, '|');
        }
    }
    text
}

#[track_caller]
fn check(before: &str, act: impl FnOnce(&mut Editor), after: &str) {
    let mut e = editor(before);
    act(&mut e);
    assert_eq!(marked(&e), after);
}

fn go(motion: Motion) -> impl Fn(&mut Editor) {
    move |e| e.go(motion, false)
}

#[test]
fn horizontal_movement_respects_characters_and_lines() {
    check("a👨‍👩‍👧|b", go(Motion::Left), "a|👨‍👩‍👧b");
    check("a|\r\nb", go(Motion::Right), "a\r\n|b");
    check("a\r\n|b", go(Motion::Left), "a|\r\nb");
    check("|a", go(Motion::Left), "|a");
    check("a|", go(Motion::Right), "a|");
    check("x[abc|y", go(Motion::Left), "x|abcy");
    check("x|abc]y", go(Motion::Right), "xabc|y");
}

#[test]
fn word_movement() {
    check("|foo_bar + baz", go(Motion::WordRight), "foo_bar| + baz");
    check("foo_bar| + baz", go(Motion::WordRight), "foo_bar +| baz");
    check("foo bar|", go(Motion::WordLeft), "foo |bar");
    check("foo\n|bar", go(Motion::WordLeft), "foo|\nbar");
}

#[test]
fn vertical_movement_keeps_its_column() {
    let mut e = editor("long line|\nab\nlong line\n");
    e.go(Motion::Down(1), false);
    assert_eq!(marked(&e), "long line\nab|\nlong line\n");
    e.go(Motion::Down(1), false);
    assert_eq!(marked(&e), "long line\nab\nlong line|\n");
    check("\tx|\nabcdefg", go(Motion::Down(1)), "\tx\nabcde|fg");
    check("ab|c\nd", go(Motion::Up(1)), "|abc\nd");
    check("abc\n|d", go(Motion::Down(9)), "abc\nd|");
}

#[test]
fn home_goes_to_the_text_first() {
    check("    foo|", go(Motion::LineStart), "    |foo");
    check("    |foo", go(Motion::LineStart), "|    foo");
}

#[test]
fn typing_with_several_cursors() {
    check("a|\nb|\n", |e| drop(e.insert("xy")), "axy|\nbxy|\n");
    check("[one|, [two|", |e| drop(e.insert("1")), "1|, 1|");
    check("a|\nb|", |e| drop(e.paste("1\n2")), "a1|\nb2|");
    check("a|b", |e| drop(e.paste("1\n2")), "a1\n2|b");
}

#[test]
fn deleting() {
    check("a👍🏽|b", |e| drop(e.delete(Motion::Left)), "a|b");
    check("a|\r\nb", |e| drop(e.delete(Motion::Right)), "a|b");
    check("foo ba|r b|", |e| drop(e.delete(Motion::WordLeft)), "foo |r |");
    check("on|e t|wo", |e| drop(e.delete(Motion::LineStart)), "|wo");
    check("[ab|c", |e| drop(e.delete(Motion::Left)), "|c");
}

#[test]
fn new_lines_keep_indentation_and_line_endings() {
    check("  foo|bar", |e| drop(e.new_line()), "  foo\n  |bar");
    check("a\r\n\tb|", |e| drop(e.new_line()), "a\r\n\tb\r\n\t|");
    check("\n  foo|", |e| drop(e.new_line()), "\n  foo\n  |");
}

#[test]
fn indenting() {
    check("ab|c", |e| drop(e.indent()), "ab  |c");
    check("[a\n\nb\n|c", |e| drop(e.indent()), "    [a\n\n    b\n|c");
    check("    a|\n", |e| drop(e.outdent()), "a|\n");
    check("[\ta\n  b|", |e| drop(e.outdent()), "[a\nb|");
}

#[test]
fn copying_without_a_selection_takes_the_line() {
    assert_eq!(editor("one\ntw|o\n").copy(), "two\n");
    assert_eq!(editor("[one| [two|").copy(), "one\ntwo");
    check("one\ntw|o\nx", |e| assert_eq!(e.cut().0, "two\n"), "one\n|x");
}

#[test]
fn selecting_matches() {
    let mut e = editor("fo|o bar foo foo");
    e.select_next_match();
    assert_eq!(marked(&e), "[foo| bar foo foo");
    e.select_next_match();
    e.select_next_match();
    e.select_next_match(); // Nothing left to add.
    e.insert("x");
    assert_eq!(marked(&e), "x| bar x| x|");
}

#[test]
fn undo_restores_text_and_returns_to_the_place() {
    let mut e = editor("a|\nb|");
    e.insert("1");
    e.insert("2");
    e.go(Motion::DocumentStart, false);
    e.undo();
    e.undo();
    assert_eq!(marked(&e), "a|\nb|");
    e.redo();
    assert_eq!(e.buffer().text(), "a1\nb1");
}

#[test]
fn cursors_follow_edits_by_others() {
    let mut e = editor("hello [world|!");
    let edits = vec![Edit::insert(0, ">> "), Edit::new(6..11, "WORLD")];
    e.apply(Author::Formatter, edits).unwrap();
    assert_eq!(e.buffer().text(), ">> hello WORLD!");
    assert_eq!(e.newest().head, 14);
}

#[test]
fn cursors_that_meet_become_one() {
    let mut e = editor("a|b|c");
    e.go(Motion::LineEnd, false);
    assert_eq!(marked(&e), "abc|");
    check("one\ntw|o\nthree", |e| e.add_cursor(Motion::Up(1)), "on|e\ntw|o\nthree");
}

/// Random commands must keep selections valid, and undoing everything must restore the text.
#[test]
fn random_commands_keep_the_editor_consistent() {
    let motions = [
        Motion::Left,
        Motion::Right,
        Motion::WordLeft,
        Motion::WordRight,
        Motion::Up(1),
        Motion::Down(2),
        Motion::LineStart,
        Motion::LineEnd,
        Motion::DocumentStart,
    ];
    for seed in 1..=200u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut below = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let original = "fn main() {\r\n\tlet é = \"👨‍👩‍👧\";\r\n}\r\n\r\nlast";
        let mut e = Editor::new(Buffer::new(original));
        let mut mirror = original.to_owned();
        for _ in 0..100 {
            let motion = motions[below(motions.len())];
            let changes = match below(24) {
                0..=3 => {
                    e.go(motion, below(2) == 0);
                    vec![]
                }
                4 => {
                    e.add_cursor(if below(2) == 0 { Motion::Up(1) } else { Motion::Down(1) });
                    vec![]
                }
                5 => {
                    e.select_next_match();
                    vec![]
                }
                6 | 7 => e.insert(["x", "é", "👍🏽"][below(3)]),
                8 => e.delete(motion),
                9 => e.new_line(),
                10 => e.indent(),
                11 => e.outdent(),
                12 => e.cut().1,
                13 => e.move_lines([Side::Above, Side::Below][below(2)]),
                14 => e.copy_lines([Side::Above, Side::Below][below(2)]),
                15 => e.delete_lines(),
                16 => e.join_lines(),
                17 => e.insert_line([Side::Above, Side::Below][below(2)]),
                18 => {
                    e.transform(|t| if t == t.to_uppercase() { t.to_lowercase() } else { t.to_uppercase() })
                }
                19 => e.toggle_line_comment([RUST, HTML][below(2)]),
                20 => e.toggle_block_comment(RUST),
                21 => e.duplicate_selection(),
                22 => {
                    match below(6) {
                        0 => e.expand_selection(),
                        1 => e.shrink_selection(),
                        2 => e.go_to_bracket(),
                        3 => e.select_lines(),
                        4 => e.split_into_lines(),
                        _ => e.select_all_matches(),
                    }
                    vec![]
                }
                _ => e.undo(),
            };
            for c in changes.iter().rev() {
                mirror.replace_range(c.range.clone(), &c.text);
            }
            let text = e.buffer().text();
            assert_eq!(text, mirror);
            assert!(!e.selections().is_empty());
            for s in e.selections() {
                assert!(text.is_char_boundary(s.head) && text.is_char_boundary(s.anchor), "seed {seed}");
            }
            assert!(e.selections().windows(2).all(|w| w[0].range().end <= w[1].range().start));
        }
        while !e.undo().is_empty() {}
        assert_eq!(e.buffer().text(), original, "seed {seed}");
    }
}

const RUST: Comments = Comments { line: Some("//"), block: Some(("/*", "*/")) };
const HTML: Comments = Comments { line: None, block: Some(("<!--", "-->")) };

fn edits<T>(f: impl Fn(&mut Editor) -> T) -> impl Fn(&mut Editor) {
    move |e| drop(f(e))
}

#[test]
fn moving_and_copying_lines() {
    let up = || edits(|e| e.move_lines(Side::Above));
    let down = || edits(|e| e.move_lines(Side::Below));
    check("a\nb|b\nc", up(), "b|b\na\nc");
    check("a\n[b\nc|]d".replace("|]", "|").as_str(), up(), "[b\nc|d\na");
    check("a|\nb", down(), "b\na|");
    check("[a\n|b", down(), "b\n[a|");
    check("a|\r\nb\r\n", down(), "b\r\na|\r\n");
    check("|a\nb", up(), "|a\nb");
    check("a|\nb\nc|\nd", down(), "b\na|\nd\nc|");
    check("a|\nb", edits(|e| e.copy_lines(Side::Below)), "a\na|\nb");
    check("a|\nb|", edits(|e| e.copy_lines(Side::Above)), "a|\nb|\na\nb");
}

#[test]
fn deleting_joining_and_opening_lines() {
    check("a\nb|b\nc", edits(Editor::delete_lines), "a\n|c");
    check("a\nb|", edits(Editor::delete_lines), "a|");
    check("only|", edits(Editor::delete_lines), "|");
    check("a|  \n   b\nc", edits(Editor::join_lines), "a| b\nc");
    check("[a\nb\nc|", edits(Editor::join_lines), "[a b c|");
    check("  a|b\nc", edits(|e| e.insert_line(Side::Below)), "  ab\n  |\nc");
    check("  a|b\nc", edits(|e| e.insert_line(Side::Above)), "  |\n  ab\nc");
    check("a  |\nb\t\n c", edits(Editor::trim_trailing_whitespace), "a|\nb\n c");
}

#[test]
fn comments_toggle_both_ways() {
    let line = |c| edits(move |e| e.toggle_line_comment(c));
    check("[  a\n\n    b|", line(RUST), "[  // a\n\n  //   b|");
    check("[  // a\n\n  //   b|", line(RUST), "[  a\n\n    b|");
    check("[// a\nb|", line(RUST), "// [// a\n// b|");
    check("  a|b", line(HTML), "  <!-- a|b -->");
    check("  <!-- a|b -->", line(HTML), "  a|b");
    check("a|b", line(Comments::default()), "a|b");
    check("x [a|", edits(|e| e.toggle_block_comment(RUST)), "x /* [a */|");
    check("x [/* a */|", edits(|e| e.toggle_block_comment(RUST)), "x [a|");
}

#[test]
fn case_duplicates_and_selection_commands() {
    check("foo b|ar", edits(|e| e.transform(|t| t.to_uppercase())), "foo B|AR");
    check("[straße|", edits(|e| e.transform(|t| t.to_uppercase())), "[STRASSE|");
    check("[ab|c", edits(Editor::duplicate_selection), "ab[ab|c");
    check("a|b", edits(Editor::duplicate_selection), "ab\na|b");
    check("a|b\ncd\ne", Editor::select_lines, "[ab\n|cd\ne");
    check("[a\nbc\nd|", Editor::split_into_lines, "a|\nbc|\nd|");
    check("foo| food foo", Editor::select_all_matches, "[foo| food [foo|");
    check("[foo| food foo", Editor::select_all_matches, "[foo| [foo|d [foo|");
    check("ab\ncd", |e| e.go_to_line(1, 1), "ab\nc|d");
    check("ab\ncd", |e| e.go_to_line(99, 99), "ab\ncd|");
}

#[test]
fn brackets_and_growing_selections() {
    check("f|(a, (b), {c})", Editor::go_to_bracket, "f(a, (b), {c}|)");
    check("f(a, (b), {c})|", Editor::go_to_bracket, "f|(a, (b), {c})");
    check("f|oo(", Editor::go_to_bracket, "f|oo(");
    let mut e = editor("x\n  f(a, b|c)\n");
    let mut seen = vec![];
    for _ in 0..6 {
        e.expand_selection();
        seen.push(e.copy());
    }
    let whole = "x\n  f(a, bc)\n";
    assert_eq!(seen, ["bc", "a, bc", "(a, bc)", "f(a, bc)", "  f(a, bc)", whole]);
    for _ in 0..6 {
        e.shrink_selection();
    }
    assert_eq!(marked(&e), "x\n  f(a, b|c)\n");
}

#[test]
fn searching_and_replacing() {
    let text = Buffer::new("Foo foo_bar foo+\nfoo").snapshot();
    let find = |wanted: &str, case, word, regex| {
        let query = Query::new(wanted, SearchOptions { case, word, regex }).unwrap().unwrap();
        query.find_all(&text, 100).iter().map(|r| r.start).collect::<Vec<_>>()
    };
    assert_eq!(find("foo", false, false, false), [0, 4, 12, 17]);
    assert_eq!(find("foo", true, false, false), [4, 12, 17]);
    assert_eq!(find("foo", true, true, false), [12, 17]);
    assert_eq!(find("o+", true, false, false), [14]);
    assert_eq!(find("foo+", true, true, false), [12]);
    assert_eq!(find("^fo*$", true, false, true), [17]);
    assert!(Query::new("(", SearchOptions { regex: true, ..Default::default() }).is_err());
    assert!(Query::new("", SearchOptions::default()).unwrap().is_none());

    let mut e = editor("|a=1\nb=2");
    let options = SearchOptions { regex: true, ..Default::default() };
    let query = Query::new(r"^(\w)=(\d)", options).unwrap().unwrap();
    let matches = query.find_all(&e.snapshot(), 100);
    e.replace_matches(&query, &matches, "$2=$1");
    assert_eq!(e.buffer().text(), "1=a\n2=b");
    e.undo();
    assert_eq!(e.buffer().text(), "a=1\nb=2", "replacing everything is one step");
}

/// Types letters one by one, with pairs and indentation as in a file of code.
fn typed(keys: &'static str) -> impl Fn(&mut Editor) {
    move |e| {
        e.typing = Typing { close_pairs: true, indent_more: true, quotes: "\"'", colon_opens: true };
        for key in keys.chars() {
            match key {
                '\n' => drop(e.new_line()),
                '<' => drop(e.backspace()),
                key => drop(e.type_text(&key.to_string())),
            }
        }
    }
}

#[test]
fn brackets_and_quotes_come_in_pairs() {
    check("|", typed("f(a[1"), "f(a[1|])");
    check("|", typed("f(a[1])"), "f(a[1])|");
    check("|", typed("f(<"), "f|");
    check("|", typed("x = \"a\""), "x = \"a\"|");
    // Not where they would be in the way.
    check("|word", typed("("), "(|word");
    check("|", typed("don't"), "don't|");
    check("a|)", typed(")"), "a)|)");
    check("(|)", typed("<"), "|)");
    // Around what is selected, and with several cursors.
    check("[ab| c", typed("("), "([ab|) c");
    check("|ab] c", typed("\""), "\"|ab]\" c");
    check("[a| [b|", typed("("), "([a|) ([b|)");
    check("|\n|", typed("(x)"), "(x)|\n(x)|");
    check("|", |e| drop(e.type_text("(")), "(|");
    let mut e = editor("a|");
    typed("(b")(&mut e);
    e.undo();
    e.undo();
    assert_eq!(e.buffer().text(), "a");
}

#[test]
fn new_lines_after_brackets_go_deeper() {
    check("  f(|)", typed("\nx"), "  f(\n      x|\n  )");
    check("if a {|", typed("\n"), "if a {\n    |");
    check("def f():|", typed("\n"), "def f():\n    |");
    check("  a|", typed("\n"), "  a\n  |");
    check("a {|", edits(Editor::new_line), "a {\n|");
    check("a {|}\r\n", |e| (e.uses_tabs = true, typed("\n")(e)).1, "a {\r\n\t|\r\n}\r\n");
}

#[test]
fn tabs_or_spaces() {
    let of = |text: &str| Indentation::of(&Buffer::new(text).snapshot());
    assert_eq!(of("a\n\tb\n\n\t\tc"), Some(Indentation::Tabs));
    assert_eq!(of("a\n  b\n    c\n  d\n"), Some(Indentation::Spaces(2)));
    assert_eq!(of("/*\n * x\n */\na\n    b\n\n    c\nd"), Some(Indentation::Spaces(4)));
    assert_eq!(of("a\nb\n"), None);
    check("|a", |e| (e.uses_tabs = true, drop(e.indent())).1, "\t|a");
    check("[a\nb|", |e| (e.uses_tabs = true, drop(e.indent())).1, "\t[a\n\tb|");
    check("\ta\n      b|", edits(|e| e.convert_indentation(false)), "    a\n      b|");
    check("\ta\n      b|", edits(|e| e.convert_indentation(true)), "\ta\n\t  b|");
}

#[test]
fn sorting_and_cleaning_up() {
    check("b|\nC\na\n", edits(|e| e.sort_lines(false)), "|a\nb\nC\n");
    check("x\n[b\na\nc|\nd", edits(|e| e.sort_lines(true)), "x\n[c\nb\na|\nd");
    check("a\nb\na\nb\nc|", edits(Editor::remove_duplicate_lines), "|a\nb\nc");
    check("[a\na|\nx\n[b\nb|\ny", edits(Editor::remove_duplicate_lines), "[a|\nx\n[b|\ny");
    check("the o|ld man's", edits(|e| e.transform(title_case)), "the O|ld man's");
    assert_eq!(title_case("the OLD man's-hat"), "The Old Man's-Hat");
    check("a|\nb\n", edits(Editor::switch_line_breaks), "a|\r\nb\r\n");
    check("a\r\nb|\r\n", edits(Editor::switch_line_breaks), "a\nb|\n");
    check("a  \nb|", edits(|e| e.tidy(true, true)), "a\nb|\n");
    check("a\n  |", edits(|e| e.tidy(true, true)), "a\n|");
    check("|a \n", edits(|e| e.tidy(false, true)), "|a \n");
    check("|", edits(|e| e.tidy(true, true)), "|");
}

#[test]
fn the_partner_of_a_bracket() {
    assert_eq!(editor("f|(a{1})").bracket_pair(), Some((1, 6)));
    assert_eq!(editor("f(a{1}|)").bracket_pair(), Some((6, 1)));
    assert_eq!(editor("f(a|{1)").bracket_pair(), None);
    assert_eq!(editor("[(|)").bracket_pair(), None, "something is selected");
}

#[test]
fn a_copy_that_was_changed_takes_the_place_of_the_text() {
    let mut e = editor("a a| a");
    let before = e.clone();
    let mut after = before.clone();
    let changes = after.apply(Author::User, vec![Edit::new(0..1, "long"), Edit::new(4..5, "end")]).unwrap();
    // A cursor that moved meanwhile stays where it is in the text.
    e.select(vec![Selection::cursor(4)]);
    assert!(e.take_over(&before, after.clone(), &changes).is_ok());
    assert_eq!((e.buffer().text().as_str(), e.newest().head), ("long a end", 7));
    // What was typed since then is not thrown away.
    e.insert("x");
    let text = e.buffer().text();
    assert!(e.take_over(&before, after, &changes).is_err());
    assert_eq!(e.buffer().text(), text);
    e.undo();
    e.undo();
    assert_eq!(e.buffer().text(), "a a a");
}

#[test]
fn spaces_at_the_ends_of_lines_are_found_everywhere() {
    // Long enough to be in many pieces.
    let line = "  word \t é  \r\n\t\nend\n   ";
    let mut e = Editor::new(Buffer::new(&line.repeat(500)));
    e.trim_trailing_whitespace();
    let clean = "  word \t é\r\n\nend\n";
    assert_eq!(e.buffer().text(), clean.to_owned() + &clean.replacen("  ", "     ", 1).repeat(499));
}
