//! Colors for the text of programming languages.
//!
//! Grammars run line by line, and what a line means depends on all lines before it. A
//! `Highlighter` therefore remembers the parser's state every few lines, and only parses from
//! there to what is on screen. The parsing itself is a `Job`, meant for another thread. Until it is
//! done, colors move along with edits, so that typing neither waits nor flickers.

mod kind;

use std::{
    ops::Range,
    sync::LazyLock,
    time::{Duration, Instant},
};

use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use text::{Change, Snapshot};

pub use kind::Kind;

/// Lines between remembered states.
const CHUNK: usize = 32;
/// Larger texts stay plain, as in VS Code.
const MAX_BYTES: usize = 20 << 20;
const MAX_LINES: usize = 300_000;
/// Longer lines, as in minified files, stay plain because grammars are slow on them.
const MAX_LINE: usize = 5_000;
/// With more unparsed lines than this before the screen, a guess comes first.
const NEAR: usize = 512;
/// Lines above and below those that are needed which get colors too.
const MOST_AROUND: usize = 120;
/// Lines further away than this lose their colors.
const KEPT: usize = 2_000;
/// How long a job may work before what is on screen.
const PATIENCE: Duration = Duration::from_millis(15);

/// Includes the grammars of `bat`, which cover many more languages than syntect's own.
static GRAMMARS: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// The grammar for one of VS Code's language ids.
fn grammar(language: &str) -> Option<&'static SyntaxReference> {
    let token = match language {
        "plaintext" => return None,
        "bat" => "bat",
        "csharp" => "cs",
        "dockercompose" => "yaml",
        "dotenv" => ".env",
        "fortran" => "f90",
        "fsharp" => "fs",
        "git-commit" => "COMMIT_EDITMSG",
        "ignore" => "gitignore",
        "javascript" | "javascriptreact" => "jsx",
        "jsonc" => "json",
        "markdown" => "md",
        "objective-c" => "Objective-C",
        "shellscript" => "sh",
        "typescriptreact" => "tsx",
        "viml" => "vim",
        other => other,
    };
    GRAMMARS.find_syntax_by_name(token).or_else(|| GRAMMARS.find_syntax_by_token(token))
}

/// Whether texts in this language get colors.
pub fn is_supported(language: &str) -> bool {
    grammar(language).is_some()
}

/// Colors of one line: where each color ends, in bytes. Text after the last one is plain.
pub type Line = Vec<(usize, Kind)>;

fn push(line: &mut Line, end: usize, kind: Kind) {
    let begin = line.last().map_or(0, |(end, _)| *end);
    match line.last_mut() {
        _ if end <= begin => {}
        Some(last) if last.1 == kind => last.0 = end,
        _ => line.push((end, kind)),
    }
}

/// The parser between two lines.
#[derive(Clone)]
struct State {
    parser: ParseState,
    scopes: ScopeStack,
}

// SAFETY: Only the regex engine's list of captures keeps this from being automatic, since it holds
// raw pointers. They lead to memory that belongs to this list alone, cloning copies it, and nothing
// in it is tied to a thread. States are moved between threads and never shared.
unsafe impl Send for State {}

impl State {
    fn new(grammar: &SyntaxReference) -> State {
        State { parser: ParseState::new(grammar), scopes: ScopeStack::new() }
    }

    /// Continues after `line`, which must end with a line break.
    fn parse(&mut self, line: &str, mut colors: Option<&mut Line>) {
        // Errors come from flaws in a grammar. The rest of such a line stays plain.
        let Ok(steps) = self.parser.parse_line(line, &GRAMMARS) else { return };
        for (at, step) in steps {
            if let Some(colors) = &mut colors {
                push(colors, at, Kind::of(&self.scopes));
            }
            let _ = self.scopes.apply(&step);
        }
        if let Some(colors) = colors {
            push(colors, line.len() - 1, Kind::of(&self.scopes));
        }
    }
}

pub struct Highlighter {
    language: &'static str,
    text: Snapshot,
    /// The states before line 0, `CHUNK`, 2 × `CHUNK` and so on, as far as they are known.
    states: Vec<State>,
    /// Colors of the lines from `first` on.
    first: usize,
    lines: Vec<Line>,
    /// The lines whose colors are certain, and not a guess or from before an edit.
    exact: Range<usize>,
    /// The lines that are on screen.
    visible: Range<usize>,
    /// The lines in the minimap, which get their colors after those on screen.
    small: Range<usize>,
}

/// Work for another thread.
pub struct Job {
    language: &'static str,
    text: Snapshot,
    /// The state before line `from`, or none for that at the start of a text.
    state: Option<State>,
    from: usize,
    /// The lines to color. They start a chunk.
    lines: Range<usize>,
    guess: bool,
}

pub struct Done {
    language: &'static str,
    version: u64,
    guess: bool,
    /// The chunk that `states` begin with.
    chunk: usize,
    states: Vec<State>,
    colored: Option<(usize, Vec<Line>)>,
}

