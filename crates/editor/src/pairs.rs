//! What typing does besides adding a letter: closing brackets and quotes, and indenting new lines.

use text::{Anchor, Bias, Change, Edit};

use crate::{
    Editor, Selection,
    lines::{is_opening, line_break, partner},
    motion::{indent, line_of, line_range, slice},
};

/// More brackets than anyone leaves open at once.
const REMEMBERED: usize = 64;

/// How much of it is wanted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typing {
    /// Brackets and quotes get their second half, and go around what is selected.
    pub close_pairs: bool,
    /// A new line after an opening bracket is indented once more.
    pub indent_more: bool,
    /// The quotes of the language that come in pairs.
    pub quotes: &'static str,
    /// Whether a colon at the end of a line starts a block.
    pub colon_opens: bool,
}

impl Editor {
    /// What the keyboard does. Unlike `insert`, it knows about pairs.
    pub fn type_text(&mut self, text: &str) -> Vec<Change> {
        let mut letters = text.chars();
        let (Some(letter), None, true) = (letters.next(), letters.next(), self.typing.close_pairs) else {
            return self.insert(text);
        };
        if self.steps_over(letter) {
            let over = |s: &Selection| Selection::cursor(s.head + letter.len_utf8());
            let moved = self.selections_newest_last().iter().map(over).collect();
            self.set_selections(moved);
            return vec![];
        }
        let is_quote = self.typing.quotes.contains(letter);
        let closing = match partner(letter).filter(|_| is_opening(letter)) {
            Some(closing) => closing,
            None if is_quote => letter,
            None => return self.insert(text),
        };
        if self.selections().iter().all(|s| !s.is_empty()) {
            return self.surround(letter, closing);
        }
        if !self
            .selections()
            .iter()
            .all(|s| s.is_empty() && self.has_room(s.head, is_quote.then_some(letter)))
        {
            return self.insert(text);
        }
        let changes = self.replace_each_leaving(|_, _| (format!("{letter}{closing}"), closing.len_utf8()));
        for head in self.selections().iter().map(|s| s.head).collect::<Vec<_>>() {
            let closer = self.anchor(head, Bias::Right);
            self.closers.extend(closer);
        }
        let extra = self.closers.len().saturating_sub(REMEMBERED);
        self.closers.drain(..extra);
        changes
    }

    /// The letters before and after a place.
    fn around(&self, at: usize) -> (Option<char>, Option<char>) {
        let text = self.snapshot();
        let index = text.rope().byte_to_char(at);
        (index.checked_sub(1).and_then(|i| text.rope().get_char(i)), text.rope().get_char(index))
    }

    /// Whether a pair can start here without getting into the way of a word.
    fn has_room(&self, at: usize, quote: Option<char>) -> bool {
        let (before, after) = self.around(at);
        let is_free = after.is_none_or(|c| c.is_whitespace() || ")]}>;:,.=".contains(c));
        // In "don't" and after a string, a quote is just that.
        let ends = |c: char| c.is_alphanumeric() || c == '_' || c == '\\' || quote == Some(c);
        is_free && (quote.is_none() || !before.is_some_and(ends))
    }

    /// Whether these places have a second half that came by itself.
    fn are_closers(&self, places: &[usize]) -> bool {
        if self.closers.is_empty() {
            return false;
        }
        let known = self.buffer().resolve(&self.closers);
        places.iter().all(|place| known.contains(place))
    }

    fn steps_over(&self, letter: char) -> bool {
        let all = self.selections();
        all.iter().all(|s| s.is_empty() && self.around(s.head).1 == Some(letter))
            && self.are_closers(&all.iter().map(|s| s.head).collect::<Vec<_>>())
    }

    /// Puts a pair around each selection, which stays selected.
    fn surround(&mut self, opening: char, closing: char) -> Vec<Change> {
        let ranges = self.selections().iter().map(Selection::range);
        let edits = ranges.flat_map(|r| [Edit::insert(r.start, opening), Edit::insert(r.end, closing)]);
        let edits = edits.collect();
        let mut all: Vec<_> = self.selections_newest_last();
        for s in &mut all {
            let before =
                self.selections().iter().filter(|other| other.range().end <= s.range().start).count();
            let shift = before * (opening.len_utf8() + closing.len_utf8()) + opening.len_utf8();
            *s = Selection::new(s.anchor + shift, s.head + shift);
        }
        self.seal();
        let changes = self.edit(edits);
        self.select(all);
        changes
    }

    /// Deletes to the left. An empty pair goes as a whole, if its second half came by itself.
    pub fn backspace(&mut self) -> Vec<Change> {
        let places: Vec<_> = self.selections().iter().map(|s| s.head).collect();
        let is_pair = |at: usize| match self.around(at) {
            (Some(a), Some(b)) => {
                partner(a) == Some(b) && is_opening(a) || a == b && self.typing.quotes.contains(a)
            }
            _ => false,
        };
        let empty = self.selections().iter().all(|s| s.is_empty() && is_pair(s.head));
        if self.typing.close_pairs && empty && self.are_closers(&places) {
            return self.change(places.into_iter().map(|at| Edit::delete(at - 1..at + 1)).collect());
        }
        self.delete(crate::Motion::Left)
    }

    /// Starts a new line with the indentation of the current one, or more after an opening bracket. A
    /// closing bracket behind the cursor goes on a line of its own.
    pub fn new_line(&mut self) -> Vec<Change> {
        let text = self.snapshot();
        let (line_break, unit, typing) = (line_break(&text), self.indent_unit(), self.typing);
        self.seal();
        self.replace_each_leaving(|s, _| {
            let range = s.range();
            let before = slice(&text, line_range(&text, line_of(&text, range.start)).start..range.start);
            let same = indent(&before);
            let last = before.trim_end().chars().next_back();
            let opening = last.filter(|c| is_opening(*c));
            if !typing.indent_more || opening.is_none() && !(typing.colon_opens && last == Some(':')) {
                return (format!("{line_break}{same}"), 0);
            }
            let next = text.rope().get_char(text.rope().byte_to_char(range.end));
            let after = match next.is_some() && next == opening.and_then(partner) {
                true => format!("{line_break}{same}"),
                false => String::new(),
            };
            (format!("{line_break}{same}{unit}{after}"), after.len())
        })
    }
}

/// The second halves that came by themselves, to be typed over.
pub(crate) type Closers = Vec<Anchor>;
