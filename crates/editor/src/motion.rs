//! Where cursors go: letters, words, lines and pages.

use std::ops::Range;

use text::Snapshot;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// Up or down by a number of lines.
    Up(usize),
    Down(usize),
    /// First the start of the text on the line, then the start of the line.
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

/// Bytes of a line, without its line break.
pub fn line_range(text: &Snapshot, line: usize) -> Range<usize> {
    let rope = text.rope();
    let start = rope.line_to_byte(line);
    let slice = rope.line(line);
    let mut end = slice.len_bytes();
    while end > 0 && matches!(slice.byte(end - 1), b'\n' | b'\r') {
        end -= 1;
    }
    start..start + end
}

pub(crate) fn line_of(text: &Snapshot, offset: usize) -> usize {
    text.rope().byte_to_line(offset)
}

pub(crate) fn slice(text: &Snapshot, range: Range<usize>) -> String {
    text.rope().byte_slice(range).to_string()
}

pub(crate) fn previous_grapheme(text: &Snapshot, offset: usize) -> usize {
    let line = line_of(text, offset);
    let range = line_range(text, line);
    if offset <= range.start {
        return if line == 0 { 0 } else { line_range(text, line - 1).end };
    }
    grapheme(text, range.start, offset, false)
}

pub(crate) fn next_grapheme(text: &Snapshot, offset: usize) -> usize {
    let line = line_of(text, offset);
    let range = line_range(text, line);
    if offset >= range.end {
        // Past the whole line break, even when it is two characters.
        return if line + 1 < text.rope().len_lines() {
            text.rope().line_to_byte(line + 1)
        } else {
            text.len()
        };
    }
    grapheme(text, offset, range.end, true)
}

/// The boundary nearest to one end of a range within a line. Only looks at nearby text, so that
/// very long lines stay fast.
fn grapheme(text: &Snapshot, start: usize, end: usize, forward: bool) -> usize {
    const WINDOW: usize = 256;
    let rope = text.rope();
    let boundary = |at: usize| rope.char_to_byte(rope.byte_to_char(at));
    if forward {
        let near = slice(text, start..if end - start > WINDOW { boundary(start + WINDOW) } else { end });
        let mut cursor = GraphemeCursor::new(0, near.len(), true);
        start + cursor.next_boundary(&near, 0).ok().flatten().unwrap_or(near.len())
    } else {
        let from = if end - start > WINDOW { boundary(end - WINDOW) } else { start };
        let near = slice(text, from..end);
        let mut cursor = GraphemeCursor::new(near.len(), near.len(), true);
        from + cursor.prev_boundary(&near, 0).ok().flatten().unwrap_or(0)
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Space,
    Word,
    Symbol,
}

fn kind(grapheme: &str) -> Kind {
    match grapheme.chars().next() {
        Some(c) if c.is_whitespace() => Kind::Space,
        Some(c) if c.is_alphanumeric() || c == '_' => Kind::Word,
        _ => Kind::Symbol,
    }
}

fn word_left(text: &Snapshot, offset: usize) -> usize {
    let start = line_range(text, line_of(text, offset)).start;
    if offset == start {
        return previous_grapheme(text, offset);
    }
    let before = slice(text, start..offset);
    let mut at = before.len();
    let mut current = Kind::Space;
    for (i, g) in before.grapheme_indices(true).rev() {
        if current != Kind::Space && kind(g) != current {
            break;
        }
        current = kind(g);
        at = i;
    }
    start + at
}

fn word_right(text: &Snapshot, offset: usize) -> usize {
    let end = line_range(text, line_of(text, offset)).end;
    if offset == end {
        return next_grapheme(text, offset);
    }
    let after = slice(text, offset..end);
    let mut current = Kind::Space;
    for (i, g) in after.grapheme_indices(true) {
        if current != Kind::Space && kind(g) != current {
            return offset + i;
        }
        current = kind(g);
    }
    end
}

/// The word, run of symbols or run of spaces at an offset.
pub(crate) fn word_at(text: &Snapshot, offset: usize) -> Range<usize> {
    let line = line_range(text, line_of(text, offset));
    let content = slice(text, line.clone());
    let at = offset.min(line.end) - line.start;
    let mut run = 0..0;
    let mut current = None;
    for (i, g) in content.grapheme_indices(true) {
        if current != Some(kind(g)) {
            // At the very end of a word, prefer that word over what follows.
            if i > at || i == at && current == Some(Kind::Word) {
                break;
            }
            run.start = i;
            current = Some(kind(g));
        }
        run.end = i + g.len();
    }
    line.start + run.start..line.start + run.end
}

/// The column in characters, with tabs counted at their width.
fn column(text: &Snapshot, offset: usize, tab_size: usize) -> usize {
    let start = line_range(text, line_of(text, offset)).start;
    slice(text, start..offset).graphemes(true).fold(0, |column, g| advance(column, g, tab_size))
}

fn advance(column: usize, grapheme: &str, tab_size: usize) -> usize {
    if grapheme == "\t" { column + tab_size - column % tab_size } else { column + 1 }
}

fn at_column(text: &Snapshot, line: usize, goal: usize, tab_size: usize) -> usize {
    let range = line_range(text, line);
    let mut column = 0;
    for (i, g) in slice(text, range.clone()).grapheme_indices(true) {
        column = advance(column, g, tab_size);
        if column > goal {
            return range.start + i;
        }
    }
    range.end
}

/// Moves an offset. `goal` is the column that vertical movement tries to keep.
/// Where a cursor goes from an offset, and the column that moving up and down tries to keep.
pub fn apply(
    text: &Snapshot,
    offset: usize,
    motion: Motion,
    goal: Option<usize>,
    tab_size: usize,
) -> (usize, Option<usize>) {
    let line = line_of(text, offset);
    let vertical = |target: usize| {
        let goal = goal.unwrap_or_else(|| column(text, offset, tab_size));
        (at_column(text, target, goal, tab_size), Some(goal))
    };
    let target = match motion {
        Motion::Left => previous_grapheme(text, offset),
        Motion::Right => next_grapheme(text, offset),
        Motion::WordLeft => word_left(text, offset),
        Motion::WordRight => word_right(text, offset),
        Motion::Up(_) if line == 0 => 0,
        Motion::Up(n) => return vertical(line.saturating_sub(n)),
        Motion::Down(_) if line + 1 == text.rope().len_lines() => text.len(),
        Motion::Down(n) => return vertical((line + n).min(text.rope().len_lines() - 1)),
        Motion::LineStart => {
            let range = line_range(text, line);
            let indent = range.start + indent(&slice(text, range.clone())).len();
            if offset == indent { range.start } else { indent }
        }
        Motion::LineEnd => line_range(text, line).end,
        Motion::DocumentStart => 0,
        Motion::DocumentEnd => text.len(),
    };
    (target, None)
}

pub(crate) fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}