impl Highlighter {
    pub fn new(language: &'static str, text: Snapshot) -> Highlighter {
        Highlighter {
            language,
            text,
            states: vec![],
            first: 0,
            lines: vec![],
            exact: 0..0,
            visible: 0..0,
            small: 0..0,
        }
    }

    /// The colors of a line, as far as they are known.
    pub fn line(&self, line: usize) -> &[(usize, Kind)] {
        line.checked_sub(self.first).and_then(|i| self.lines.get(i)).map_or(&[], |l| l)
    }

    /// The colors of a line as if it was the only one. For a few lines, since this does not use another thread.
    pub fn alone(&self, line: &str) -> Line {
        // Before the first colors are there, the grammars may not even be loaded.
        let grammar =
            if self.lines.is_empty() || line.len() > MAX_LINE { None } else { grammar(self.language) };
        let mut colors = vec![];
        if let Some(grammar) = grammar {
            State::new(grammar).parse(&format!("{line}\n"), Some(&mut colors));
        }
        colors
    }

    /// Tells which lines are on screen.
    pub fn show(&mut self, visible: Range<usize>) {
        self.visible = visible;
    }

    /// Tells which lines are in the minimap.
    pub fn show_small(&mut self, lines: Range<usize>) {
        // With folded blocks it may reach farther than colors are kept, and those would be looked for forever.
        let far = KEPT / 2;
        let near = self.visible.start.saturating_sub(far)..self.visible.end + far;
        self.small = lines.start.clamp(near.start, near.end)..lines.end.clamp(near.start, near.end);
    }

    /// The part of some lines without certain colors.
    fn missing(&self, wanted: Range<usize>) -> Range<usize> {
        let exact = &self.exact;
        if exact.is_empty() || wanted.end < exact.start || exact.end < wanted.start {
            return wanted;
        }
        let start = if wanted.start < exact.start { wanted.start } else { exact.end };
        let end = if wanted.end > exact.end { wanted.end } else { exact.start };
        start..end.max(start)
    }

    fn covers(&self, lines: &Range<usize>) -> bool {
        self.first <= lines.start && lines.end <= self.first + self.lines.len()
    }

    /// What to do next. Only one job should run at a time.
    pub fn next_job(&self) -> Option<Job> {
        let count = self.text.rope().len_lines();
        if self.language == "plaintext" || self.text.len() > MAX_BYTES || count > MAX_LINES {
            return None;
        }
        let rows = self.visible.len();
        if rows == 0 {
            return None;
        }
        let around =
            |lines: &Range<usize>, by: usize| lines.start.saturating_sub(by)..(lines.end + by).min(count);
        let covered = self.covers(&around(&self.visible, 0));
        let margin = rows.min(MOST_AROUND);
        // More lines than are needed get colors, so that not every step of scrolling is work.
        let mut lines = if !self.missing(around(&self.visible, margin / 2)).is_empty() {
            self.missing(around(&self.visible, margin))
        } else if !self.missing(around(&self.small, 0)).is_empty() {
            self.missing(around(&self.small, MOST_AROUND))
        } else {
            return None;
        };
        let chunk = lines.start / CHUNK;
        lines.start = chunk * CHUNK;
        let known = self.states.len().saturating_sub(1).min(chunk);
        let guess = lines.start - known * CHUNK > NEAR && !covered;
        let (state, from) =
            if guess { (None, lines.start) } else { (self.states.get(known).cloned(), known * CHUNK) };
        Some(Job { language: self.language, text: self.text.clone(), state, from, lines, guess })
    }

    /// Takes over the result of a job, and says whether different colors can be shown.
    pub fn accept(&mut self, done: Done) -> bool {
        if done.version != self.text.version() || done.language != self.language {
            return false;
        }
        if !done.guess && done.chunk <= self.states.len() {
            let known = self.states.len() - done.chunk;
            self.states.extend(done.states.into_iter().skip(known));
        }
        let Some((first, lines)) = done.colored else { return false };
        self.merge(first, lines, done.guess);
        true
    }

    /// Puts new colors among those that are there. Without lines in between, only the new ones stay.
    fn merge(&mut self, first: usize, new: Vec<Line>, guess: bool) {
        let (range, old) = (first..first + new.len(), self.first..self.first + self.lines.len());
        if range.start > old.end || range.end < old.start {
            (self.first, self.lines) = (first, new);
        } else {
            let from = range.start.saturating_sub(old.start);
            let to = range.end.clamp(old.start, old.end) - old.start;
            self.lines.splice(from..to, new);
            self.first = old.start.min(range.start);
        }
        let touches = range.start <= self.exact.end && self.exact.start <= range.end;
        self.exact = match guess {
            true => 0..0,
            false if touches && !self.exact.is_empty() => {
                self.exact.start.min(range.start)..self.exact.end.max(range.end)
            }
            false => range,
        };
        // Whoever reads through a long file does not need all of its colors at the end.
        let start = self.visible.start.saturating_sub(KEPT).max(self.first);
        let end = (self.visible.end + KEPT).min(self.first + self.lines.len());
        if start < end {
            self.lines.truncate(end - self.first);
            self.lines.drain(..start - self.first);
            self.first = start;
            let exact = self.exact.start.max(start)..self.exact.end.min(end);
            self.exact = if exact.is_empty() { 0..0 } else { exact };
        }
    }

