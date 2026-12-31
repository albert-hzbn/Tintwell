//! Which lines differ between two texts, and both texts in one.

use std::{borrow::Cow, ops::Range};

use imara_diff::{Algorithm, Diff, InternedInput};
use text::{Edit, Snapshot};

/// Lines of the old text that others have replaced in the new one. One of both may be empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

impl Hunk {
    /// Whether it is at one of these lines of the new text. Lines that are gone are at those around their place.
    pub fn touches(&self, lines: &Range<usize>) -> bool {
        match self.new.is_empty() {
            true => self.new.start <= lines.end && lines.start <= self.new.start,
            false => self.new.start < lines.end && lines.start < self.new.end,
        }
    }
}

/// What a line in a text made of two is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Both,
    Old,
    New,
}

/// Two texts in one, where lines that are gone come right before those that took their place.
#[derive(Debug, PartialEq)]
pub struct Comparison {
    pub text: String,
    /// What each line is, and its number in the text it comes from, from 0.
    pub lines: Vec<(Side, usize)>,
}

/// How many lines there are, without the empty one after the last line break.
fn count(text: &Snapshot) -> usize {
    let rope = text.rope();
    let lines = rope.len_lines();
    if rope.line(lines - 1).len_bytes() == 0 { lines - 1 } else { lines }
}

/// The lines without their line breaks, whose kind Git may change by itself. A last line without any is another one.
fn lines(text: &Snapshot) -> impl Iterator<Item = Cow<'_, [u8]>> {
    text.rope().lines().take(count(text)).map(|line| {
        let content = Cow::<str>::from(line);
        let length = content.trim_end_matches(['\n', '\r']).len();
        let has_break = length < content.len();
        match content {
            Cow::Borrowed(content) if has_break => Cow::Borrowed(&content.as_bytes()[..length]),
            content => {
                let mut bytes = content.into_owned().into_bytes();
                bytes.truncate(length);
                if !has_break {
                    bytes.push(0);
                }
                Cow::Owned(bytes)
            }
        }
    })
}

/// Finds the lines that differ, from first to last.
pub fn compare(old: &Snapshot, new: &Snapshot) -> Vec<Hunk> {
    let mut input = InternedInput::default();
    input.update_before(lines(old));
    input.update_after(lines(new));
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    let range = |range: Range<u32>| range.start as usize..range.end as usize;
    diff.hunks().map(|hunk| Hunk { old: range(hunk.before), new: range(hunk.after) }).collect()
}

/// The part of a text with these lines, with the line breaks wanted.
fn part(text: &Snapshot, lines: &Range<usize>, line_break: &str) -> String {
    let rope = text.rope();
    let part = rope.byte_slice(rope.line_to_byte(lines.start)..rope.line_to_byte(lines.end)).to_string();
    let part = if part.contains('\r') { part.replace("\r\n", "\n") } else { part };
    if line_break == "\n" { part } else { part.replace('\n', line_break) }
}

/// The edits of the new text that bring the old lines back wherever something differs at `at`.
pub fn undoing(old: &Snapshot, new: &Snapshot, at: &Range<usize>, line_break: &str) -> Vec<Edit> {
    let rope = new.rope();
    let hunks = compare(old, new).into_iter().filter(|hunk| hunk.touches(at));
    let edit = |hunk: Hunk| {
        let place = rope.line_to_byte(hunk.new.start)..rope.line_to_byte(hunk.new.end);
        Edit::new(place, part(old, &hunk.old, line_break))
    };
    hunks.map(edit).collect()
}

/// Puts both texts together. None if they have the same lines.
pub fn together(old: &Snapshot, new: &Snapshot) -> Option<Comparison> {
    let hunks = compare(old, new);
    if hunks.is_empty() {
        return None;
    }
    let mut both = Comparison { text: String::new(), lines: vec![] };
    let mut add = |from: &Snapshot, side: Side, range: Range<usize>| {
        both.text += &part(from, &range, "\n");
        // Only the last line of a text can be without a line break.
        if !both.text.is_empty() && !both.text.ends_with('\n') {
            both.text.push('\n');
        }
        both.lines.extend(range.map(|line| (side, line)));
    };
    let mut at = 0;
    for hunk in hunks {
        add(new, Side::Both, at..hunk.new.start);
        add(old, Side::Old, hunk.old);
        at = hunk.new.end;
        add(new, Side::New, hunk.new);
    }
    add(new, Side::Both, at..count(new));
    Some(both)
}

