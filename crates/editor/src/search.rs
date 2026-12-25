//! Finding text, also with regular expressions.

use std::ops::Range;

use regex::{Regex, RegexBuilder};
use text::{Change, Edit, Snapshot};

use crate::{Editor, Selection, motion::slice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

/// Something to search for.
#[derive(Clone, Debug)]
pub struct Query {
    regex: Regex,
    options: SearchOptions,
}

impl Query {
    /// `None` for an empty query. The error explains what is wrong with a regular expression.
    pub fn new(wanted: &str, options: SearchOptions) -> Result<Option<Query>, String> {
        if wanted.is_empty() {
            return Ok(None);
        }
        let pattern = if options.regex { wanted.to_owned() } else { regex::escape(wanted) };
        let built = RegexBuilder::new(&pattern).case_insensitive(!options.case).multi_line(true).build();
        let regex = built.map_err(|error| {
            let text = error.to_string();
            text.lines().last().unwrap_or_default().trim_start_matches("error: ").to_owned()
        })?;
        Ok(Some(Query { regex, options }))
    }

    /// Finds non-empty matches in order, at most `limit`.
    pub fn find_all(&self, text: &Snapshot, limit: usize) -> Vec<Range<usize>> {
        self.find_in(&text.text(), limit)
    }

    /// The same in a text that is in no editor.
    pub fn find_in(&self, content: &str, limit: usize) -> Vec<Range<usize>> {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        // Checked here rather than with \b, which would never match next to a symbol.
        let whole = |r: &Range<usize>| {
            let edge = |outside: Option<char>, inside: Option<char>| {
                !(outside.is_some_and(is_word) && inside.is_some_and(is_word))
            };
            let found = &content[r.clone()];
            edge(content[..r.start].chars().next_back(), found.chars().next())
                && edge(content[r.end..].chars().next(), found.chars().next_back())
        };
        let ranges = self.regex.find_iter(content).map(|m| m.range());
        ranges.filter(|r| !r.is_empty() && (!self.options.word || whole(r))).take(limit).collect()
    }

    /// Edits replacing the given matches. Regular expressions may refer to groups as `$1`.
    fn replacements(&self, text: &Snapshot, ranges: &[Range<usize>], with: &str) -> Vec<Edit> {
        if !self.options.regex {
            return ranges.iter().map(|r| Edit::new(r.clone(), with)).collect();
        }
        let content = text.text();
        let expand = |range: &Range<usize>| {
            let mut new = String::new();
            // Searching in the whole text keeps anchors such as ^ and \b working.
            let groups = self.regex.captures_at(&content, range.start)?;
            groups.expand(with, &mut new);
            Some(Edit::new(range.clone(), new))
        };
        ranges.iter().filter_map(expand).collect()
    }
}

impl Editor {
    /// Replaces matches found in the current text.
    pub fn replace_matches(&mut self, query: &Query, matches: &[Range<usize>], with: &str) -> Vec<Change> {
        let edits = query.replacements(&self.snapshot(), matches, with);
        self.seal();
        let changes = self.change(edits);
        self.seal();
        changes
    }

    /// Selects every occurrence of the selected text, or of the word at the cursor.
    pub fn select_all_matches(&mut self) {
        let newest = self.newest();
        let options = SearchOptions { case: true, word: newest.is_empty(), regex: false };
        let range = if newest.is_empty() { self.word_at(newest.head) } else { newest.range() };
        let text = self.snapshot();
        let Ok(Some(query)) = Query::new(&slice(&text, range.clone()), options) else { return };
        let mut matches = query.find_all(&text, 10_000);
        // The one at the cursor goes last, which keeps it in view.
        matches.retain(|m| *m != range);
        matches.push(range);
        self.select(matches.into_iter().map(|m| Selection::new(m.start, m.end)).collect());
    }
}
