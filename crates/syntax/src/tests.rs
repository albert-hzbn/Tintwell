//! Colors stay right while a text is changed.

use super::*;
use text::{Author, Buffer, Edit};

/// Parses until nothing is left to do, and says how many jobs that took.
fn finish(h: &mut Highlighter) -> usize {
    let mut jobs = 0;
    while let Some(job) = h.next_job() {
        h.accept(job.run());
        jobs += 1;
        assert!(jobs < 10_000, "no progress");
    }
    jobs
}

fn highlight(language: &'static str, text: &str) -> Highlighter {
    let text = Buffer::new(text).snapshot();
    let mut h = Highlighter::new(language, text.clone());
    h.show(0..text.rope().len_lines());
    finish(&mut h);
    h
}

fn kind_of(h: &Highlighter, wanted: &str) -> Kind {
    let text = h.text.text();
    let at = text.find(wanted).unwrap_or_else(|| panic!("no {wanted}"));
    let line = h.text.rope().byte_to_line(at);
    let column = at - h.text.rope().line_to_byte(line);
    h.line(line).iter().find(|(end, _)| *end > column).map_or(Kind::Plain, |(_, kind)| *kind)
}

/// A language, a text in it, and what some pieces of that text are.
type Case = (&'static str, &'static str, &'static [(&'static str, Kind)]);

#[test]
fn common_languages() {
    use Kind::*;
    let cases: &[Case] = &[
        (
            "rust",
            "/// Doc\npub fn go(x: u8) -> Vec<u8> {\n    if x == 1 { say!(\"a\\n\") }\n}\n",
            &[
                ("Doc", Comment),
                ("pub", Storage),
                ("go", Function),
                ("Vec", Type),
                ("if", Keyword),
                ("1", Number),
                ("say", Function),
                ("a\\n", String),
                ("\\n", Escape),
                ("==", Plain),
            ],
        ),
        (
            "python",
            "class A(B):\n    def f(self):\n        return f'a{b}' and None # c\n",
            &[
                ("class", Storage),
                ("A(", Type),
                ("f(", Function),
                ("return", Keyword),
                ("a{", String),
                ("b}", Plain),
                ("and", Keyword),
                ("None", Storage),
                ("# c", Comment),
            ],
        ),
        (
            "typescriptreact",
            "const a: Foo = (x) => <b id=\"i\">{x}</b>;\n",
            &[("const", Storage), ("Foo", Type), ("b id", Tag), ("id", Attribute), ("\"i\"", String)],
        ),
        (
            "javascript",
            "let x = /re/;\nwhile (y) z(1);",
            &[("/re/", Regex), ("while", Keyword), ("z", Function)],
        ),
        ("json", "{\"key\": [\"value\", 12, true]}", &[("key", Variable), ("value", String), ("12", Number)]),
        ("html", "<p class=\"a\">x</p><script>if (a) {}</script>", &[("p class", Tag), ("if", Keyword)]),
        ("css", ".a { color: red; width: 1px }", &[(".a", Attribute), ("color", Variable), ("1px", Number)]),
        (
            "markdown",
            "# Title\n\n**b** `c`\n\n```rust\nfn x() {}\n```\n",
            &[("Title", Heading), ("**b", Bold), ("`c", String), ("fn", Storage)],
        ),
        ("diff", "-old\n+new\n", &[("-old", Deleted), ("+new", Inserted)]),
    ];
    for (language, text, expected) in cases {
        let h = highlight(language, text);
        for (piece, kind) in *expected {
            assert_eq!(kind_of(&h, piece), *kind, "{piece} in {language}");
        }
    }
}

/// Comparing with a new highlighter shows whether states were kept too long.
#[test]
fn edits_lead_to_the_same_colors_as_starting_over() {
    let source = include_str!("lib.rs").repeat(4);
    let mut buffer = Buffer::new(&source);
    let mut h = Highlighter::new("rust", buffer.snapshot());
    // A simple generator, so that failures can be repeated.
    let mut seed = 7usize;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % below
    };
    for round in 0..150 {
        let mut at = random(buffer.len());
        while !buffer.text().is_char_boundary(at) {
            at -= 1;
        }
        let mut end = (at + [0, 0, 1, 200][random(4)]).min(buffer.len());
        while !buffer.text().is_char_boundary(end) {
            end += 1;
        }
        let new = ["x", "\n", "/*", "*/", "\"", "", "// a\nb\n", "é"][random(8)];
        if at == end && new.is_empty() {
            continue;
        }
        let changes = buffer.edit(Author::User, vec![Edit::new(at..end, new)]).unwrap();
        h.edited(&changes, buffer.snapshot());
        let count = buffer.snapshot().rope().len_lines();
        // Usually where the edit was, sometimes elsewhere.
        let line = if random(3) == 0 { random(count) } else { buffer.snapshot().rope().byte_to_line(at) };
        let visible = line.saturating_sub(10)..(line + 20).min(count);
        h.show(visible.clone());
        let small = line.saturating_sub(random(90))..(line + 20 + random(200)).min(count);
        h.show_small(small.clone());
        // What is on screen comes first.
        while !h.missing(visible.clone()).is_empty() {
            let job = h.next_job().unwrap();
            h.accept(job.run());
        }
        finish(&mut h);
        let mut fresh = Highlighter::new("rust", buffer.snapshot());
        fresh.show(small.start.min(visible.start)..small.end.max(visible.end));
        finish(&mut fresh);
        for line in visible.chain(small) {
            assert_eq!(h.line(line), fresh.line(line), "round {round}, line {line}");
        }
    }
}

