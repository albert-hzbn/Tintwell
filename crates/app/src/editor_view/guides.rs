//! What can be shown besides the text: whitespace, indentation, a ruler, brackets that belong together, and
//! other places with the selected text.

use std::ops::Range;

use editor::Selection;
use gpui::{Bounds, PaintQuad, Pixels, Rgba, fill, point, px, size};
use text::Snapshot;

use super::{EditorView, element::DrawnLine};
use crate::theme;

/// How the cursor looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    #[default]
    Line,
    Block,
    Underline,
}

/// What a text shows besides its letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Looks {
    /// Numbers count from the line with the cursor, which has its own.
    pub relative_numbers: bool,
    pub whitespace: bool,
    /// Lines that show how far the text is indented.
    pub guides: bool,
    /// The column with a line from top to bottom. 0 is none.
    pub ruler: usize,
    pub cursor: CursorShape,
    /// The line with the cursor is on another ground.
    pub current_line: bool,
    /// Marks the bracket at the cursor and its partner.
    pub brackets: bool,
    /// Marks other places with the selected text.
    pub same_text: bool,
    /// A small picture of the text beside the scroll bar.
    pub minimap: bool,
    /// The first lines of the blocks at the top of the view stay there.
    pub headers: bool,
    /// Colors that are written as `#86a5ff` are shown below the letters.
    pub color_marks: bool,
    pub blinking: bool,
    /// Lines that stay in view above and below the cursor.
    pub margin: usize,
    /// The last line can be scrolled to the top.
    pub past_end: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Looks {
            guides: true,
            brackets: true,
            same_text: true,
            minimap: true,
            headers: true,
            color_marks: true,
            ..Looks::plain()
        }
    }
}

impl Looks {
    /// For fields, cells and what programs have printed.
    pub fn plain() -> Self {
        Looks {
            relative_numbers: false,
            whitespace: false,
            guides: false,
            ruler: 0,
            cursor: CursorShape::Line,
            current_line: true,
            brackets: false,
            same_text: false,
            minimap: false,
            headers: false,
            color_marks: false,
            blinking: false,
            margin: 0,
            past_end: true,
        }
    }
}

/// Where the brackets at the cursor are, as far as they were looked for.
#[derive(Default)]
pub(super) struct Pair {
    /// The version of the text and the place of the cursor.
    known: Option<(u64, Selection)>,
    found: Option<(usize, usize)>,
}

/// Where the text is on screen.
pub(super) struct Area {
    pub bounds: Bounds<Pixels>,
    /// Where the text starts, which may be left of what can be seen.
    pub origin: Pixels,
    pub text_left: Pixels,
    /// Rows between the first line and the top.
    pub above: f64,
    pub line_height: Pixels,
    /// The width of a letter.
    pub letter: Pixels,
}

impl Area {
    pub fn y(&self, row: usize) -> Pixels {
        self.bounds.top() + self.line_height * (row as f64 - self.above) as f32
    }

    /// A line from top to bottom of one row.
    fn upright(&self, x: Pixels, row: usize) -> Bounds<Pixels> {
        Bounds::new(point(x, self.y(row)), size(px(1.), self.line_height))
    }
}

impl EditorView {
    /// Looks for the brackets at the cursor, if it moved or the text changed.
    pub(super) fn find_pair(&mut self) {
        let now = Some((self.editor.buffer().version(), self.editor.newest()));
        if self.looks.brackets && self.pair.known != now {
            self.pair = Pair { known: now, found: self.editor.bracket_pair() };
        }
    }

    /// Parts of the drawn text that get another ground.
    pub(super) fn marked_ranges(&self, lines: &[DrawnLine]) -> Vec<(Range<usize>, Rgba)> {
        let mut marked = vec![];
        if let Some((one, other)) = self.pair.found.filter(|_| self.looks.brackets) {
            marked.extend([one, other].map(|at| (at..at + 1, theme::hover_strong())));
        }
        let selected = self.editor.newest().range();
        // Matches of a search are marked in the same way.
        if !self.looks.same_text || !(2..=200).contains(&selected.len()) || !self.matches.is_empty() {
            return marked;
        }
        let text = self.editor.snapshot();
        let wanted = text.rope().byte_slice(selected).to_string();
        if wanted.contains('\n') || wanted.trim().is_empty() {
            return marked;
        }
        let taken: Vec<_> = self.editor.selections().iter().map(Selection::range).collect();
        for (start, content) in whole_lines(&text, lines) {
            let found = content.match_indices(&wanted).map(|(at, _)| start + at..start + at + wanted.len());
            let others = found.filter(|range| !taken.contains(range));
            marked.extend(others.map(|range| (range, theme::hover_strong())));
        }
        marked
    }

