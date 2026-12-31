//! A small picture of the text beside the scroll bar, for finding one's way in long files.

use std::ops::Range;

use gpui::{Bounds, PaintQuad, Pixels, Rgba, fill, point, px, size};
use syntax::Kind;

use super::{EditorView, mouse::BAR_WIDTH};
use crate::theme;

const WIDTH: f32 = 90.;
/// With less room than this the text needs all of it.
const LEAST_ROOM: f32 = 480.;
/// The height of a line, and that of its letters.
const PITCH: f32 = 2.5;
const INK: f32 = 1.5;
/// Letters are as many pixels wide.
const LETTER: f32 = 1.;

impl EditorView {
    /// The room for the picture, which only texts have that do not fit in the view.
    pub(super) fn minimap_width(&self, room: Pixels, rows: f64) -> Pixels {
        let lines = self.row_count();
        let is_wanted = self.looks.minimap && !self.single_line && !self.is_cell;
        if is_wanted && lines as f64 > rows && room >= px(LEAST_ROOM) { px(WIDTH) } else { px(0.) }
    }

    /// Where the picture is in the last frame.
    fn minimap(&self) -> Option<Bounds<Pixels>> {
        let drawn = self.drawn.as_ref().filter(|drawn| drawn.minimap > px(0.))?;
        let bounds = drawn.bounds;
        let left = bounds.right() - px(BAR_WIDTH) - drawn.minimap;
        Some(Bounds::new(point(left, bounds.top()), size(drawn.minimap, bounds.size.height)))
    }

    /// How many lines of the picture are above it for each line that is above the view.
    fn minimap_share(&self, height: Pixels) -> f64 {
        let lines = self.row_count() as f64;
        let fit = (height / px(PITCH)) as f64;
        ((lines - fit) / self.scroll_end()).clamp(0., 0.999)
    }

    /// The rows in a picture of this height, without what is folded.
    fn minimap_rows(&self, height: Pixels) -> Range<usize> {
        let first = (self.top_row() * self.minimap_share(height)) as usize;
        first..(first + (height / px(PITCH)).ceil() as usize).min(self.row_count())
    }

    /// The lines that these rows are among. Their colors are wanted too.
    pub(super) fn minimap_lines(&self, height: Pixels) -> Range<usize> {
        let (rows, hidden) = (self.minimap_rows(height), &self.folds.hidden);
        if rows.is_empty() { 0..0 } else { hidden.line(rows.start)..hidden.line(rows.end - 1) + 1 }
    }

    /// The picture, in `area`, with `rows` of the text in the view.
    pub(super) fn minimap_quads(&self, area: Bounds<Pixels>, rows: f64) -> Vec<PaintQuad> {
        let text = self.editor.snapshot();
        let rope = text.rope();
        let (rows_shown, shown) = (self.minimap_rows(area.size.height), self.minimap_lines(area.size.height));
        let hidden = &self.folds.hidden;
        let y = |row: f64| area.top() + px(PITCH) * (row - rows_shown.start as f64) as f32;
        let y_of = |line: usize| y(hidden.row(line) as f64);
        let view = Bounds::new(
            point(area.left(), y(self.top_row())),
            size(area.size.width, px(PITCH) * rows as f32),
        );
        let mut quads = vec![fill(view.intersect(&area), faded(theme::hover_strong(), 0.55))];
        let most = ((area.size.width - px(8.)) / px(LETTER)) as usize;
        let tab_size = self.editor.tab_size.max(1);
        for row in rows_shown.clone() {
            let line = hidden.line(row);
            let content = rope.line(line);
            let colors = self.colors.line(line);
            let (mut column, mut at) = (0, 0);
            // Where the word starts that is not drawn yet, and its color.
            let mut word: Option<(usize, Kind)> = None;
            let mut draw = |word: Option<(usize, Kind)>, end: usize| {
                let Some((start, kind)) = word else { return };
                let place = point(area.left() + px(6. + start as f32 * LETTER), y(row as f64));
                let color = if kind == Kind::Plain { theme::text() } else { theme::syntax(kind) };
                let ink = size(px((end - start) as f32 * LETTER), px(INK));
                quads.push(fill(Bounds::new(place, ink), faded(color, 0.55)));
            };
            for c in content.chars() {
                if column >= most || c == '\n' {
                    break;
                }
                let kind =
                    colors.get(colors.partition_point(|(end, _)| *end <= at)).map_or(Kind::Plain, |c| c.1);
                if c.is_whitespace() || word.is_some_and(|(_, other)| other != kind) {
                    draw(word.take(), column);
                }
                if !c.is_whitespace() {
                    word.get_or_insert((column, kind));
                }
                column += if c == '\t' { tab_size - column % tab_size } else { 1 };
                at += c.len_utf8();
            }
            draw(word, column.min(most));
        }
        // What differs from the last commit.
        let changed = self.changed_lines(&shown).into_iter();
        for (line, color) in changed.filter(|(line, _)| hidden.around(*line).is_none()) {
            let bar = size(px(3.), px(PITCH));
            quads.push(fill(Bounds::new(point(area.left(), y_of(line)), bar), color));
        }
        // What was searched for, and where the cursors are.
        let across = |line: usize, color: Rgba| {
            let row = Bounds::new(point(area.left(), y_of(line)), size(area.size.width, px(PITCH)));
            fill(row, color)
        };
        let (start, end) = (rope.line_to_byte(shown.start), rope.line_to_byte(shown.end));
        let from = self.matches.partition_point(|found| found.start < start);
        let mut last = None;
        for found in self.matches[from..].iter().take_while(|found| found.start < end) {
            let line = rope.byte_to_line(found.start);
            if last.replace(line) != Some(line) {
                quads.push(across(line, theme::search_match()));
            }
        }
        let mut last = None;
        let selections = self.editor.selections();
        let from = selections.partition_point(|selection| selection.range().end < start);
        for selection in selections[from..].iter().take_while(|selection| selection.range().start <= end) {
            let line = rope.byte_to_line(selection.head);
            if shown.contains(&line) && last.replace(line) != Some(line) {
                quads.push(across(line, theme::selection()));
            }
        }
        quads
    }

    /// Starts to move the view with the picture, if that is what was clicked.
    pub(super) fn grab_minimap(&mut self, at: gpui::Point<Pixels>) -> bool {
        let Some(area) = self.minimap().filter(|area| area.contains(&at)) else { return false };
        let rows = (area.size.height / self.line_height()) as f64;
        let shown = self.minimap_rows(area.size.height);
        let row = shown.start as f64 + ((at.y - area.top()) / px(PITCH)) as f64;
        // A click in the view only holds on to it.
        let top = self.top_row();
        if !(top..top + rows).contains(&row) {
            self.set_top_row((row - rows / 2.).clamp(0., self.scroll_end()));
        }
        self.map_grabbed = Some((at.y, self.top_row()));
        true
    }

    pub(super) fn drag_minimap(&mut self, y: Pixels) {
        let (Some((start, top)), Some(area)) = (self.map_grabbed, self.minimap()) else { return };
        let speed = PITCH as f64 * (1. - self.minimap_share(area.size.height));
        self.set_top_row((top + f32::from(y - start) as f64 / speed).clamp(0., self.scroll_end()));
    }
}

fn faded(color: Rgba, by: f32) -> Rgba {
    Rgba { a: color.a * by, ..color }
}
