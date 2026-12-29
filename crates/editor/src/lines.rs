//! Commands on whole lines, comments, letter case and brackets.

use std::ops::Range;

use text::{Change, Edit, Snapshot};

use crate::{
    Editor, Motion, Selection,
    motion::{indent, line_of, line_range, slice},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
}

/// How a language writes comments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Comments {
    pub line: Option<&'static str>,
    pub block: Option<(&'static str, &'static str)>,
}

/// The line break that a text uses, judged by its first line.
pub(crate) fn line_break(text: &Snapshot) -> &'static str {
    let first = text.rope().line(0);
    let length = first.len_bytes();
    if length > 1 && first.byte(length - 1) == b'\n' && first.byte(length - 2) == b'\r' {
        "\r\n"
    } else {
        "\n"
    }
}

/// How far to look for a matching bracket.
const BRACKET_LIMIT: usize = 1_000_000;

pub(crate) fn partner(bracket: char) -> Option<char> {
    Some(match bracket {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => return None,
    })
}

pub(crate) fn is_opening(c: char) -> bool {
    matches!(c, '(' | '[' | '{')
}

/// The offset of the bracket that closes the one opened just before `from`, at most `limit` letters away.
fn find_closing(text: &Snapshot, from: usize, open: char, limit: usize) -> Option<usize> {
    let close = partner(open)?;
    let rope = text.rope();
    let (mut at, mut depth) = (from, 0);
    for c in rope.chars_at(rope.byte_to_char(from)).take(limit) {
        if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                return Some(at);
            }
            depth -= 1;
        }
        at += c.len_utf8();
    }
    None
}

/// Looks backwards from `from` for an opening bracket that is not closed before it.
fn find_opening(text: &Snapshot, from: usize, wanted: Option<char>, limit: usize) -> Option<(usize, char)> {
    let rope = text.rope();
    let mut at = from;
    let mut depth = [0usize; 3];
    let kind = |c| match c {
        '(' | ')' => 0,
        '[' | ']' => 1,
        _ => 2,
    };
    for c in rope.chars_at(rope.byte_to_char(from)).reversed().take(limit) {
        at -= c.len_utf8();
        if partner(c).is_none() || wanted.is_some_and(|w| kind(w) != kind(c)) {
            continue;
        }
        if !is_opening(c) {
            depth[kind(c)] += 1;
        } else if depth[kind(c)] == 0 {
            return Some((at, c));
        } else {
            depth[kind(c)] -= 1;
        }
    }
    None
}

/// The bracket after or before a place, and the one that belongs to it.
fn bracket_pair(text: &Snapshot, at: usize, limit: usize) -> Option<(usize, usize)> {
    let rope = text.rope();
    let index = rope.byte_to_char(at);
    let after = rope.get_char(index).filter(|c| partner(*c).is_some()).map(|c| (at, c));
    let before = index.checked_sub(1).map(|i| rope.char(i)).filter(|c| partner(*c).is_some());
    let (start, bracket) = after.or(before.map(|c| (at - 1, c)))?;
    let other = match is_opening(bracket) {
        true => find_closing(text, start + 1, bracket, limit)?,
        false => find_opening(text, start, Some(bracket), limit)?.0,
    };
    Some((start, other))
}

impl Editor {
    /// Runs of neighbouring selected lines, first and last included.
    pub(crate) fn line_groups(&self) -> Vec<(usize, usize)> {
        let mut groups: Vec<(usize, usize)> = vec![];
        for line in self.selected_lines() {
            match groups.last_mut() {
                Some(group) if group.1 + 1 == line => group.1 = line,
                _ => groups.push((line, line)),
            }
        }
        groups
    }

    /// Edits, then moves each selection by what `shift` says for the group of lines it is in.
    fn edit_groups(
        &mut self,
        edits: Vec<Edit>,
        groups: &[(usize, usize)],
        shift: impl Fn(usize) -> isize,
    ) -> Vec<Change> {
        let text = self.snapshot();
        let moved = |s: &Selection| {
            let line = line_of(&text, s.range().start);
            let by = groups.iter().position(|g| g.0 <= line && line <= g.1).map_or(0, &shift);
            ((s.anchor as isize + by) as usize, (s.head as isize + by) as usize)
        };
        let moved: Vec<_> = self.selections_newest_last().iter().map(moved).collect();
        self.seal();
        let changes = self.edit(edits);
        let length = self.buffer().len();
        self.select(moved.into_iter().map(|(a, h)| Selection::new(a.min(length), h.min(length))).collect());
        changes
    }