    /// The lines behind the text.
    pub(super) fn guides(&self, lines: &[DrawnLine], area: &Area) -> Vec<PaintQuad> {
        let mut quads = vec![];
        if self.looks.ruler > 0 {
            let x = area.origin + area.letter * self.looks.ruler as f32;
            let whole = Bounds::new(point(x, area.bounds.top()), size(px(1.), area.bounds.size.height));
            quads.push(fill(whole, theme::border()));
        }
        if self.looks.guides {
            let (widths, step) = (indentations(lines), self.editor.tab_size.max(1));
            let own = own_guide(&widths, self.cursor_index(lines), step);
            for (row, width) in widths.into_iter().enumerate() {
                for column in (0..width).step_by(step) {
                    let x = area.origin + area.letter * column as f32;
                    let is_own = own.as_ref().is_some_and(|(at, rows)| *at == column && rows.contains(&row));
                    let color = if is_own { theme::line_number() } else { theme::border() };
                    quads.push(fill(area.upright(x, row), color));
                }
            }
        }
        quads
    }

    /// The row with the cursor.
    fn cursor_index(&self, lines: &[DrawnLine]) -> Option<usize> {
        let head = self.editor.newest().head;
        let row = lines.partition_point(|line| line.start() <= head).checked_sub(1)?;
        (head <= lines[row].whole().end).then_some(row)
    }

    /// Dots for spaces and lines for tabs.
    pub(super) fn whitespace(&self, lines: &[DrawnLine], area: &Area) -> Vec<PaintQuad> {
        let mut quads = vec![];
        if !self.looks.whitespace {
            return quads;
        }
        let text = self.editor.snapshot();
        let (left, right) = (area.text_left - area.origin, area.bounds.right() - area.origin);
        for (row, line) in lines.iter().enumerate() {
            // Only what is in view, since lines may be long.
            let shown = line.offset(left)..line.offset(right).min(text.len());
            if shown.is_empty() {
                continue;
            }
            let middle = area.y(row) + area.line_height / 2.;
            let mut at = shown.start;
            for c in text.rope().byte_slice(shown).chars() {
                let mark = match c {
                    ' ' => Some((line.x(at) + area.letter / 2. - px(1.), px(2.), px(2.))),
                    '\t' => Some((line.x(at) + px(2.), line.x(at + 1) - line.x(at) - px(4.), px(1.))),
                    _ => None,
                };
                if let Some((x, width, height)) = mark {
                    let place = point(area.origin + x, middle - height / 2.);
                    quads.push(fill(Bounds::new(place, size(width, height)), theme::line_number()));
                }
                at += c.len_utf8();
            }
        }
        quads
    }

    /// The cursor at a place of a row.
    pub(super) fn cursor_quad(&self, at: usize, line: &DrawnLine, row: usize, area: &Area) -> PaintQuad {
        let place = point(area.origin + line.x(at), area.y(row));
        let text = self.editor.snapshot();
        let under = text.rope().get_char(text.rope().byte_to_char(at));
        // At the end of a line there is nothing under it.
        let width = under.map_or(px(0.), |c| line.x(at + c.len_utf8()) - line.x(at));
        let width = if width > px(0.) { width } else { area.letter };
        let color = theme::cursor();
        match self.looks.cursor {
            CursorShape::Line => {
                fill(Bounds::new(place, size(px(2.), area.line_height)), color).corner_radii(px(1.))
            }
            // The letter shows through.
            CursorShape::Block => {
                fill(Bounds::new(place, size(width, area.line_height)), Rgba { a: 0.5 * color.a, ..color })
            }
            CursorShape::Underline => {
                let place = point(place.x, place.y + area.line_height - px(2.));
                fill(Bounds::new(place, size(width, px(2.))), color)
            }
        }
    }
}

/// Each line that is at least partly drawn, once, with where it starts.
pub(super) fn whole_lines(text: &Snapshot, lines: &[DrawnLine]) -> Vec<(usize, String)> {
    let mut whole: Vec<(usize, String)> = vec![];
    for line in lines {
        let shown = line.whole();
        if whole.last().is_none_or(|(start, _)| *start != shown.start) {
            whole.push((shown.start, text.rope().byte_slice(shown).to_string()));
        }
    }
    whole
}

/// The guide of the block that the cursor is in: its column, and the rows from its start to its end.
fn own_guide(widths: &[usize], cursor: Option<usize>, step: usize) -> Option<(usize, Range<usize>)> {
    let cursor = cursor?;
    let column = widths[cursor].checked_sub(1)? / step * step;
    let before = widths[..cursor].iter().rev().take_while(|width| **width > column).count();
    let after = widths[cursor..].iter().take_while(|width| **width > column).count();
    Some((column, cursor - before..cursor + after))
}

/// How many columns each row is indented. Empty lines are as those around them.
fn indentations(lines: &[DrawnLine]) -> Vec<usize> {
    let own: Vec<_> = lines.iter().map(DrawnLine::indentation).collect();
    let mut widths = vec![];
    for (row, width) in own.iter().enumerate() {
        widths.push(width.unwrap_or_else(|| {
            let before = own[..row].iter().rev().find_map(|width| *width);
            let after = own[row..].iter().find_map(|width| *width);
            before.zip(after).map_or(0, |(before, after)| before.min(after))
        }));
    }
    widths
}
