//! Commands that put a text in order: sorting lines, indentation, line breaks, and what saving cleans up.

use text::{Change, Edit, Snapshot};

use crate::{
    Editor, Selection,
    lines::line_break,
    motion::{indent, line_range, slice},
};

/// How a text is indented, as far as it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indentation {
    Tabs,
    Spaces(usize),
}

impl Indentation {
    /// Judged by the first lines. `None` if nothing is indented.
    pub fn of(text: &Snapshot) -> Option<Indentation> {
        const LINES: usize = 2000;
        const SIZES: [usize; 4] = [4, 2, 8, 3];
        let (mut tabs, mut spaces) = (0, 0);
        let mut steps = [0; SIZES.len()];
        let mut before = 0;
        for line in text.rope().lines().take(LINES) {
            let blank = |c: &char| *c == ' ' || *c == '\t';
            if line.chars().find(|c| !blank(c)).is_none_or(|c| c == '\n' || c == '\r') {
                continue;
            }
            if line.chars().next() == Some('\t') {
                tabs += 1;
                continue;
            }
            let width = line.chars().take_while(|c| *c == ' ').count();
            spaces += (width > 1) as usize;
            if let Some(i) = SIZES.iter().position(|size| *size == width.abs_diff(before)) {
                steps[i] += 1;
            }
            before = width;
        }
        if tabs > spaces {
            return Some(Indentation::Tabs);
        }
        // The first of the most common ones.
        let most = steps.iter().copied().max().filter(|most| *most > 0)?;
        Some(Indentation::Spaces(SIZES[steps.iter().position(|n| *n == most)?]))
    }
}

/// Starts each word with a capital letter.
pub fn title_case(text: &str) -> String {
    let mut inside = false;
    let mut title = String::with_capacity(text.len());
    for c in text.chars() {
        match inside {
            true => title.extend(c.to_lowercase()),
            false => title.extend(c.to_uppercase()),
        }
        inside = c.is_alphanumeric() || inside && (c == '\'' || c == '’');
    }
    title
}

impl Editor {
    /// Rewrites groups of selected lines, or all lines if none are selected. Line breaks stay in place.
    fn rearrange(&mut self, change: impl Fn(Vec<String>) -> Vec<String>) -> Vec<Change> {
        let text = self.snapshot();
        let mut groups = self.line_groups();
        let is_whole = groups.iter().all(|(first, last)| first == last);
        if is_whole {
            let last = text.rope().len_lines() - 1;
            // After the last line break there is no line to sort.
            let ends = line_range(&text, last).is_empty() && last > 0;
            groups = vec![(0, last - ends as usize)];
        }
        let mut edits = vec![];
        let mut selections = vec![];
        let mut shift = 0isize;
        for (first, last) in groups {
            let range = line_range(&text, first).start..line_range(&text, last).end;
            let lines = (first..=last).map(|line| slice(&text, line_range(&text, line))).collect();
            let new = change(lines).join(line_break(&text));
            let start = (range.start as isize + shift) as usize;
            selections.push(Selection::new(start, start + new.len()));
            shift += new.len() as isize - range.len() as isize;
            if slice(&text, range.clone()) != new {
                edits.push(Edit::new(range, new));
            }
        }
        if edits.is_empty() {
            return vec![];
        }
        self.seal();
        let changes = self.edit(edits);
        self.select(if is_whole { vec![Selection::cursor(0)] } else { selections });
        changes
    }

    pub fn sort_lines(&mut self, descending: bool) -> Vec<Change> {
        self.rearrange(|mut lines| {
            lines.sort_by_cached_key(|line| (line.to_lowercase(), line.clone()));
            if descending {
                lines.reverse();
            }
            lines
        })
    }

    /// Keeps the first of lines that are the same, wherever they are.
    pub fn remove_duplicate_lines(&mut self) -> Vec<Change> {
        self.rearrange(|mut lines| {
            let mut seen = std::collections::HashSet::new();
            lines.retain(|line| seen.insert(line.clone()));
            lines
        })
    }

    /// What one step of indentation is.
    pub(crate) fn indent_unit(&self) -> String {
        if self.uses_tabs { "\t".into() } else { " ".repeat(self.tab_size) }
    }

    /// Indents with tabs or with spaces from now on, also what is there already.
    pub fn convert_indentation(&mut self, to_tabs: bool) -> Vec<Change> {
        self.uses_tabs = to_tabs;
        let (text, size) = (self.snapshot(), self.tab_size);
        let edits = (0..text.rope().len_lines()).filter_map(|line| {
            let range = line_range(&text, line);
            let content = slice(&text, range.clone());
            let old = indent(&content);
            let width = old.chars().fold(0, |at, c| if c == '\t' { at + size - at % size } else { at + 1 });
            let new = match to_tabs {
                true => "\t".repeat(width / size) + &" ".repeat(width % size),
                false => " ".repeat(width),
            };
            (new != old).then(|| Edit::new(range.start..range.start + old.len(), new))
        });
        let edits = edits.collect();
        self.seal();
        self.change(edits)
    }

    pub fn line_break(&self) -> &'static str {
        line_break(&self.snapshot())
    }

    /// Changes all line breaks from those of Unix to those of Windows, or back.
    pub fn switch_line_breaks(&mut self) -> Vec<Change> {
        let text = self.snapshot();
        let to_windows = self.line_break() == "\n";
        let edits = (0..text.rope().len_lines() - 1).filter_map(|line| {
            let (end, next) = (line_range(&text, line).end, text.rope().line_to_byte(line + 1));
            match slice(&text, end..next).as_str() {
                // Replaced as a whole, so that a cursor before it stays there.
                "\n" if to_windows => Some(Edit::new(end..next, "\r\n")),
                "\r\n" if !to_windows => Some(Edit::delete(end..end + 1)),
                _ => None,
            }
        });
        let edits = edits.collect();
        self.seal();
        self.change(edits)
    }

    /// Cleans up before saving. Cursors stay where they are.
    pub fn tidy(&mut self, trim: bool, end_with_break: bool) -> Vec<Change> {
        let text = self.snapshot();
        let mut edits = if trim { self.trailing_whitespace() } else { vec![] };
        let last = line_range(&text, text.rope().len_lines() - 1);
        let trimmed = edits.last().filter(|e| e.range.end == text.len()).map_or(0, |e| e.range.len());
        let needs_break = end_with_break && last.len() > trimmed;
        if needs_break {
            edits.push(Edit::insert(text.len(), line_break(&text)));
        }
        if edits.is_empty() {
            return vec![];
        }
        self.seal();
        let changes = self.edit(edits);
        // A cursor at the end does not go along to the new line.
        self.follow(&changes[..changes.len() - needs_break as usize]);
        self.seal();
        changes
    }
}