    /// Moves colors along with edits, whose ranges are in the text before them, in order.
    pub fn edited(&mut self, changes: &[Change], after: Snapshot) {
        let before = std::mem::replace(&mut self.text, after);
        let Some(first) = changes.first() else { return };
        let first = before.rope().byte_to_line(first.range.start);
        self.states.truncate(first / CHUNK + 1);
        // There may be thousands of changes, and only those among the lines with colors matter one by one.
        let count = before.rope().len_lines();
        let place = |line: usize| before.rope().line_to_byte(line.min(count));
        let start = place(self.first);
        let end = place(self.first + self.lines.len());
        let above = changes.partition_point(|change| change.range.end < start);
        let below = changes.partition_point(|change| change.range.start <= end);
        for change in changes[above..below.max(above)].iter().rev() {
            self.shift(change, &before);
        }
        if above > 0 {
            let moved = |at: usize, change: &Change| at + change.text.len() - change.range.len();
            let start = changes[..above].iter().fold(start, moved);
            self.first = self.text.rope().byte_to_line(start);
        }
        // What is above the first change stays as it is.
        let end = first.min(self.exact.end);
        self.exact =
            if self.lines.is_empty() || end <= self.exact.start { 0..0 } else { self.exact.start..end };
    }

    fn shift(&mut self, change: &Change, before: &Snapshot) {
        let place = |offset: usize| {
            let line = before.rope().byte_to_line(offset);
            (line, offset - before.rope().line_to_byte(line))
        };
        let (start, start_column) = place(change.range.start);
        let (end, end_column) = place(change.range.end);
        if change.text.len() > MAX_BYTES {
            // Counting its lines takes longer than starting over, and such a text has no colors anyway.
            return self.lines.clear();
        }
        let added = change.text.matches('\n').count();
        let Some(from) = start.checked_sub(self.first).filter(|_| added <= MAX_LINES) else {
            return self.lines.clear();
        };
        if from >= self.lines.len() {
            return;
        }
        let to = end - self.first;
        // What stays of the line where the change starts, and of that where it ends.
        let mut head: Line = vec![];
        for (end, kind) in &self.lines[from] {
            push(&mut head, (*end).min(start_column), *kind);
        }
        let last_line = change.text.rsplit('\n').next().unwrap_or_default().len();
        let column = if added == 0 { start_column + last_line } else { last_line };
        let mut tail: Line = vec![];
        for (end, kind) in self.lines.get(to).into_iter().flatten().filter(|(end, _)| *end > end_column) {
            tail.push((end - end_column + column, *kind));
        }
        let mut new = vec![head];
        if added > 0 {
            new.resize(added + 1, vec![]);
        }
        let last = new.last_mut().expect("at least one line");
        // New text looks like what is before it, which is right for most of what is typed.
        let kind = last.last().filter(|(end, _)| *end == start_column).map_or(Kind::Plain, |(_, kind)| *kind);
        push(last, column, kind);
        for (end, kind) in tail {
            push(last, end, kind);
        }
        let to = to.min(self.lines.len() - 1);
        self.lines.splice(from..=to, new);
    }
}

impl Job {
    pub fn run(self) -> Done {
        let Job { language, text, state, from, lines, guess } = self;
        let version = text.version();
        let chunk = from / CHUNK;
        let Some(grammar) = grammar(language) else {
            // An empty result for all lines keeps this from being tried again.
            let colored = Some((lines.start, vec![vec![]; lines.len()]));
            return Done { language, version, guess: false, chunk, states: vec![], colored };
        };
        let started = Instant::now();
        let mut state = state.unwrap_or_else(|| State::new(grammar));
        let mut states = vec![];
        let mut colored = vec![];
        let mut line = String::new();
        for index in from..lines.end {
            if index % CHUNK == 0 {
                states.push(state.clone());
                if index > from && index < lines.start && started.elapsed() > PATIENCE {
                    return Done { language, version, guess, chunk, states, colored: None };
                }
            }
            let visible = index >= lines.start;
            let mut colors = vec![];
            let content = text.rope().line(index);
            if content.len_bytes() <= MAX_LINE {
                line.clear();
                content.chunks().for_each(|part| line.push_str(part));
                line.truncate(line.trim_end_matches(['\n', '\r']).len());
                line.push('\n');
                state.parse(&line, visible.then_some(&mut colors));
            }
            if visible {
                colored.push(colors);
            }
        }
        Done { language, version, guess, chunk, states, colored: Some((lines.start, colored)) }
    }
}

#[cfg(test)]
mod tests;
