//! Rows of long lines, which go on below when words are wrapped. Only lines on the way are looked at, so
//! that large files stay fast.

use std::{cell::RefCell, collections::VecDeque, ops::Range, rc::Rc};

use editor::{DisplayLine, Motion, line_range};
use gpui::{
    App, Font, IndentAdjustment, LineFragment, Pixels, ShapedLine, TextRun, Window, WindowTextSystem, px,
};
use text::Snapshot;

use super::{EditorView, folds::Hidden};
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
pub(super) struct Wrapping {
    fonts: Rc<WindowTextSystem>,
    text: Snapshot,
    width: Pixels,
    font: Font,
    font_size: Pixels,
    /// The width of a space.
    space: Pixels,
    tab_size: usize,
    /// The lines that are not shown.
    hidden: Rc<Hidden>,
    known: Known,
}

type Known = Rc<RefCell<VecDeque<KnownRows>>>;

/// Shorter lines break faster than they are looked up.
const LONG: usize = 500;
/// How many long lines are remembered.
const MOST_KNOWN: usize = 8;

/// The rows of a long line, which are wanted several times for each frame.
pub(super) struct KnownRows {
    display: DisplayLine,
    width: Pixels,
    font: Font,
    font_size: Pixels,
    rows: Vec<Row>,
}

/// Where the lines of a cell start, in rows. A cell is as high as its text, so its rows have to be counted,
/// but only as far as somebody looks.
pub(super) struct CellRows {
    version: u64,
    width: Pixels,
    font: Font,
    font_size: Pixels,
    tab_size: usize,
    /// One more than there are lines, once all are counted.
    starts: Vec<usize>,
}

impl EditorView {
    /// The starts of the lines up to a row. Lines must be wrapped.
    pub(super) fn cell_rows(&mut self, until: usize, window: &Window) -> &[usize] {
        let Some(wrapping) = self.wrapping(window) else { return &[0] };
        let version = self.editor.buffer().version();
        let known = self.cell_rows.take().filter(|known| {
            known.version == version
                && known.width == wrapping.width
                && known.font == wrapping.font
                && known.font_size == wrapping.font_size
                && known.tab_size == wrapping.tab_size
        });
        let mut starts = known.map_or_else(|| vec![0], |known| known.starts);
        while let Some(&last) = starts.last()
            && last < until
            && starts.len() <= wrapping.count()
        {
            starts.push(last + wrapping.height(starts.len() - 1));
        }
        let Wrapping { width, font, font_size, tab_size, .. } = wrapping;
        &self.cell_rows.insert(CellRows { version, width, font, font_size, tab_size, starts }).starts
    }

    /// The height of a cell with wrapped lines.
    pub(super) fn cell_height(&mut self, width: Pixels, window: &Window) -> Pixels {
        self.wrap_width = Some(Self::cell_wrap_width(width));
        let rows = self.cell_rows(usize::MAX, window).last().copied().unwrap_or(1);
        self.line_height() * rows as f32
    }

    /// Cells have no scroll bar and no line numbers, only some space on both sides.
    pub(super) fn cell_wrap_width(width: Pixels) -> Pixels {
        (width - px(10.)).max(px(40.))
    }

    /// Whether a cell has more rows than that. `width` counts until it was drawn once.
    pub fn is_higher_than(&mut self, rows: usize, width: Pixels, window: &Window) -> bool {
        if !self.word_wrap {
            return self.editor.snapshot().rope().len_lines() > rows;
        }
        self.wrap_width.get_or_insert(Self::cell_wrap_width(width));
        self.cell_rows(rows + 1, window).last().is_some_and(|last| *last > rows)
    }

    /// The row of the cursor, counted from the start of a cell.
    pub(super) fn cursor_row(&mut self, window: &Window) -> usize {
        let head = self.editor.newest().head;
        let line = self.editor.snapshot().rope().byte_to_line(head);
        let Some((row, _)) = self.wrapping(window).map(|w| w.row_of(head)) else { return line };
        self.cell_rows(usize::MAX, window).get(line).copied().unwrap_or(0) + row
    }

    /// Whether the only cursor is in the last row, or in the first.
    pub fn is_at_edge(&self, down: bool, window: &Window) -> bool {
        let [only] = self.editor.selections() else { return false };
        let text = self.editor.snapshot();
        let edge = if down { text.rope().len_lines() - 1 } else { 0 };
        text.rope().byte_to_line(only.head) == edge
            && self.wrapping(window).is_none_or(|wrapping| {
                let (row, height) = wrapping.row_of(only.head);
                if down { row + 1 == height } else { row == 0 }
            })
    }

    /// `None` while lines are not wrapped, or before the first frame.
    pub(super) fn wrapping(&self, window: &Window) -> Option<Wrapping> {
        let look = self.look()?;
        let known = self.known_rows.clone();
        let hidden = self.folds.hidden.clone();
        Some(look.wrapping(self.editor.snapshot(), window.text_system().clone(), hidden, known))
    }