    pub fn move_lines(&mut self, side: Side) -> Vec<Change> {
        let text = self.snapshot();
        let count = text.rope().len_lines();
        let mut groups = self.line_groups();
        groups.retain(|g| if side == Side::Above { g.0 > 0 } else { g.1 + 1 < count });
        let mut edits = vec![];
        let mut shifts = vec![];
        for &(first, last) in &groups {
            // Swap with the neighbouring line, keeping every line break where it is.
            let (start, end) = (line_range(&text, first).start, line_range(&text, last).end);
            if side == Side::Above {
                let other = line_range(&text, first - 1);
                let line_break = slice(&text, other.end..start);
                edits.push(Edit::insert(end, line_break + &slice(&text, other.clone())));
                edits.push(Edit::delete(other.start..start));
                shifts.push(-((start - other.start) as isize));
            } else {
                let other = line_range(&text, last + 1);
                let line_break = slice(&text, end..other.start);
                edits.push(Edit::insert(start, slice(&text, other.clone()) + &line_break));
                edits.push(Edit::delete(end..other.end));
                shifts.push((other.end - end) as isize);
            }
        }
        self.edit_groups(edits, &groups, |group| shifts[group])
    }

    /// Copies lines. The cursors end up in the copy above or below.
    pub fn copy_lines(&mut self, side: Side) -> Vec<Change> {
        let text = self.snapshot();
        let groups = self.line_groups();
        let copies: Vec<_> = groups
            .iter()
            .map(|&(first, last)| {
                let range = line_range(&text, first).start..line_range(&text, last).end;
                Edit::insert(range.end, format!("{}{}", line_break(&text), slice(&text, range.clone())))
            })
            .collect();
        let lengths: Vec<_> = copies.iter().map(|e| e.text.len() as isize).collect();
        let own = (side == Side::Below) as usize;
        self.edit_groups(copies, &groups, |group| lengths[..group + own].iter().sum())
    }

    pub fn delete_lines(&mut self) -> Vec<Change> {
        let text = self.snapshot();
        let count = text.rope().len_lines();
        let delete = |(first, last): (usize, usize)| {
            Edit::delete(if last + 1 < count {
                line_range(&text, first).start..line_range(&text, last + 1).start
            } else {
                // The last line has no line break of its own, so remove the one before.
                let start = if first > 0 { line_range(&text, first - 1).end } else { 0 };
                start..text.len()
            })
        };
        let edits = self.line_groups().into_iter().map(delete).collect();
        self.seal();
        self.change(edits)
    }

    /// Joins selected lines, or the current line with the next, with single spaces.
    pub fn join_lines(&mut self) -> Vec<Change> {
        let text = self.snapshot();
        let count = text.rope().len_lines();
        let mut edits = vec![];
        for (first, last) in self.line_groups() {
            for line in first..last.max(first + 1).min(count - 1) {
                let (this, next) = (line_range(&text, line), line_range(&text, line + 1));
                let before = slice(&text, this.clone());
                let after = slice(&text, next.clone());
                let start = this.start + before.trim_end().len();
                let end = next.start + indent(&after).len();
                let space = if start > this.start && end < next.end { " " } else { "" };
                edits.push(Edit::new(start..end, space));
            }
        }
        self.seal();
        self.change(edits)
    }

    /// Starts an empty line next to the current one, without splitting it.
    pub fn insert_line(&mut self, side: Side) -> Vec<Change> {
        let text = self.snapshot();
        let mut lines: Vec<_> = self.selections().iter().map(|s| line_of(&text, s.head)).collect();
        lines.dedup();
        let mut edits = vec![];
        let mut cursors = vec![];
        let mut shift = 0;
        for line in lines {
            let range = line_range(&text, line);
            let indentation = indent(&slice(&text, range.clone())).to_owned();
            let (at, new) = match side {
                Side::Above => (range.start, indentation.clone() + line_break(&text)),
                Side::Below => (range.end, line_break(&text).to_owned() + &indentation),
            };
            let before = if side == Side::Above { indentation.len() } else { new.len() };
            cursors.push(Selection::cursor(at + shift + before));
            shift += new.len();
            edits.push(Edit::insert(at, new));
        }
        self.seal();
        let changes = self.edit(edits);
        self.select(cursors);
        changes
    }

    /// Extends each selection to whole lines, and by one more line when repeated.
    pub fn select_lines(&mut self) {
        let text = self.snapshot();
        let count = text.rope().len_lines();
        self.map_selections(|s| {
            let last = line_of(&text, s.range().end);
            let end = if last + 1 < count { line_range(&text, last + 1).start } else { text.len() };
            Selection::new(line_range(&text, line_of(&text, s.range().start)).start, end)
        });
    }

    /// Puts a cursor at the end of every selected line.
    pub fn split_into_lines(&mut self) {
        let text = self.snapshot();
        let ends = self.selected_lines().into_iter().map(|l| Selection::cursor(line_range(&text, l).end));
        let ends = ends.collect();
        self.select(ends);
    }

