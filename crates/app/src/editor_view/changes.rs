//! What differs from the last commit: marks beside the lines, going between them, and texts that show both.

use std::{ops::Range, time::Duration};

use editor::{Editor, Selection};
use gpui::{AppContext, Bounds, Context, PaintQuad, Pixels, Rgba, fill, point, px, size};
use text::{Author, Snapshot};

use super::{AT_ONCE, EditorView, element::DrawnLine, guides::Area};
use crate::{
    git::lines::{self, Comparison, Hunk, Side},
    theme,
};

/// Comparing larger texts after each key would keep the processor busy.
pub const MOST: usize = 10 * AT_ONCE;

/// Large texts are compared this much later, and not after every key.
const PAUSE: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Changes {
    /// The text in the last commit.
    committed: Option<Snapshot>,
    /// Counts these texts, so that late results about another one are ignored.
    generation: usize,
    /// What differs from it, in a version of the text.
    hunks: (Option<u64>, Vec<Hunk>),
    comparing: bool,
    /// What the lines are, if this shows two texts in one.
    sides: Vec<(Side, usize)>,
}

/// The lines that a selection is in.
fn lines_of(editor: &Editor) -> Range<usize> {
    let text = editor.snapshot();
    let range = editor.newest().range();
    text.rope().byte_to_line(range.start)..text.rope().byte_to_line(range.end) + 1
}

/// Goes to the next of these lines, or starts over.
fn step(editor: &mut Editor, starts: &[usize], forward: bool) {
    let here = editor.snapshot().rope().byte_to_line(editor.newest().head);
    let next = match forward {
        true => starts.iter().find(|line| **line > here).or(starts.first()),
        false => starts.iter().rfind(|line| **line < here).or(starts.last()),
    };
    if let Some(line) = next {
        editor.go_to_line(*line, 0);
    }
}

impl EditorView {
    /// Marks from now on what differs from this text, or nothing.
    pub fn set_committed(&mut self, text: Option<Snapshot>, cx: &mut Context<Self>) {
        let is_same = match (&text, &self.changes.committed) {
            (Some(new), Some(old)) => new.rope() == old.rope(),
            (new, old) => new.is_none() && old.is_none(),
        };
        if is_same {
            return;
        }
        self.changes.generation += 1;
        self.changes.hunks.0 = None;
        if text.is_none() {
            self.changes.hunks.1.clear();
        }
        self.changes.committed = text;
        cx.notify();
    }

    /// Whether the text was in the last commit.
    pub fn is_committed(&self) -> bool {
        self.changes.committed.is_some()
    }

    pub fn has_changes(&self) -> bool {
        !self.changes.hunks.1.is_empty() || !self.changes.sides.is_empty()
    }

    /// What differs from the last commit, as far as that is known.
    pub fn hunks(&self) -> &[Hunk] {
        &self.changes.hunks.1
    }

    /// Looks for what differs, in the background, if the text is another one than before.
    pub(super) fn find_changes(&mut self, cx: &mut Context<Self>) {
        let text = self.editor.snapshot();
        let version = Some(text.version());
        if self.changes.comparing || self.changes.hunks.0 == version {
            return;
        }
        let Some(committed) = self.changes.committed.clone() else { return };
        if text.len().max(committed.len()) > MOST {
            self.changes.hunks = (version, vec![]);
            return;
        }
        self.changes.comparing = true;
        let generation = self.changes.generation;
        let is_large = text.len().max(committed.len()) > AT_ONCE;
        cx.spawn(async move |this, cx| {
            if is_large {
                cx.background_executor().timer(PAUSE).await;
            }
            let Ok(text) = this.read_with(cx, |this, _| this.editor.snapshot()) else { return };
            let version = Some(text.version());
            let comparing = cx.background_spawn(async move { lines::compare(&committed, &text) });
            let hunks = comparing.await;
            let _ = this.update(cx, |this, cx| {
                this.changes.comparing = false;
                if this.changes.generation == generation {
                    this.changes.hunks = (version, hunks);
                }
                // The next frame looks again if somebody typed on.
                cx.notify();
            });
        })
        .detach();
    }