#[test]
fn colors_move_with_edits_until_they_are_parsed_again() {
    let mut buffer = Buffer::new("let a = 1;\n// note\nlet b = \"two\";\n");
    let mut h = Highlighter::new("rust", buffer.snapshot());
    h.show(0..4);
    finish(&mut h);
    let mut edit = |h: &mut Highlighter, edits: Vec<Edit>| {
        let changes = buffer.edit(Author::User, edits).unwrap();
        h.edited(&changes, buffer.snapshot());
    };
    edit(&mut h, vec![Edit::insert(17, "s!"), Edit::insert(0, "\n\n")]);
    assert_eq!(kind_of(&h, "let a"), Kind::Storage);
    assert_eq!(kind_of(&h, "!"), Kind::Comment, "typing in a comment");
    assert_eq!(kind_of(&h, "two"), Kind::String);
    // Joins the first two lines with text.
    edit(&mut h, vec![Edit::delete(0..2), Edit::delete(12..13)]);
    assert_eq!(kind_of(&h, "1"), Kind::Number);
    assert_eq!(kind_of(&h, "// nots!e"), Kind::Comment);
    assert_eq!(kind_of(&h, "\"two"), Kind::String);
}

#[test]
fn far_places_are_guessed_first() {
    let text = format!("/*\n{}*/\n{}", "in a comment\n".repeat(20_000), "let x = 1;\n".repeat(20_000));
    let text = Buffer::new(&text).snapshot();
    let mut h = Highlighter::new("rust", text);
    h.show(10_000..10_040);
    let job = h.next_job().unwrap();
    assert!(job.guess);
    assert!(h.accept(job.run()));
    assert_eq!(h.line(10_000).first().map(|l| l.1), Some(Kind::Plain), "the guess is wrong here");
    finish(&mut h);
    assert_eq!(h.line(10_000), [(12, Kind::Comment)]);
    h.show(39_000..39_040);
    finish(&mut h);
    assert_eq!(h.line(39_000)[0], (3, Kind::Storage));
}

#[test]
fn large_texts_and_unknown_languages_stay_plain() {
    let many = Buffer::new(&"\n".repeat(MAX_LINES + 1)).snapshot();
    let mut h = Highlighter::new("rust", many);
    h.show(0..10);
    assert!(h.next_job().is_none());
    assert!(highlight("no such language", "if x").line(0).is_empty());
    let long = format!("let x = {};\nlet y = 1;\n", "1+".repeat(MAX_LINE));
    let h = highlight("rust", &long);
    assert!(h.line(0).is_empty());
    assert_eq!(kind_of(&h, "let y"), Kind::Storage);
}

#[test]
fn the_screen_gets_its_colors_before_the_minimap() {
    let mut buffer = Buffer::new(&"let a = 1; // note\n".repeat(5_000));
    let mut h = Highlighter::new("rust", buffer.snapshot());
    h.show(1_000..1_040);
    h.show_small(900..1_200);
    finish(&mut h);
    let changes = buffer.edit(Author::User, vec![Edit::insert(1_020 * 19, "x")]).unwrap();
    h.edited(&changes, buffer.snapshot());
    let first = h.next_job().unwrap();
    assert!(first.from <= 1_020 && first.lines.end <= 1_100, "{:?}", first.lines);
    h.accept(first.run());
    let second = h.next_job().unwrap();
    assert!(second.lines.start >= 1_040 && second.lines.end >= 1_200, "{:?}", second.lines);
    h.accept(second.run());
    assert!(h.next_job().is_none());
}

#[test]
fn many_edits_at_once_move_colors_like_one_after_the_other() {
    let line = "let a = 1; // one\n";
    let mut buffer = Buffer::new(&line.repeat(3000));
    let mut many = Highlighter::new("rust", buffer.snapshot());
    many.show(1000..1040);
    finish(&mut many);
    let mut single = Highlighter::new("rust", buffer.snapshot());
    single.show(1000..1040);
    finish(&mut single);
    let edits: Vec<_> =
        (0..3000).step_by(7).map(|i| Edit::new(i * 18 + 4..i * 18 + 5, ["b\nc", "long"][i % 2])).collect();
    let mut other = buffer.clone();
    for edit in edits.iter().rev() {
        let changes = other.edit(Author::User, vec![edit.clone()]).unwrap();
        single.edited(&changes, other.snapshot());
    }
    let changes = buffer.edit(Author::User, edits).unwrap();
    many.edited(&changes, buffer.snapshot());
    assert_eq!(buffer.text(), other.text());
    assert_eq!((many.first, &many.lines), (single.first, &single.lines));
    assert!(many.first > 1000 && !many.lines.is_empty());
    many.show(1080..1120);
    finish(&mut many);
    let mut fresh = Highlighter::new("rust", buffer.snapshot());
    fresh.show(1080..1120);
    finish(&mut fresh);
    assert!((1080..1120).all(|line| many.line(line) == fresh.line(line)));
}

#[test]
fn a_minimap_over_folded_lines_does_not_ask_for_colors_forever() {
    let mut h = Highlighter::new("rust", Buffer::new(&"let a = 1;\n".repeat(20_000)).snapshot());
    h.show(9_000..9_040);
    h.show_small(0..20_000);
    for _ in 0..1_000 {
        let Some(job) = h.next_job() else { return };
        h.accept(job.run());
    }
    panic!("it goes on");
}
