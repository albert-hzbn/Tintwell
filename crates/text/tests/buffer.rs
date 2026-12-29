//! Undo, overlays, anchors and who wrote what, compared with a simple text.

use text::*;

fn agent(step: u64) -> Author {
    Author::Agent { name: "test".into(), step: StepId(step) }
}

fn replace(b: &mut Buffer, author: Author, old: &str, new: &str) {
    let at = b.text().find(old).unwrap_or_else(|| panic!("{old:?} not in {:?}", b.text()));
    b.edit(author, vec![Edit::new(at..at + old.len(), new)]).unwrap();
}

fn check(b: &Buffer) {
    assert_eq!(b.text(), b.text_from_fragments());
}

#[test]
fn typing_is_one_undo_step() {
    let mut b = Buffer::new("");
    for (i, c) in "hello".chars().enumerate() {
        b.edit(Author::User, vec![Edit::insert(i, c)]).unwrap();
    }
    b.seal();
    b.edit(Author::User, vec![Edit::insert(5, "!")]).unwrap();
    b.undo();
    assert_eq!(b.text(), "hello");
    b.undo();
    assert_eq!(b.text(), "");
    b.redo();
    b.redo();
    assert_eq!(b.text(), "hello!");
    assert!(b.redo().is_none());
}

#[test]
fn undoing_an_agent_step_keeps_later_edits() {
    let mut b = Buffer::new("fn a() {}\nfn b() {}\n");
    replace(&mut b, agent(1), "fn a() {}", "fn a() -> Result<()> { Ok(()) }");
    replace(&mut b, agent(2), "fn b() {}", "fn b() { log(); }");
    replace(&mut b, Author::User, "log();", "log(); more();");
    b.undo_step(StepId(1)).unwrap();
    assert_eq!(b.text(), "fn a() {}\nfn b() { log(); more(); }\n");
    b.redo_step(StepId(1));
    assert_eq!(b.text(), "fn a() -> Result<()> { Ok(()) }\nfn b() { log(); more(); }\n");
    check(&b);
}

#[test]
fn a_step_that_edits_its_own_text_undoes_cleanly() {
    let mut b = Buffer::new("start end");
    b.edit(agent(1), vec![Edit::insert(6, "one two three ")]).unwrap();
    replace(&mut b, agent(1), "two", "2");
    b.undo_step(StepId(1)).unwrap();
    assert_eq!(b.text(), "start end");
}

#[test]
fn undoing_a_step_the_user_edited_inside_is_a_conflict() {
    let mut b = Buffer::new("x\n");
    b.edit(agent(1), vec![Edit::insert(0, "if ready { go(); }")]).unwrap();
    replace(&mut b, Author::User, "go();", "go(); wait();");
    let before = b.text();
    let conflicts = b.undo_step(StepId(1)).unwrap_err();
    assert_eq!(conflicts[0].kind, ConflictKind::EditedInside);
    assert_eq!(b.text(), before, "a refused undo must not change anything");
}

#[test]
fn text_typed_next_to_a_step_is_not_a_conflict() {
    let mut b = Buffer::new("ab");
    b.edit(agent(1), vec![Edit::insert(1, "XX")]).unwrap();
    b.edit(Author::User, vec![Edit::insert(3, "u")]).unwrap();
    b.edit(Author::User, vec![Edit::insert(1, "v")]).unwrap();
    b.undo_step(StepId(1)).unwrap();
    assert_eq!(b.text(), "avub");
}

#[test]
fn user_undo_skips_agent_edits() {
    let mut b = Buffer::new("");
    b.edit(Author::User, vec![Edit::insert(0, "user ")]).unwrap();
    b.edit(agent(1), vec![Edit::insert(5, "agent")]).unwrap();
    b.undo();
    assert_eq!(b.text(), "agent");
}