    /// Goes to the next place that differs from the last commit, or the one before.
    pub fn step_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !self.changes.sides.is_empty() {
            let is_changed = |line: usize| self.changes.sides[line].0 != Side::Both;
            let all = 0..self.changes.sides.len();
            let starts = all.filter(|line| is_changed(*line) && (*line == 0 || !is_changed(line - 1)));
            let starts: Vec<_> = starts.collect();
            return self.update(cx, |e| {
                step(e, &starts, forward);
                vec![]
            });
        }
        let Some(committed) = self.changes.committed.clone() else { return };
        // The marks may be those of a moment ago.
        let is_large = self.editor.buffer().len() > AT_ONCE;
        let go = move |e: &mut Editor| {
            let hunks = lines::compare(&committed, &e.snapshot());
            step(e, &hunks.iter().map(|hunk| hunk.new.start).collect::<Vec<_>>(), forward);
            vec![]
        };
        self.run(go, is_large, cx);
    }

    /// Brings back the lines of the last commit where the cursor or the selection is.
    pub fn undo_change(&mut self, cx: &mut Context<Self>) {
        let Some(committed) = self.changes.committed.clone().filter(|_| !self.read_only) else { return };
        let is_large = self.editor.buffer().len() > AT_ONCE;
        let undo = move |e: &mut Editor| {
            let edits = lines::undoing(&committed, &e.snapshot(), &lines_of(e), e.line_break());
            // The selection was about what is gone.
            let start = edits.first().map(|edit| edit.range.start);
            let changes = e.apply(Author::User, edits).unwrap_or_default();
            if let Some(start) = start {
                e.select(vec![Selection::cursor(start)]);
            }
            changes
        };
        self.seal();
        self.run(undo, is_large, cx);
    }

    /// Shows two texts in one, where nothing can be changed.
    pub fn show_comparison(&mut self, both: Comparison, language: &'static str, cx: &mut Context<Self>) {
        if both.lines == self.changes.sides && both.text == self.text() {
            return;
        }
        let is_first = self.changes.sides.is_empty();
        let line = self.editor.position().line;
        self.set_content(&both.text, cx);
        self.set_language(language, cx);
        self.pair = Default::default();
        self.read_only = true;
        self.changes.sides = both.lines;
        if is_first {
            // The cursor is in line 0, which may be the first that differs.
            if self.side(0).is_none_or(|(side, _)| side == Side::Both) {
                self.step_change(true, cx);
            }
        } else {
            self.editor.go_to_line(line, 0);
        }
    }

    pub fn sides(&self) -> &[(Side, usize)] {
        &self.changes.sides
    }

    fn side(&self, line: usize) -> Option<(Side, usize)> {
        self.changes.sides.get(line).copied()
    }

    /// The line of the new text that the cursor is at.
    pub fn compared_line(&self) -> Option<usize> {
        let sides = self.changes.sides.get(self.editor.position().line..)?;
        let next = sides.iter().find(|(side, _)| *side != Side::Old);
        next.or(self.changes.sides.last()).map(|(_, line)| *line)
    }

    /// The number of a line, which in a comparison is that in the text it comes from.
    pub(super) fn line_name(&self, line: usize) -> Option<String> {
        if self.changes.sides.is_empty() {
            return None;
        }
        Some(self.side(line).map_or(String::new(), |(side, line)| {
            let sign = match side {
                Side::Both => " ",
                Side::Old => "−",
                Side::New => "+",
            };
            format!("{} {sign}", line + 1)
        }))
    }

    /// How many letters go behind a line's number.
    pub(super) fn sign_width(&self) -> usize {
        if self.changes.sides.is_empty() { 0 } else { 2 }
    }

    /// Marks beside the lines on screen, or behind them in a comparison.
    pub(super) fn change_quads(&self, lines: &[DrawnLine], area: &Area) -> Vec<PaintQuad> {
        if !self.has_changes() || self.single_line {
            return vec![];
        }
        let text = self.editor.snapshot();
        let rope = text.rope();
        // Between the numbers and the text, or else at the edge.
        let x = if self.line_numbers {
            area.text_left - self.fold_room() - px(11.)
        } else {
            area.bounds.left() + px(1.)
        };
        let bar = |y: Pixels, height: Pixels, width: f32, color: Rgba| {
            fill(Bounds::new(point(x, y), size(px(width), height)), color).corner_radii(px(1.))
        };
        let mut quads = vec![];
        for (row, drawn) in lines.iter().enumerate() {
            let line = rope.byte_to_line(drawn.start());
            let y = area.y(row);
            match self.side(line).map(|(side, _)| side) {
                Some(side @ (Side::Old | Side::New)) => {
                    let color = if side == Side::Old { theme::removed() } else { theme::added() };
                    let whole = size(area.bounds.size.width, area.line_height);
                    let behind = Bounds::new(point(area.bounds.left(), y), whole);
                    quads.push(fill(behind, Rgba { a: 0.16, ..color }));
                    continue;
                }
                Some(Side::Both) => continue,
                None => {}
            }
            let hunks = self.hunks();
            let at = hunks.partition_point(|hunk| hunk.new.end < line);
            for hunk in hunks[at..].iter().take_while(|hunk| hunk.new.start <= line + 1) {
                if hunk.new.contains(&line) {
                    let color = if hunk.old.is_empty() { theme::added() } else { theme::changed() };
                    quads.push(bar(y, area.line_height, 3., color));
                } else if hunk.new.is_empty() {
                    // Between two lines, where others were. Below the last one if there is no other.
                    let is_first_row = drawn.is_first_row();
                    let is_end = line + 1 == rope.len_lines() && hunk.new.start == line + 1;
                    if hunk.new.start == line && is_first_row || is_end {
                        let y = if is_end { y + area.line_height } else { y };
                        quads.push(bar(y - px(2.), px(4.), 9., theme::removed()));
                    }
                }
            }
        }
        quads
    }

    /// The same in the small picture of the text: lines that are not there have a mark at the next one.
    pub(super) fn changed_lines(&self, shown: &Range<usize>) -> Vec<(usize, Rgba)> {
        if !self.changes.sides.is_empty() {
            let sides = shown.clone().filter_map(|line| Some((line, self.side(line)?.0)));
            let colored = sides.filter_map(|(line, side)| match side {
                Side::Both => None,
                Side::Old => Some((line, theme::removed())),
                Side::New => Some((line, theme::added())),
            });
            return colored.collect();
        }
        let hunks = self.hunks();
        let from = hunks.partition_point(|hunk| hunk.new.end < shown.start);
        let hunks = hunks[from..].iter().take_while(|hunk| hunk.new.start < shown.end);
        let lines = hunks.flat_map(|hunk| {
            let (lines, color) = match (hunk.old.is_empty(), hunk.new.is_empty()) {
                (_, true) => (hunk.new.start..hunk.new.start + 1, theme::removed()),
                (true, _) => (hunk.new.clone(), theme::added()),
                _ => (hunk.new.clone(), theme::changed()),
            };
            (lines.start.max(shown.start)..lines.end.min(shown.end)).map(move |line| (line, color))
        });
        lines.collect()
    }
}
