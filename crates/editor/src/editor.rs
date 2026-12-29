//! Cursors with their selections, typing, deleting and undoing.

use std::ops::Range;

use text::{
    Anchor, Author, Bias, Buffer, Change, Conflict, Edit, EditError, Snapshot, StepId, Utf16Position,
};

use crate::{
    lines::line_break,
    motion::{self, Motion, line_of, line_range, slice},
    pairs::{Closers, Typing},
};

/// A selection in bytes. The cursor is at `head`; without a selection both are equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
    goal: Option<usize>,
}

impl Selection {
    pub fn new(anchor: usize, head: usize) -> Self {
        Selection { anchor, head, goal: None }
    }

    pub fn cursor(at: usize) -> Self {
        Selection::new(at, at)
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// A buffer with cursors. Commands that change text return the changes, for others to follow. A copy costs little.
#[derive(Clone)]
pub struct Editor {
    buffer: Buffer,
    /// Sorted, never overlapping, never empty.
    selections: Vec<Selection>,
    /// Index of the selection made last, which the view keeps visible.
    newest: usize,
    pub tab_size: usize,
    /// Whether one step of indentation is a tab.
    pub uses_tabs: bool,
    pub typing: Typing,
    pub(crate) closers: Closers,
    /// Steps of expanding the selection: text version, selections before and after.
    pub(crate) expansions: Vec<(u64, Vec<Selection>, Vec<Selection>)>,
}

impl Editor {
    pub fn new(buffer: Buffer) -> Self {
        Editor {
            buffer,
            selections: vec![Selection::cursor(0)],
            newest: 0,
            tab_size: 4,
            uses_tabs: false,
            typing: Typing::default(),
            closers: vec![],
            expansions: vec![],
        }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    /// Marks a place that should survive edits, such as the start of a diagnostic.
    pub fn anchor(&mut self, offset: usize, bias: Bias) -> Result<Anchor, EditError> {
        self.buffer.anchor(offset, bias)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.buffer.snapshot()
    }

    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    pub fn newest(&self) -> Selection {
        self.selections[self.newest]
    }

    pub fn position(&self) -> Utf16Position {
        self.snapshot().byte_to_utf16(self.newest().head)
    }

    /// Replaces all selections. The last one becomes the newest.
    pub fn select(&mut self, selections: Vec<Selection>) {
        self.buffer.seal();
        self.set_selections(selections);
    }

    pub(crate) fn set_selections(&mut self, mut selections: Vec<Selection>) {
        let Some(newest) = selections.last().copied() else { return };
        selections.sort_by_key(|s| (s.range().start, s.range().end));
        let mut merged: Vec<Selection> = vec![];
        for s in selections {
            match merged.last_mut() {
                // Touching is fine for selections, but a cursor at the edge of one joins it.
                Some(last)
                    if s.range().start < last.range().end
                        || s.range().start == last.range().end && (s.is_empty() || last.is_empty()) =>
                {
                    let range = last.range().start..last.range().end.max(s.range().end);
                    let forward = if last.is_empty() { s.head >= s.anchor } else { last.head >= last.anchor };
                    *last = if forward {
                        Selection::new(range.start, range.end)
                    } else {
                        Selection::new(range.end, range.start)
                    };
                }
                _ => merged.push(s),
            }
        }
        let holds_newest = |s: &Selection| s.range().start <= newest.head && newest.head <= s.range().end;
        self.newest = merged.iter().position(holds_newest).unwrap_or(0);
        self.selections = merged;
    }

    pub fn go(&mut self, motion: Motion, extend: bool) {
        self.go_with(motion, extend, |_, _| None);
    }

    /// Like `go`, but a view that draws lines in several rows may know better where a cursor goes. It gets
    /// the offset and the column that moving up and down tries to keep, and returns both.
    pub fn go_with(
        &mut self,
        motion: Motion,
        extend: bool,
        find: impl Fn(usize, Option<usize>) -> Option<(usize, Option<usize>)>,
    ) {
        let text = self.snapshot();
        let tab_size = self.tab_size;
        self.map_selections(|s| {
            // Without shift, left and right first collapse a selection to that side.
            if !extend && !s.is_empty() {
                match motion {
                    Motion::Left => return Selection::cursor(s.range().start),
                    Motion::Right => return Selection::cursor(s.range().end),
                    _ => {}
                }
            }
            let (head, goal) = find(s.head, s.goal)
                .unwrap_or_else(|| motion::apply(&text, s.head, motion, s.goal, tab_size));
            Selection { anchor: if extend { s.anchor } else { head }, head, goal }
        });
    }

    pub(crate) fn map_selections(&mut self, f: impl Fn(&Selection) -> Selection) {
        let selections = self.selections_newest_last().iter().map(f).collect();
        self.select(selections);
    }

    /// In the order that `select` takes.
    pub(crate) fn selections_newest_last(&self) -> Vec<Selection> {
        let mut selections = self.selections.clone();
        let newest = selections.remove(self.newest);
        selections.push(newest);
        selections
    }

    pub fn select_all(&mut self) {
        self.select(vec![Selection::new(0, self.buffer.len())]);
    }

    pub fn word_at(&self, offset: usize) -> Range<usize> {
        motion::word_at(&self.snapshot(), offset)
    }

    /// Selects the word at the cursor, or else adds the next match of the selected text.
    pub fn select_next_match(&mut self) {
        let newest = self.newest();
        let text = self.snapshot();
        if newest.is_empty() {
            let word = motion::word_at(&text, newest.head);
            let mut selections = self.selections.clone();
            selections[self.newest] = Selection::new(word.start, word.end);
            selections.swap_remove(self.newest);
            selections.push(Selection::new(word.start, word.end));
            return self.select(selections);
        }
        let wanted = slice(&text, newest.range());
        let content = text.text();
        let taken = |start: usize| self.selections.iter().any(|s| s.range().start == start);
        let matches = |from: usize, to: usize| {
            content[from..to]
                .match_indices(wanted.as_str())
                .map(move |(i, _)| from + i)
                .find(|at| !taken(*at))
        };
        let end = newest.range().end;
        if let Some(at) = matches(end, content.len()).or_else(|| matches(0, end)) {
            let mut selections = self.selections.clone();
            selections.push(Selection::new(at, at + wanted.len()));
            self.select(selections);
        }
    }

    /// Adds a cursor on the line above (-1) or below (1) the outermost one.
    pub fn add_cursor(&mut self, motion: Motion) {
        let text = self.snapshot();
        let from =
            if matches!(motion, Motion::Up(_)) { self.selections.first() } else { self.selections.last() };
        let from = from.expect("there is always a selection");
        let line = line_of(&text, from.head);
        let (head, goal) = motion::apply(&text, from.head, motion, from.goal, self.tab_size);
        if line_of(&text, head) != line {
            let mut selections = self.selections.clone();
            selections.push(Selection { anchor: head, head, goal });
            self.select(selections);
        }
    }

    pub(crate) fn edit(&mut self, edits: Vec<Edit>) -> Vec<Change> {
        let edits = join_overlapping(edits);
        self.buffer.edit(Author::User, edits).expect("selections stay on character boundaries")
    }

    /// Replaces every selection with the same text, leaving cursors after it.
    pub fn insert(&mut self, text: &str) -> Vec<Change> {
        self.replace_each(|_, _| text.to_owned())
    }

    /// Replaces a range as input methods do, leaving the cursor after it.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Vec<Change> {
        let changes = self.edit(vec![Edit::new(range.clone(), text)]);
        self.set_selections(vec![Selection::cursor(range.start + text.len())]);
        changes
    }

    /// Pastes, with the line breaks of the text. With as many lines as cursors, each cursor gets one line.
    pub fn paste(&mut self, text: &str) -> Vec<Change> {
        self.buffer.seal();
        let text = self.with_own_breaks(text);
        let lines: Vec<_> = text.lines().collect();
        if self.selections.len() > 1 && lines.len() == self.selections.len() {
            self.replace_each(|_, i| lines[i].to_owned())
        } else {
            self.insert(&text)
        }
    }

    /// Pastes lines that were copied without selecting them above the current one, instead of into it.
    pub fn paste_lines(&mut self, text: &str) -> Vec<Change> {
        let [Selection { anchor, head, .. }] = self.selections[..] else { return self.paste(text) };
        if anchor != head {
            return self.paste(text);
        }
        self.buffer.seal();
        let mut text = self.with_own_breaks(text);
        let snapshot = self.snapshot();
        if !text.ends_with('\n') {
            text += line_break(&snapshot); // It was the last line.
        }
        let start = line_range(&snapshot, line_of(&snapshot, head)).start;
        let changes = self.edit(vec![Edit::insert(start, text.as_str())]);
        self.set_selections(vec![Selection::cursor(head + text.len())]);
        changes
    }

    fn with_own_breaks(&self, text: &str) -> String {
        let text = text.replace("\r\n", "\n");
        match line_break(&self.snapshot()) {
            "\n" => text,
            other => text.replace('\n', other),
        }
    }

    fn replace_each(&mut self, text: impl Fn(&Selection, usize) -> String) -> Vec<Change> {
        self.replace_each_leaving(|s, i| (text(s, i), 0))
    }

    /// Replaces each selection. The cursor goes before as many of the new bytes as `text` says.
    pub(crate) fn replace_each_leaving(
        &mut self,
        text: impl Fn(&Selection, usize) -> (String, usize),
    ) -> Vec<Change> {
        let new: Vec<_> = self.selections.iter().enumerate().map(|(i, s)| text(s, i)).collect();
        let left: Vec<_> = new.iter().map(|(_, left)| *left).collect();
        let edits = self.selections.iter().zip(new).map(|(s, (text, _))| Edit::new(s.range(), text));
        let edits: Vec<_> = edits.collect();
        let mut shift = 0isize;
        let mut cursors: Vec<_> = edits
            .iter()
            .zip(left)
            .map(|(e, left)| {
                let end = (e.range.start as isize + shift) as usize + e.text.len();
                shift += e.text.len() as isize - e.range.len() as isize;
                Selection::cursor(end - left)
            })
            .collect();
        let newest = cursors.remove(self.newest);
        cursors.push(newest);
        let changes = self.edit(edits);
        self.set_selections(cursors);
        changes
    }

    /// Deletes selections. Where nothing is selected, deletes up to where `motion` leads.
    pub fn delete(&mut self, motion: Motion) -> Vec<Change> {
        let text = self.snapshot();
        let ranges = self.selections.iter().map(|s| {
            if !s.is_empty() {
                return s.range();
            }
            let (to, _) = motion::apply(&text, s.head, motion, None, self.tab_size);
            s.head.min(to)..s.head.max(to)
        });
        let edits = ranges.map(Edit::delete).collect();
        self.change(edits)
    }

    /// Applies edits and moves the selections along.
    pub(crate) fn change(&mut self, edits: Vec<Edit>) -> Vec<Change> {
        let changes = self.edit(edits);
        self.follow(&changes);
        changes
    }

    /// Indents selected lines, or inserts spaces up to the next tab stop.
    pub fn indent(&mut self) -> Vec<Change> {
        let text = self.snapshot();
        if self.selections.iter().all(|s| line_of(&text, s.anchor) == line_of(&text, s.head)) {
            if self.uses_tabs {
                return self.insert("\t");
            }
            let tab_size = self.tab_size;
            return self.replace_each(|s, _| {
                let start = line_range(&text, line_of(&text, s.range().start)).start;
                let column = slice(&text, start..s.range().start).chars().count();
                " ".repeat(tab_size - column % tab_size)
            });
        }
        let starts = self.selected_lines().into_iter().map(|l| line_range(&text, l));
        let edits = starts.filter(|r| !r.is_empty()).map(|r| Edit::insert(r.start, self.indent_unit()));
        let edits = edits.collect();
        self.change(edits)
    }

    pub fn outdent(&mut self) -> Vec<Change> {
        let text = self.snapshot();
        let edits = self.selected_lines().into_iter().filter_map(|line| {
            let range = line_range(&text, line);
            let content = slice(&text, range.clone());
            let spaces = content.bytes().take(self.tab_size).take_while(|b| *b == b' ').count();
            let remove = if content.starts_with('\t') { 1 } else { spaces };
            (remove > 0).then(|| Edit::delete(range.start..range.start + remove))
        });
        let edits = edits.collect();
        self.change(edits)
    }

    pub(crate) fn selected_lines(&self) -> Vec<usize> {
        let text = self.snapshot();
        let mut lines: Vec<_> = self
            .selections
            .iter()
            .flat_map(|s| {
                let range = s.range();
                let last = line_of(&text, range.end);
                // A selection ending at the start of a line does not include that line.
                let excluded = !range.is_empty() && line_range(&text, last).start == range.end;
                line_of(&text, range.start)..=last - excluded as usize
            })
            .collect();
        lines.dedup();
        lines
    }

    /// The selected text. Cursors without a selection contribute their whole line.
    pub fn copy(&self) -> String {
        let text = self.snapshot();
        let mut parts: Vec<_> = self.copied_ranges().into_iter().map(|r| slice(&text, r)).collect();
        if parts.len() == 1 {
            return parts.remove(0);
        }
        let whole_lines = parts.iter().all(|p| p.ends_with('\n'));
        parts.join(if whole_lines { "" } else { "\n" })
    }

    pub fn cut(&mut self) -> (String, Vec<Change>) {
        let copied = self.copy();
        self.buffer.seal();
        let edits = self.copied_ranges().into_iter().map(Edit::delete).collect();
        (copied, self.change(edits))
    }

    fn copied_ranges(&self) -> Vec<Range<usize>> {
        let text = self.snapshot();
        let whole_line = |s: &Selection| {
            let line = line_of(&text, s.head);
            let lines = text.rope().len_lines();
            let end = if line + 1 < lines { text.rope().line_to_byte(line + 1) } else { text.len() };
            line_range(&text, line).start..end
        };
        let ranges = self.selections.iter().map(|s| if s.is_empty() { whole_line(s) } else { s.range() });
        let mut ranges: Vec<_> = ranges.collect();
        ranges.dedup();
        ranges
    }

    pub fn undo(&mut self) -> Vec<Change> {
        let changes = self.buffer.undo().unwrap_or_default();
        self.select_changed(&changes);
        changes
    }

    pub fn redo(&mut self) -> Vec<Change> {
        let changes = self.buffer.redo().unwrap_or_default();
        self.select_changed(&changes);
        changes
    }

    /// Puts cursors after each changed place. After thousands of changes there is only one, at the last of them.
    fn select_changed(&mut self, changes: &[Change]) {
        const MOST: usize = 10_000;
        let mut shift = 0isize;
        let cursors = changes.iter().map(|c| {
            let end = (c.range.start as isize + shift) as usize + c.text.len();
            shift += c.text.len() as isize - c.range.len() as isize;
            Selection::cursor(end)
        });
        let cursors =
            if changes.len() > MOST { cursors.last().into_iter().collect() } else { cursors.collect() };
        self.set_selections(cursors);
    }

    /// Applies someone else's edits. Cursors stay with the text around them.
    pub fn apply(&mut self, author: Author, edits: Vec<Edit>) -> Result<Vec<Change>, EditError> {
        let changes = self.buffer.edit(author, edits)?;
        self.follow(&changes);
        Ok(changes)
    }

    pub(crate) fn follow(&mut self, changes: &[Change]) {
        // How far the text after each change moved.
        let mut shift = 0isize;
        let shifts = changes.iter().map(|c| {
            shift += c.text.len() as isize - c.range.len() as isize;
            shift
        });
        let shifts: Vec<_> = shifts.collect();
        let shift_after = |count: usize| count.checked_sub(1).map_or(0, |last| shifts[last]);
        let moved = |offset: usize| {
            let count = changes.partition_point(|c| c.range.start < offset || c.range.end <= offset);
            if let Some(last) = count.checked_sub(1).map(|i| &changes[i])
                && offset < last.range.end
            {
                return (last.range.start as isize + shift_after(count - 1)) as usize + last.text.len();
            }
            (offset as isize + shift_after(count)) as usize
        };
        let mut selections: Vec<_> =
            self.selections.iter().map(|s| Selection::new(moved(s.anchor), moved(s.head))).collect();
        let newest = selections.remove(self.newest);
        selections.push(newest);
        self.set_selections(selections);
    }

    /// Takes the text of `after`, which is a copy of `before` with changes, and returns the old one. Cursors that
    /// were moved since stay where they are. If this text is not that of `before` any more, returns `after`.
    pub fn take_over(
        &mut self,
        before: &Editor,
        after: Editor,
        changes: &[Change],
    ) -> Result<Buffer, Box<Editor>> {
        if self.buffer.version() != before.buffer.version() {
            return Err(Box::new(after));
        }
        let old = std::mem::replace(&mut self.buffer, after.buffer);
        if self.selections == before.selections {
            self.newest = after.newest;
            self.selections = after.selections;
            self.closers = after.closers;
        } else {
            self.closers.clear();
            self.follow(changes);
        }
        Ok(old)
    }

    /// Undoes one step of an agent. Unless forced, does nothing if later edits stand in the way.
    pub fn undo_step(&mut self, step: StepId, force: bool) -> Result<Vec<Change>, Vec<Conflict>> {
        let changes = if force { self.buffer.undo_step_anyway(step) } else { self.buffer.undo_step(step)? };
        self.follow(&changes);
        Ok(changes)
    }

    /// Ends the current typing group, for example when saving.
    pub fn seal(&mut self) {
        self.buffer.seal();
    }
}

/// Several cursors can ask to delete the same text, such as two in one word.
fn join_overlapping(mut edits: Vec<Edit>) -> Vec<Edit> {
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    let mut joined: Vec<Edit> = vec![];
    for edit in edits {
        match joined.last_mut() {
            Some(last) if edit.range.start < last.range.end => {
                last.range.end = last.range.end.max(edit.range.end);
                last.text.push_str(&edit.text);
            }
            _ => joined.push(edit),
        }
    }
    joined
}