#[cfg(test)]
mod tests {
    use super::*;
    use text::{Author, Buffer};

    fn text(text: &str) -> Snapshot {
        Buffer::new(text).snapshot()
    }

    fn found(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
        compare(&text(old), &text(new)).into_iter().map(|hunk| (hunk.old, hunk.new)).collect()
    }

    #[test]
    fn lines_that_differ_are_found() {
        assert_eq!(found("a\nb\nc\n", "a\nb\nc\n"), []);
        assert_eq!(found("a\nb\nc\n", "a\nx\nc\nd\n"), [(1..2, 1..2), (3..3, 3..4)]);
        assert_eq!(found("a\nb\nc\n", "b\nc\n"), [(0..1, 0..0)]);
        assert_eq!(found("", "a\n"), [(0..0, 0..1)]);
        assert_eq!(found("a", ""), [(0..1, 0..0)]);
        assert_eq!(found("a\r\nb\r\n", "a\nb\n"), [], "Git changes line breaks by itself");
        assert_eq!(found("a\nb", "a\nb\n"), [(1..2, 1..2)], "a missing one at the end counts");
    }

    #[test]
    fn both_texts_are_put_together() {
        let both = together(&text("a\nb\nc"), &text("a\nx\ny\nc\n")).unwrap();
        assert_eq!(both.text, "a\nb\nc\nx\ny\nc\n");
        use Side::*;
        assert_eq!(both.lines, [(Both, 0), (Old, 1), (Old, 2), (New, 1), (New, 2), (New, 3)]);
        assert_eq!(together(&text("a\n"), &text("a\n")), None);
        assert_eq!(together(&text(""), &text("a")).unwrap().lines, [(New, 0)]);
    }

    /// Texts of a few short lines, which are alike in many ways.
    fn random(seed: &mut u64) -> String {
        let mut next = |below: u64| {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (*seed >> 33) % below
        };
        let mut text: String =
            (0..next(9)).map(|_| ["a\n", "b\n", "\n", "ü\n", "a\r\n"][next(5) as usize]).collect();
        if next(3) == 0 {
            text += "end";
        }
        text
    }

    #[test]
    fn undoing_everything_brings_the_old_text_back() {
        let mut seed = 7;
        for _ in 0..3000 {
            let (old, new) = (random(&mut seed), random(&mut seed));
            let (before, mut buffer) = (text(&old), Buffer::new(&new));
            let edits = undoing(&before, &buffer.snapshot(), &(0..usize::MAX), "\n");
            buffer.edit(Author::User, edits).unwrap();
            assert_eq!(buffer.text().replace('\r', ""), old.replace('\r', ""), "{old:?} from {new:?}");
            let both = together(&before, &text(&new));
            if let Some(both) = both {
                assert_eq!(both.text.lines().count(), both.lines.len(), "{old:?} and {new:?}");
            }
        }
    }

    #[test]
    fn only_the_change_at_the_cursor_is_undone() {
        let (old, new) = (text("a\nb\nc\nd\n"), text("a\r\nx\r\nc\r\n"));
        let undone = |line: usize| {
            let mut buffer = Buffer::new(&new.text());
            let edits = undoing(&old, &new, &(line..line + 1), "\r\n");
            buffer.edit(Author::User, edits).unwrap();
            buffer.text()
        };
        assert_eq!(undone(0), new.text());
        assert_eq!(undone(1), "a\r\nb\r\nc\r\n");
        assert_eq!(undone(2), "a\r\nx\r\nc\r\nd\r\n", "the line before what is gone");
    }
}