    /// The same for a text that is not here yet, on any thread.
    pub(super) fn wrapping_elsewhere(
        &self,
        cx: &App,
    ) -> Option<impl Fn(Snapshot) -> Wrapping + Send + Sync + use<>> {
        let (look, fonts) = (self.look()?, cx.text_system().clone());
        Some(move |text| {
            let fonts = Rc::new(WindowTextSystem::new(fonts.clone()));
            // Which lines are folded there is not known. A cursor that gets into such a block opens it.
            look.wrapping(text, fonts, Rc::default(), Rc::default())
        })
    }

    fn look(&self) -> Option<Look> {
        Some(Look {
            width: self.wrap_width?,
            font: theme::code_font(),
            font_size: px(self.font_size() * self.zoom),
            tab_size: self.editor.tab_size,
        })
    }
}

/// What decides where lines break.
struct Look {
    width: Pixels,
    font: Font,
    font_size: Pixels,
    tab_size: usize,
}

impl Look {
    fn wrapping(
        &self,
        text: Snapshot,
        fonts: Rc<WindowTextSystem>,
        hidden: Rc<Hidden>,
        known: Known,
    ) -> Wrapping {
        let &Self { width, font_size, tab_size, .. } = self;
        let font = self.font.clone();
        let space = px(0.);
        let mut wrapping = Wrapping { fonts, text, width, font, font_size, space, tab_size, hidden, known };
        wrapping.space = wrapping.shape(" ".into()).width();
        wrapping
    }
}

impl Wrapping {
    fn shape(&self, text: String) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: self.font.clone(),
            color: theme::text().into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.fonts.shape_line(text.into(), self.font_size, &[run], None)
    }

    fn count(&self) -> usize {
        self.text.rope().len_lines()
    }

    /// The last line that is shown.
    pub(super) fn last(&self) -> usize {
        let last = self.count() - 1;
        self.hidden.around(last).map_or(last, |range| range.start - 1)
    }

    fn display(&self, line: usize) -> DisplayLine {
        let content = self.text.rope().line(line).to_string();
        DisplayLine::new(content.trim_end_matches(['\n', '\r']), self.tab_size)
    }

    /// Breaks do not depend on colors, so they stay when those arrive.
    pub(super) fn rows(&self, display: &DisplayLine) -> Vec<Row> {
        if display.text.len() < LONG {
            return self.find_rows(display);
        }
        let mut known = self.known.borrow_mut();
        let is_it = |known: &KnownRows| {
            known.width == self.width
                && known.font_size == self.font_size
                && known.font == self.font
                && known.display == *display
        };
        if let Some(found) = known.iter().find(|known| is_it(known)) {
            return found.rows.clone();
        }
        let rows = self.find_rows(display);
        known.truncate(MOST_KNOWN - 1);
        known.push_front(KnownRows {
            display: display.clone(),
            width: self.width,
            font: self.font.clone(),
            font_size: self.font_size,
            rows: rows.clone(),
        });
        rows
    }

    fn find_rows(&self, display: &DisplayLine) -> Vec<Row> {
        let mut rows = vec![];
        let (mut start, mut indent) = (0, px(0.));
        // Letters are at most this wide in most fonts, so short lines need no closer look.
        if self.space * 2. * display.text.len() as f32 > self.width {
            let mut wrapper = self.fonts.line_wrapper(self.font.clone(), self.font_size);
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

    /// The row in its line that shows an offset of the text, and how many that line has.
    fn row_of(&self, offset: usize) -> (usize, usize) {
        let line = self.text.rope().byte_to_line(offset);
        let display = self.display(line);
        let rows = self.rows(&display);
        let row = Self::row_at(&rows, display.to_display(offset - self.text.rope().line_to_byte(line)));
        (row, rows.len())
    }

    /// Where an offset is, as `EditorView::top` counts.
    pub(super) fn place(&self, offset: usize) -> f64 {
        let (row, height) = self.row_of(offset);
        self.text.rope().byte_to_line(offset) as f64 + row as f64 / height as f64
    }

    /// Goes a number of rows down, or up if it is negative, from the first row to the last.
    pub(super) fn moved(&self, from: f64, by: f64) -> f64 {
        let last = self.last();
        let mut line = (from.max(0.) as usize).min(last);
        let mut height = self.height(line) as f64;
        let mut row = (from - line as f64).clamp(0., 1.) * height + by;
        while row < 0. && line > 0 {
            line = self.hidden.previous(line);
            height = self.height(line) as f64;
            row += height;
        }
        while row >= height && line < last {
            row -= height;
            line = self.hidden.next(line);
            height = self.height(line) as f64;
        }
        line as f64 + row.clamp(0., height) / height
    }

    /// About how many rows the text has. Counting them would take too long in large files.
    pub(super) fn estimate(&self) -> f32 {
        let shown = (self.count() - self.hidden.total().min(self.count() - 1)) as f32;
        shown + self.text.len() as f32 * (shown / self.count() as f32) * (self.space / self.width)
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
        let last = self.last();
        let is_end = if down { line == last && rows[row].is_last } else { line + row == 0 };
        if is_end {
            return Some((if down { line_range(&self.text, last).end } else { 0 }, None));
        }
        for _ in 0..by {
            if down && row + 1 < rows.len() {
                row += 1;
            } else if !down && row > 0 {
                row -= 1;
            } else if down && line < last || !down && line > 0 {
                line = if down { self.hidden.next(line) } else { self.hidden.previous(line) };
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