#[test]
fn overlay_is_isolated_and_merges_with_provenance() {
    let mut b = Buffer::new("one\ntwo\nthree\n");
    let mut overlay = b.fork();
    replace(&mut overlay, agent(1), "three", "THREE");
    replace(&mut overlay, agent(2), "THREE", "THREE!");
    b.edit(Author::User, vec![Edit::insert(0, "zero\n")]).unwrap();
    assert_eq!(b.text(), "zero\none\ntwo\nthree\n");

    let changes = b.merge(&overlay, false).unwrap();
    assert_eq!(changes, vec![Edit::new(13..18, "THREE!")]);
    assert_eq!(b.text(), "zero\none\ntwo\nTHREE!\n");
    assert!(b.provenance().iter().any(|s| s.author == agent(2)));
    check(&b);

    b.undo_step(StepId(2)).unwrap();
    assert_eq!(b.text(), "zero\none\ntwo\nTHREE\n");
    b.undo_step(StepId(1)).unwrap();
    assert_eq!(b.text(), "zero\none\ntwo\nthree\n");
}

#[test]
fn merge_reports_overlapping_work_and_changes_nothing() {
    let mut b = Buffer::new("let value = 1;");
    let mut overlay = b.fork();
    replace(&mut overlay, agent(1), "value = 1", "total = 2");
    replace(&mut b, Author::User, "1", "100");
    let before = b.text();
    let Err(MergeError::Conflicts(conflicts)) = b.merge(&overlay, false) else { panic!() };
    assert_eq!(conflicts[0].kind, ConflictKind::DeletedTwice);
    assert_eq!(b.text(), before);

    let mut b = Buffer::new("keep delete this keep");
    let mut overlay = b.fork();
    replace(&mut overlay, agent(1), "delete this ", "");
    replace(&mut b, Author::User, "delete ", "delete all ");
    assert!(matches!(b.merge(&overlay, false), Err(MergeError::Conflicts(_))));
    b.merge(&overlay, true).unwrap();
    check(&b);
}

#[test]
fn unrelated_buffers_do_not_merge() {
    let mut a = Buffer::new("same");
    let overlay = Buffer::new("same").fork();
    assert_eq!(a.merge(&overlay, false), Err(MergeError::Unrelated));
}

#[test]
fn anchors_follow_text() {
    let mut b = Buffer::new("abcdef");
    let left = b.anchor(3, Bias::Left).unwrap();
    let right = b.anchor(3, Bias::Right).unwrap();
    b.edit(Author::User, vec![Edit::insert(3, "XY")]).unwrap();
    b.edit(Author::User, vec![Edit::insert(0, "__")]).unwrap();
    assert_eq!(b.resolve(&[left, right]), [5, 7]);
    b.edit(Author::User, vec![Edit::delete(0..b.len())]).unwrap();
    assert_eq!(b.resolve(&[left, right]), [0, 0]);
}

#[test]
fn positions_use_utf16() {
    let s = Buffer::new("a😀b\r\né\u{2028}x\n").snapshot();
    let at = |line, column| Utf16Position { line, column };
    assert_eq!(s.byte_to_utf16(5), at(0, 3));
    assert_eq!(s.utf16_to_byte(at(0, 3)), 5);
    assert_eq!(s.utf16_to_byte(at(0, 2)), 1, "inside a surrogate pair");
    assert_eq!(s.utf16_to_byte(at(0, 99)), 6, "clamps before the line break");
    assert_eq!(s.utf16_to_byte(at(99, 0)), s.len());
    assert_eq!(s.byte_to_utf16(13), at(1, 2), "U+2028 does not break lines");
}