    /// Indents every selected line, wherever the cursor is.
    pub fn indent_lines(&mut self) -> Vec<Change> {
        let text = self.snapshot();
        let starts = self.selected_lines().into_iter().map(|l| line_range(&text, l));
        let edits = starts.map(|r| Edit::insert(r.start, self.indent_unit())).collect();
        self.seal();
        self.change(edits)
    }

    pub(crate) fn trailing_whitespace(&self) -> Vec<Edit> {
        let text = self.snapshot();
        let mut edits = vec![];
        // Where the spaces started that are before `at`, while there is nothing else.
        let (mut at, mut spaces) = (0, None);
        for chunk in text.rope().chunks() {
            for byte in chunk.bytes() {
                match byte {
                    b' ' | b'\t' => _ = spaces.get_or_insert(at),
                    b'\n' | b'\r' => edits.extend(spaces.take().map(|start| Edit::delete(start..at))),
                    _ => spaces = None,
                }
                at += 1;
            }
        }
        edits.extend(spaces.map(|start| Edit::delete(start..at)));
        edits
    }

    pub fn trim_trailing_whitespace(&mut self) -> Vec<Change> {
        let edits = self.trailing_whitespace();
        self.seal();
        self.change(edits)
    }

    /// Rewrites each selection, or the word at the cursor, and keeps it selected.
    pub fn transform(&mut self, f: impl Fn(&str) -> String) -> Vec<Change> {
        let text = self.snapshot();
        let mut edits: Vec<Edit> = vec![];
        let mut selections = vec![];
        let mut shift = 0isize;
        for s in self.selections() {
            let range = if s.is_empty() { self.word_at(s.head) } else { s.range() };
            let new = f(&slice(&text, range.clone()));
            let start = (range.start as isize + shift) as usize;
            let keep = |at: usize| ((at as isize + shift) as usize).min(start + new.len());
            selections.push(match (s.is_empty(), s.head < s.anchor) {
                (true, _) => Selection::cursor(keep(s.head)),
                (_, false) => Selection::new(start, start + new.len()),
                (_, true) => Selection::new(start + new.len(), start),
            });
            if edits.last().is_none_or(|e| e.range.end <= range.start) {
                shift += new.len() as isize - range.len() as isize;
                edits.push(Edit::new(range, new));
            }
        }
        edits.retain(|e| slice(&text, e.range.clone()) != e.text);
        if edits.is_empty() {
            return vec![];
        }
        self.seal();
        let changes = self.edit(edits);
        let after = self.snapshot();
        let boundary = |at: usize| after.rope().char_to_byte(after.rope().byte_to_char(at));
        self.select(
            selections.iter().map(|s| Selection::new(boundary(s.anchor), boundary(s.head))).collect(),
        );
        changes
    }

    /// Comments selected lines, or uncomments them if all are comments already. Languages
    /// without line comments get block comments around the lines.
    pub fn toggle_line_comment(&mut self, comments: Comments) -> Vec<Change> {
        let text = self.snapshot();
        let Some(prefix) = comments.line else {
            let Some(block) = comments.block else { return vec![] };
            let whole = |(first, last): (usize, usize)| {
                let line = line_range(&text, first);
                let start = line.start + indent(&slice(&text, line.clone())).len();
                start..line_range(&text, last).end
            };
            let ranges = self.line_groups().into_iter().map(whole).collect();
            return self.toggle_block(ranges, block);
        };
        let mut lines = vec![];
        for line in self.selected_lines() {
            let range = line_range(&text, line);
            let content = slice(&text, range.clone());
            let indentation = indent(&content).len();
            if indentation < content.len() {
                lines.push((range.start, indentation, content));
            }
        }
        let commented = lines.iter().all(|(_, i, content)| content[*i..].starts_with(prefix));
        // Prefixes line up at the smallest indentation.
        let column = lines.iter().map(|(_, i, _)| *i).min().unwrap_or(0);
        let edits = lines.iter().map(|(start, i, content)| {
            if commented {
                let at = start + i;
                let space = content[i + prefix.len()..].starts_with(' ') as usize;
                Edit::delete(at..at + prefix.len() + space)
            } else {
                Edit::insert(start + column, format!("{prefix} "))
            }
        });
        let edits = edits.collect();
        self.seal();
        self.change(edits)
    }

    /// Puts block comments around the selections, or removes them.
    pub fn toggle_block_comment(&mut self, comments: Comments) -> Vec<Change> {
        let Some(block) = comments.block else { return vec![] };
        let ranges = self.selections().iter().map(Selection::range).collect();
        self.toggle_block(ranges, block)
    }

