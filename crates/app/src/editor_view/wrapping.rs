//! Rows of long lines, which go on below when words are wrapped. Only lines on the way are looked at, so
//! that large files stay fast.

use std::ops::Range;

use editor::{DisplayLine, Motion};
use gpui::{Font, IndentAdjustment, LineFragment, Pixels, ShapedLine, TextRun, Window, px};
use text::Snapshot;

use super::EditorView;
use crate::theme;

/// A part of a line that is drawn as one row.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    /// Bytes of the displayed line.
    pub(super) shown: Range<usize>,
    /// Rows below the first start under the text of the line, not under its spaces.
    pub(super) indent: Pixels,
    pub(super) is_last: bool,
}

/// How lines break in the width of the last frame.
pub(super) struct Wrapping<'a> {
    window: &'a Window,
    text: Snapshot,
    width: Pixels,
    font: Font,
    font_size: Pixels,
    /// The width of a space.
    space: Pixels,
    tab_size: usize,
}

impl EditorView {
    /// `None` while lines are not wrapped, or before the first frame.
    pub(super) fn wrapping<'a>(&self, window: &'a Window) -> Option<Wrapping<'a>> {
        let mut wrapping = Wrapping {
            window,
            text: self.editor.snapshot(),
            width: self.wrap_width?,
            font: theme::code_font(),
            font_size: px(self.font_size() * self.zoom),
            space: px(0.),
            tab_size: self.editor.tab_size,
        };
        wrapping.space = wrapping.shape(" ".into()).width();
        Some(wrapping)
    }
}

impl Wrapping<'_> {
    fn shape(&self, text: String) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: self.font.clone(),
            color: theme::text().into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.window.text_system().shape_line(text.into(), self.font_size, &[run], None)
    }

    fn count(&self) -> usize {
        self.text.rope().len_lines()
    }

    fn display(&self, line: usize) -> DisplayLine {
        let content = self.text.rope().line(line).to_string();
        DisplayLine::new(content.trim_end_matches(['\n', '\r']), self.tab_size)
    }

    /// Breaks do not depend on colors, so they stay when those arrive.
    pub(super) fn rows(&self, display: &DisplayLine) -> Vec<Row> {
        let mut rows = vec![];
        let (mut start, mut indent) = (0, px(0.));
        // Letters are at most this wide in most fonts, so short lines need no closer look.
        if self.space * 2. * display.text.len() as f32 > self.width {
            let mut wrapper = self.window.text_system().line_wrapper(self.font.clone(), self.font_size);
            let fragments = [LineFragment::text(&display.text)];
            for end in wrapper.wrap_line(&fragments, self.width, IndentAdjustment::ExtraColumns(0)) {
                // Not within the spaces of a tab.
                let at = display.to_display(display.from_display(end.ix));
                if at > start && at < display.text.len() {
                    rows.push(Row { shown: start..at, indent, is_last: false });
                    (start, indent) = (at, self.space * end.next_indent as f32);
                }
            }
        }
        rows.push(Row { shown: start..display.text.len(), indent, is_last: true });
        rows
    }

    /// How many rows a line has.
    pub(super) fn height(&self, line: usize) -> usize {
        self.rows(&self.display(line)).len()
    }

    /// The row in its line that shows an offset.
    fn row_at(rows: &[Row], display: usize) -> usize {
        rows.partition_point(|row| row.shown.start <= display).saturating_sub(1)
    }

    /// Where an offset is, as `EditorView::top` counts.
    pub(super) fn place(&self, offset: usize) -> f64 {
        let line = self.text.rope().byte_to_line(offset);
        let display = self.display(line);
        let rows = self.rows(&display);
        let row = Self::row_at(&rows, display.to_display(offset - self.text.rope().line_to_byte(line)));
        line as f64 + row as f64 / rows.len() as f64
    }

    /// Goes a number of rows down, or up if it is negative, from the first row to the last.
    pub(super) fn moved(&self, from: f64, by: f64) -> f64 {
        let last = self.count() - 1;
        let mut line = (from.max(0.) as usize).min(last);
        let mut height = self.height(line) as f64;
        let mut row = (from - line as f64).clamp(0., 1.) * height + by;
        while row < 0. && line > 0 {
            line -= 1;
            height = self.height(line) as f64;
            row += height;
        }
        while row >= height && line < last {
            row -= height;
            line += 1;
            height = self.height(line) as f64;
        }
        line as f64 + row.clamp(0., height) / height
    }

    /// About how many rows the text has. Counting them would take too long in large files.
    pub(super) fn estimate(&self) -> f32 {
        self.count() as f32 + self.text.len() as f32 * (self.space / self.width)
    }

    /// Moves a cursor by rows instead of lines, or returns `None` if the motion is not about them. `goal` is
    /// the column that moving up and down tries to keep.
    pub(super) fn go(
        &self,
        offset: usize,
        motion: Motion,
        goal: Option<usize>,
    ) -> Option<(usize, Option<usize>)> {
        let rope = self.text.rope();
        let mut line = rope.byte_to_line(offset);
        let start = rope.line_to_byte(line);
        let mut display = self.display(line);
        let mut rows = self.rows(&display);
        let at = display.to_display(offset - start);
        let mut row = Self::row_at(&rows, at);
        let (down, by) = match motion {
            Motion::Up(by) => (false, by),
            Motion::Down(by) => (true, by),
            // Once more goes to the start or end of the line.
            Motion::LineStart if row > 0 && at > rows[row].shown.start => {
                return Some((start + display.from_display(rows[row].shown.start), None));
            }
            Motion::LineEnd if !rows[row].is_last => {
                let end = display.before(rows[row].shown.end);
                return (at < end).then(|| (start + display.from_display(end), None));
            }
            _ => return None,
        };
        let goal = goal.unwrap_or_else(|| {
            let shown = &rows[row];
            let before = self.shape(display.text[shown.shown.start..at].to_owned()).width();
            ((shown.indent + before) / self.space).round() as usize
        });
        let is_end = if down { line + 1 == self.count() && rows[row].is_last } else { line + row == 0 };
        if is_end {
            return Some((if down { self.text.len() } else { 0 }, None));
        }
        for _ in 0..by {
            if down && row + 1 < rows.len() {
                row += 1;
            } else if !down && row > 0 {
                row -= 1;
            } else if down && line + 1 < self.count() || !down && line > 0 {
                line = if down { line + 1 } else { line - 1 };
                display = self.display(line);
                rows = self.rows(&display);
                row = if down { 0 } else { rows.len() - 1 };
            } else {
                break;
            }
        }
        let row = &rows[row];
        let shaped = self.shape(display.text[row.shown.clone()].to_owned());
        let index = closest(&shaped, &display, row, self.space * goal as f32);
        Some((rope.line_to_byte(line) + display.from_display(index), Some(goal)))
    }
}

/// The place in a displayed line that is nearest to `x` in one of its rows. The end of a row that goes on is
/// the start of the next one, so there it is the letter before.
pub(super) fn closest(shaped: &ShapedLine, display: &DisplayLine, row: &Row, x: Pixels) -> usize {
    // A placeholder is longer than the empty text it stands for.
    let index = (row.shown.start + shaped.closest_index_for_x(x - row.indent)).min(row.shown.end);
    if index == row.shown.end && !row.is_last { display.before(index).max(row.shown.start) } else { index }
}