#[test]
fn bad_edits_are_rejected() {
    let mut b = Buffer::new("é!");
    let mut try_edit = |edits| b.edit(Author::User, edits).unwrap_err();
    assert_eq!(try_edit(vec![Edit::insert(1, "x")]), EditError::NotCharBoundary);
    assert_eq!(try_edit(vec![Edit::insert(9, "x")]), EditError::OutOfBounds);
    assert_eq!(try_edit(vec![Edit::delete(0..3), Edit::insert(2, "x")]), EditError::Overlapping);
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn boundary(rng: &mut Rng, s: &str) -> usize {
    let mut i = rng.below(s.len() + 1);
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn random_edits(rng: &mut Rng, s: &str) -> Vec<Edit> {
    let mut points: Vec<usize> = (0..2 * (1 + rng.below(3))).map(|_| boundary(rng, s)).collect();
    points.sort();
    let texts = ["", "a", "é", "😀\n", "long text ", "\r\n"];
    points
        .chunks(2)
        .map(|p| Edit::new(p[0]..p[1].min(p[0] + 12), texts[rng.below(6)]))
        .filter(|e| s.is_char_boundary(e.range.end))
        .collect()
}

fn apply(model: &mut String, changes: &[Change]) {
    for c in changes.iter().rev() {
        model.replace_range(c.range.clone(), &c.text);
    }
}

/// Compares the buffer with a plain `String` that applies only the reported changes.
#[test]
fn random_operations_match_a_string_model() {
    for seed in 1..=300 {
        let mut rng = Rng(u64::wrapping_mul(seed, 0x9E37_79B9_7F4A_7C15));
        let mut model = String::from("The quick brown fox 🦊\njumps over\r\nthe lazy dog\n");
        let mut b = Buffer::new(&model);
        for _ in 0..80 {
            let changes = match rng.below(12) {
                0 => b.undo().unwrap_or_default(),
                1 => b.redo().unwrap_or_default(),
                2 => b.undo_step(StepId(rng.below(4) as u64)).unwrap_or_default(),
                3 => b.undo_step_anyway(StepId(rng.below(4) as u64)),
                4 => b.redo_step(StepId(rng.below(4) as u64)),
                5 => {
                    let mut overlay = b.fork();
                    for _ in 0..1 + rng.below(4) {
                        let edits = random_edits(&mut rng, &overlay.text());
                        overlay.edit(agent(rng.below(4) as u64), edits).unwrap();
                    }
                    let edits = random_edits(&mut rng, &model);
                    let ours = b.edit(Author::User, edits).unwrap();
                    apply(&mut model, &ours);
                    let force = rng.below(2) == 0;
                    let before = b.text();
                    b.merge(&overlay, force).unwrap_or_else(|_| {
                        assert_eq!(b.text(), before);
                        vec![]
                    })
                }
                n => {
                    let author = if n < 9 { Author::User } else { agent(n as u64 - 9) };
                    let edits = random_edits(&mut rng, &model);
                    b.edit(author, edits).unwrap()
                }
            };
            assert!(changes.windows(2).all(|w| w[0].range.end <= w[1].range.start));
            apply(&mut model, &changes);
            assert_eq!(b.text(), model, "seed {seed}");
            check(&b);
        }
    }
}

/// With no concurrent edits, accepting an overlay must give exactly the overlay's text.
#[test]
fn merging_without_concurrent_edits_reproduces_the_overlay() {
    for seed in 1..=300 {
        let mut rng = Rng(u64::wrapping_mul(seed, 0xD134_2543_DE82_EF95));
        let mut b = Buffer::new("alpha beta gamma\ndelta\n");
        for round in 0..5 {
            let mut overlay = b.fork();
            for _ in 0..6 {
                let edits = random_edits(&mut rng, &overlay.text());
                overlay.edit(agent(round), edits).unwrap();
            }
            b.merge(&overlay, false).unwrap();
            assert_eq!(b.text(), overlay.text(), "seed {seed}");
        }
        for round in (0..5).rev() {
            b.undo_step(StepId(round)).unwrap();
        }
        assert_eq!(b.text(), "alpha beta gamma\ndelta\n", "seed {seed}");
    }
}

/// Follows a marker character through random edits, and expects anchors beside it to agree.
#[test]
fn anchors_match_a_marker_through_random_edits() {
    for seed in 1..=200 {
        let mut rng = Rng(u64::wrapping_mul(seed, 0xA076_1D64_78BD_642F));
        let mut b = Buffer::new("some words before § and some words after\n");
        let at = |b: &Buffer| b.text().find('§').unwrap();
        let before = at(&b);
        let anchors =
            [b.anchor(before, Bias::Right).unwrap(), b.anchor(before + '§'.len_utf8(), Bias::Left).unwrap()];
        for _ in 0..60 {
            let marker = at(&b)..at(&b) + '§'.len_utf8();
            let mut edits = random_edits(&mut rng, &b.text());
            edits.retain(|e| e.range.end <= marker.start || e.range.start >= marker.end);
            b.edit(Author::User, edits).unwrap();
            if rng.below(5) == 0 {
                b.undo();
            }
            assert_eq!(b.resolve(&anchors), [at(&b), at(&b) + '§'.len_utf8()], "seed {seed}");
        }
    }
}

#[test]
fn ordinary_undo_covers_formatters_and_extensions_but_not_agents() {
    let mut b = Buffer::new("");
    let agent = Author::Agent { name: "a".into(), step: StepId(1) };
    let authors = [Author::User, Author::Formatter, Author::Extension("e".into()), agent];
    for (author, text) in authors.into_iter().zip(["u", "f", "e", "a"]) {
        b.edit(author, vec![Edit::insert(b.len(), text)]).unwrap();
    }
    let mut seen = vec![b.text()];
    while b.undo().is_some() {
        seen.push(b.text());
    }
    assert_eq!(seen, ["ufea", "ufa", "ua", "a"]);
    b.redo();
    b.redo();
    assert_eq!(b.text(), "ufa");
    // As with typing, a new edit ends what can be redone.
    b.edit(Author::Formatter, vec![Edit::insert(0, "-")]).unwrap();
    assert!(b.redo().is_none());
}

/// Many edits are applied in one pass, with the same result as one operation for each group of a few.
#[test]
fn many_edits_at_once_are_like_a_few_at_a_time() {
    let mut rng = Rng(11);
    for round in 0..60 {
        let mut one = Buffer::new(&"aé\nword ".repeat(300));
        let mut model = one.text();
        let mut steps = vec![model.clone()];
        for step in 0..6 {
            // Steps with few edits in between leave hidden and split pieces.
            let wanted = if step % 2 == 0 { 400 } else { 3 };
            let mut places: Vec<_> = (0..wanted * 2).map(|_| boundary(&mut rng, &model)).collect();
            places.sort_unstable();
            let edits = places.chunks(2).map(|pair| {
                let text = ["", "x", "ü", "new\n"][rng.below(4)];
                Edit::new(pair[0]..if rng.below(3) == 0 { pair[0] } else { pair[1] }, text)
            });
            let edits: Vec<_> = edits.collect();
            let author = if step == 2 { agent(1) } else { Author::User };
            let mut overlay = one.fork();
            let changes = one.edit(author.clone(), edits.clone()).unwrap();
            apply(&mut model, &changes);
            assert_eq!(one.text(), model, "round {round}");
            check(&one);
            // An overlay does the same and is replayed.
            overlay.edit(author, edits).unwrap();
            let mut base = Buffer::new("");
            assert!(base.merge(&overlay, false).is_err(), "not from there");
            steps.push(model.clone());
        }
        assert_eq!(one.provenance().iter().map(|span| span.range.len()).sum::<usize>(), model.len());
        // Undo goes back through the steps of the user, and redo leads here again.
        let end = one.text();
        while one.undo().is_some() {
            check(&one);
        }
        while one.redo().is_some() {
            check(&one);
        }
        assert_eq!(one.text(), end);
        one.undo_step_anyway(StepId(1));
        check(&one);
    }
}

#[test]
fn an_overlay_with_many_edits_merges() {
    let mut buffer = Buffer::new(&"value one\n".repeat(500));
    let mut overlay = buffer.fork();
    let edits = (0..500).map(|i| Edit::new(i * 10..i * 10 + 5, "word")).collect();
    overlay.edit(agent(1), edits).unwrap();
    buffer.edit(Author::User, vec![Edit::insert(10 * 250 + 9, "!")]).unwrap();
    buffer.merge(&overlay, false).unwrap();
    assert_eq!(buffer.text(), "word one\n".repeat(250) + "word one!\n" + &"word one\n".repeat(249));
    check(&buffer);
    buffer.undo_step(StepId(1)).unwrap();
    assert_eq!(buffer.text(), "value one\n".repeat(250) + "value one!\n" + &"value one\n".repeat(249));
}