    fn toggle_block(&mut self, ranges: Vec<Range<usize>>, (open, close): (&str, &str)) -> Vec<Change> {
        let text = self.snapshot();
        let mut edits = vec![];
        for range in ranges {
            let content = slice(&text, range.clone());
            let inner = content.strip_prefix(open).and_then(|c| c.strip_suffix(close));
            if let Some(inner) = inner {
                let before = inner.starts_with(' ') as usize;
                let after = (inner.len() > before && inner.ends_with(' ')) as usize;
                edits.push(Edit::delete(range.start..range.start + open.len() + before));
                edits.push(Edit::delete(range.end - close.len() - after..range.end));
            } else if range.is_empty() {
                edits.push(Edit::insert(range.start, format!("{open}  {close}")));
            } else {
                edits.push(Edit::insert(range.start, format!("{open} ")));
                edits.push(Edit::insert(range.end, format!(" {close}")));
            }
        }
        self.seal();
        self.change(edits)
    }

    /// Moves cursors that touch a bracket to its partner.
    pub fn go_to_bracket(&mut self) {
        let text = self.snapshot();
        let target = |s: &Selection| bracket_pair(&text, s.head, BRACKET_LIMIT).map(|(_, partner)| partner);
        self.map_selections(|s| target(s).map_or(*s, Selection::cursor));
    }

    /// The bracket that the cursor touches and its partner, if that is not too far away to look in each frame.
    pub fn bracket_pair(&self) -> Option<(usize, usize)> {
        const NEAR: usize = 50_000;
        let newest = Some(self.newest()).filter(Selection::is_empty)?;
        bracket_pair(&self.snapshot(), newest.head, NEAR)
    }

    pub fn go_to_line(&mut self, line: usize, column: usize) {
        let text = self.snapshot();
        let line = line.min(text.rope().len_lines() - 1);
        let range = line_range(&text, line);
        let content = slice(&text, range.clone());
        let within = content.char_indices().nth(column).map_or(content.len(), |(i, _)| i);
        self.select(vec![Selection::cursor(range.start + within)]);
    }

    /// Grows each selection to the next larger word, line, bracket pair or the whole text.
    pub fn expand_selection(&mut self) {
        let before = self.selections_newest_last();
        let text = self.snapshot();
        self.map_selections(|s| {
            let current = s.range();
            let mut best = 0..text.len();
            let mut consider = |r: Range<usize>| {
                let larger = r.start <= current.start && current.end <= r.end && r != current;
                if larger && r.len() < best.len() {
                    best = r;
                }
            };
            consider(crate::motion::word_at(&text, current.start));
            let (first, last) = (line_of(&text, current.start), line_of(&text, current.end));
            let lines = line_range(&text, first).start..line_range(&text, last).end;
            consider(lines.start + indent(&slice(&text, lines.clone())).len()..lines.end);
            consider(lines);
            if let Some((open, bracket)) = find_opening(&text, current.start, None, BRACKET_LIMIT)
                && let Some(close) = find_closing(&text, open + 1, bracket, BRACKET_LIMIT)
            {
                consider(open + 1..close);
                consider(open..close + 1);
            }
            Selection::new(best.start, best.end)
        });
        let after = self.selections_newest_last();
        if after != before {
            let version = self.buffer().version();
            self.expansions.push((version, before, after));
        }
    }

    pub fn can_shrink(&self) -> bool {
        let current = |(version, _, after): &(u64, _, Vec<Selection>)| {
            *version == self.buffer().version() && *after == self.selections_newest_last()
        };
        self.expansions.last().is_some_and(current)
    }

    /// Goes back to what was selected before expanding.
    pub fn shrink_selection(&mut self) {
        if !self.can_shrink() {
            self.expansions.clear();
        } else if let Some((_, before, _)) = self.expansions.pop() {
            self.select(before);
        }
    }

    pub fn duplicate_selection(&mut self) -> Vec<Change> {
        if self.selections().iter().all(Selection::is_empty) {
            return self.copy_lines(Side::Below);
        }
        let text = self.snapshot();
        let selections = self.selections().to_vec();
        let edits = selections.iter().filter(|s| !s.is_empty());
        let edits = edits.map(|s| Edit::insert(s.range().end, slice(&text, s.range()))).collect();
        let mut shift = 0;
        let copies = selections.iter().map(|s| {
            shift += s.range().len();
            Selection::new(s.anchor + shift, s.head + shift)
        });
        let copies = copies.collect();
        self.seal();
        let changes = self.edit(edits);
        self.select(copies);
        changes
    }

    pub fn delete_to_line_end(&mut self) -> Vec<Change> {
        self.seal();
        self.delete(Motion::LineEnd)
    }
}
