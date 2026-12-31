//! Folding: blocks whose lines are hidden below their first one. Which lines belong to a block is known from
//! how far they are indented, so that it works in every language.

use std::{ops::Range, rc::Rc};

use editor::{Motion, Selection, go_from, line_range};
use gpui::{
    AppContext, Bounds, Context, PaintQuad, PathBuilder, Pixels, Point, Window, fill, point, px, size,
};
use text::{Anchor, Bias, Snapshot};

use super::{AT_ONCE, EditorView, blocks::start_of, element::DrawnLine, guides::Area};
use crate::theme;

/// More would make every key slow, since all of them have to be found again after it.
const MOST: usize = 5_000;
/// The room for the arrows between the numbers and the text.
const ROOM: f32 = 12.;
/// The mark behind the first line of a folded block.
const MARK_GAP: f32 = 6.;
const MARK_WIDTH: f32 = 22.;

/// What a command does with the blocks at the cursors, or with all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folding {
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
}

/// Lines that are not shown. A row is a line that is shown, counted from the first.
#[derive(Debug, Default)]
pub(super) struct Hidden {
    /// In order, and with something shown between them.
    ranges: Vec<Range<usize>>,
    /// How many lines are hidden above each range.
    above: Vec<usize>,
    total: usize,
}

impl Hidden {
    fn new(mut all: Vec<Range<usize>>) -> Hidden {
        all.sort_unstable_by_key(|range| range.start);
        let mut hidden = Hidden::default();
        for range in all {
            match hidden.ranges.last_mut() {
                // Within a block that is folded itself.
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => hidden.ranges.push(range),
            }
        }
        for range in &hidden.ranges {
            hidden.above.push(hidden.total);
            hidden.total += range.len();
        }
        hidden
    }

    pub(super) fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub(super) fn total(&self) -> usize {
        self.total
    }

    /// The hidden lines around a line, if it is one of them.
    pub(super) fn around(&self, line: usize) -> Option<&Range<usize>> {
        let at = self.ranges.partition_point(|range| range.end <= line);
        self.ranges.get(at).filter(|range| range.contains(&line))
    }

    /// The row of a line, or that of the line it is folded into.
    pub(super) fn row(&self, line: usize) -> usize {
        let at = self.ranges.partition_point(|range| range.end <= line);
        match self.ranges.get(at) {
            Some(range) if range.contains(&line) => range.start - 1 - self.above[at],
            Some(_) => line - self.above[at],
            None => line - self.total,
        }
    }

    pub(super) fn line(&self, row: usize) -> usize {
        // How many of the hidden ranges are above that row.
        let (mut from, mut to) = (0, self.ranges.len());
        while from < to {
            let middle = (from + to) / 2;
            if self.ranges[middle].start - self.above[middle] <= row {
                from = middle + 1
            } else {
                to = middle
            }
        }
        row + self.above.get(from).copied().unwrap_or(self.total)
    }

    /// The next line that is shown, which may be behind the last one.
    pub(super) fn next(&self, line: usize) -> usize {
        self.around(line + 1).map_or(line + 1, |range| range.end)
    }

    /// The line before that is shown. There must be one.
    pub(super) fn previous(&self, line: usize) -> usize {
        self.around(line - 1).map_or(line - 1, |range| range.start - 1)
    }

    /// Where a cursor goes that steps over hidden lines, or `None` if they do not matter.
    pub(super) fn go(
        &self,
        text: &Snapshot,
        from: usize,
        motion: Motion,
        goal: Option<usize>,
        tab_size: usize,
    ) -> Option<(usize, Option<usize>)> {
        if self.is_empty() {
            return None;
        }
        let rope = text.rope();
        let (line, last) = (rope.byte_to_line(from), rope.len_lines() - 1);
        let row = self.row(line);
        match motion {
            Motion::Up(by) if line > 0 => {
                let by = line - self.line(row.saturating_sub(by));
                Some(go_from(text, from, Motion::Up(by), goal, tab_size))
            }
            Motion::Down(_) if self.next(line) > last && line < last => {
                Some((line_range(text, line).end, None))
            }
            Motion::Down(by) if line < last => {
                let by = self.line((row + by).min(self.row(last))) - line;
                Some(go_from(text, from, Motion::Down(by), goal, tab_size))
            }
            Motion::Left | Motion::WordLeft | Motion::Right | Motion::WordRight => {
                let (to, goal) = go_from(text, from, motion, goal, tab_size);
                let Some(hidden) = self.around(rope.byte_to_line(to)) else { return Some((to, goal)) };
                let to = match motion {
                    Motion::Left | Motion::WordLeft => line_range(text, hidden.start - 1).end,
                    _ if hidden.end > last => from,
                    _ => rope.line_to_byte(hidden.end),
                };
                Some((to, None))
            }
            _ => None,
        }
    }
}

/// A folded block: the start and the end of the text of its first line, and the end of its last one.
struct Fold([Anchor; 3]);

#[derive(Default)]
pub(super) struct Folds {
    all: Vec<Fold>,
    /// The version of the text that these are for: the first lines of the folded blocks, and what is hidden.
    version: Option<u64>,
    heads: Vec<usize>,
    pub(super) hidden: Rc<Hidden>,
    /// The mouse is beside the text, where the arrows are.
    is_mouse_near: bool,
}

fn width_of(text: &Snapshot, line: usize, tab_size: usize) -> Option<usize> {
    start_of(text.rope().line(line).chars(), tab_size).map(|(width, _)| width)
}

/// The last line of the block that starts in a line, if one does. Empty lines after it do not belong to it.
fn block_at(text: &Snapshot, line: usize, tab_size: usize) -> Option<usize> {
    let own = width_of(text, line, tab_size)?;
    let mut last = None;
    for (index, content) in (line + 1..).zip(text.rope().lines_at(line + 1)) {
        match start_of(content.chars(), tab_size) {
            Some((width, _)) if width <= own => break,
            Some(_) => last = Some(index),
            None => {}
        }
    }
    last
}

/// Whether a block starts in a line. Quick, so a block after very many empty lines is not seen.
fn opens(text: &Snapshot, line: usize, tab_size: usize) -> bool {
    let Some(own) = width_of(text, line, tab_size) else { return false };
    let mut below = text.rope().lines_at(line + 1).take(100);
    below.find_map(|line| start_of(line.chars(), tab_size)).is_some_and(|(width, _)| width > own)
}

/// The innermost block that a line is in or starts, and that is not one of `folded`: its first and last line.
fn block_around(text: &Snapshot, line: usize, folded: &[usize], tab_size: usize) -> Option<(usize, usize)> {
    let is_open = |line: usize| folded.binary_search(&line).is_err();
    if let Some(last) = block_at(text, line, tab_size).filter(|_| is_open(line)) {
        return Some((line, last));
    }
    let mut limit = width_of(text, line, tab_size).unwrap_or(usize::MAX);
    for (index, content) in (0..line).rev().zip(text.rope().lines_at(line).reversed()) {
        if limit == 0 {
            break;
        }
        let Some((width, _)) = start_of(content.chars(), tab_size).filter(|(width, _)| *width < limit) else {
            continue;
        };
        limit = width;
        if is_open(index)
            && let Some(last) = block_at(text, index, tab_size).filter(|last| *last >= line)
        {
            return Some((index, last));
        }
    }
    None
}

/// All blocks, also those within others.
fn all_blocks(text: &Snapshot, tab_size: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    // Lines whose blocks may still go on, and how far they are indented.
    let mut open: Vec<(usize, usize)> = vec![];
    let mut last = 0;
    let lines = text.rope().lines().enumerate();
    let widths = lines.filter_map(|(line, content)| Some((line, start_of(content.chars(), tab_size)?.0)));
    for (line, width) in widths.chain([(usize::MAX, 0)]) {
        while let Some((head, _)) = open.pop_if(|(_, other)| *other >= width) {
            if last > head {
                found.push((head, last));
            }
        }
        open.push((line, width));
        last = line;
    }
    found.sort_unstable();
    found
}

impl EditorView {
    fn can_fold(&self) -> bool {
        !self.single_line && !self.is_cell
    }

    /// The room for arrows. Without numbers there is no edge for them.
    pub(super) fn fold_room(&self) -> Pixels {
        if self.can_fold() && self.line_numbers { px(ROOM) } else { px(0.) }
    }

    /// How many lines are shown.
    pub(super) fn row_count(&self) -> usize {
        let lines = self.editor.buffer().snapshot().rope().len_lines();
        lines.saturating_sub(self.folds.hidden.total()).max(1)
    }

    /// `top`, counted in lines that are shown.
    pub(super) fn top_row(&self) -> f64 {
        let (line, hidden) = (self.top.max(0.) as usize, &self.folds.hidden);
        let part = if hidden.around(line).is_some() { 0. } else { self.top - line as f64 };
        hidden.row(line) as f64 + part
    }

    pub(super) fn set_top_row(&mut self, row: f64) {
        let whole = row.max(0.) as usize;
        self.top = self.folds.hidden.line(whole) as f64 + (row.max(0.) - whole as f64);
    }

    /// Finds the folded lines again if the text changed.
    pub(super) fn resolve_folds(&mut self) {
        let version = Some(self.editor.buffer().version());
        if self.folds.version == version {
            return;
        }
        self.folds.version = version;
        if self.folds.all.is_empty() {
            self.folds.heads.clear();
            self.folds.hidden = Rc::default();
            return;
        }
        let text = self.editor.snapshot();
        let anchors: Vec<_> = self.folds.all.iter().flat_map(|fold| fold.0).collect();
        let places = self.editor.buffer().resolve(&anchors);
        let lines = places.chunks(3).map(|at| {
            let line = |offset: usize| text.rope().byte_to_line(offset);
            let (head, last) = (line(at[0]), line(at[2]));
            // Without its first line, or with a new one below that, nothing would say what is hidden.
            (at[0] < at[1] && line(at[1]) == head && last > head).then_some((head, last))
        });
        let lines: Vec<_> = lines.collect();
        let mut stays = lines.iter().map(Option::is_some);
        self.folds.all.retain(|_| stays.next() == Some(true));
        let lines = lines.into_iter().flatten();
        let (heads, ranges) = lines.map(|(head, last)| (head, head + 1..last + 1)).unzip();
        self.folds.heads = heads;
        self.folds.heads.sort_unstable();
        self.folds.hidden = Rc::new(Hidden::new(ranges));
    }

    /// Opens what is folded around the cursors, since they went there: by a search, by undoing and so on.
    pub(super) fn unfold_cursors(&mut self) {
        self.resolve_folds();
        if self.folds.hidden.is_empty() {
            return;
        }
        let text = self.editor.snapshot();
        let heads = self.editor.selections().iter().map(|selection| text.rope().byte_to_line(selection.head));
        let mut lines: Vec<_> = heads.filter(|line| self.folds.hidden.around(*line).is_some()).collect();
        if !lines.is_empty() {
            lines.sort_unstable();
            self.unfold_where(|head, last| {
                lines.get(lines.partition_point(|line| *line <= head)).is_some_and(|line| *line <= last)
            });
        }
    }

    /// Opens the folded blocks for which this is true, given their first and last lines.
    fn unfold_where(&mut self, opens: impl Fn(usize, usize) -> bool) {
        self.resolve_folds();
        let text = self.editor.snapshot();
        let anchors: Vec<_> = self.folds.all.iter().flat_map(|fold| [fold.0[0], fold.0[2]]).collect();
        let places = self.editor.buffer().resolve(&anchors);
        let line = |offset: usize| text.rope().byte_to_line(offset);
        let mut stays = places.chunks(2).map(|at| !opens(line(at[0]), line(at[1])));
        self.folds.all.retain(|_| stays.next() == Some(true));
        self.folds.version = None;
        self.resolve_folds();
    }

    /// Hides these blocks. A cursor in one goes to its first line.
    fn fold_blocks(&mut self, blocks: Vec<(usize, usize)>, cx: &mut Context<Self>) {
        self.resolve_folds();
        let text = self.editor.snapshot();
        for (head, last) in blocks {
            if self.folds.heads.binary_search(&head).is_ok() || self.folds.all.len() >= MOST {
                continue;
            }
            let own = line_range(&text, head);
            let indentation = text.rope().line(head).chars().take_while(|c| matches!(c, ' ' | '\t')).count();
            let start = self.editor.anchor(own.start + indentation, Bias::Right);
            let end = self.editor.anchor(own.end, Bias::Right);
            let last = self.editor.anchor(line_range(&text, last).end, Bias::Left);
            if let (Ok(start), Ok(end), Ok(last)) = (start, end, last) {
                self.folds.all.push(Fold([start, end, last]));
            }
        }
        self.folds.version = None;
        self.resolve_folds();
        let hidden = self.folds.hidden.clone();
        let is_in = |offset: usize| hidden.around(text.rope().byte_to_line(offset));
        if self.editor.selections().iter().any(|selection| is_in(selection.head).is_some()) {
            let newest = self.editor.newest();
            let moved = |selection: &Selection| match is_in(selection.head) {
                Some(range) => Selection::cursor(line_range(&text, range.start - 1).end),
                None => *selection,
            };
            let others = self.editor.selections().iter().filter(|selection| **selection != newest);
            let selections = others.chain([&newest]).map(moved).collect();
            self.editor.select(selections);
            self.reveal = true;
        }
        cx.notify();
    }

    /// Folds what is found in the text, without holding up the window if that is large.
    fn fold_found(
        &mut self,
        find: impl FnOnce(&Snapshot) -> Vec<(usize, usize)> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let text = self.editor.snapshot();
        if text.len() <= AT_ONCE {
            return self.fold_blocks(find(&text), cx);
        }
        let version = text.version();
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { find(&text) }).await;
            let _ = this.update(cx, |this, cx| {
                // Lines have other numbers after an edit. Whoever types meanwhile does not want this any more.
                if this.editor.buffer().version() == version {
                    this.fold_blocks(found, cx);
                }
            });
        })
        .detach();
    }

    pub fn fold(&mut self, how: Folding, cx: &mut Context<Self>) {
        if !self.can_fold() {
            return;
        }
        self.catch_up(cx);
        self.resolve_folds();
        let tab_size = self.editor.tab_size.max(1);
        let text = self.editor.snapshot();
        let heads = self.editor.selections().iter().map(|selection| text.rope().byte_to_line(selection.head));
        let mut lines: Vec<_> = heads.collect();
        lines.sort_unstable();
        lines.dedup();
        match how {
            Folding::Fold => {
                let folded = self.folds.heads.clone();
                let find = move |text: &Snapshot| {
                    lines.iter().filter_map(|line| block_around(text, *line, &folded, tab_size)).collect()
                };
                self.fold_found(find, cx);
            }
            Folding::Unfold => self.unfold_where(|head, _| lines.binary_search(&head).is_ok()),
            Folding::FoldAll => self.fold_found(move |text| all_blocks(text, tab_size), cx),
            Folding::UnfoldAll => self.unfold_where(|_, _| true),
        }
        cx.notify();
    }

    /// The lines that are not shown, since they are folded into others.
    pub fn hidden_lines(&mut self) -> Vec<usize> {
        self.resolve_folds();
        self.folds.hidden.ranges.iter().cloned().flatten().collect()
    }

    /// Where the text starts in the window, once it was drawn.
    pub fn text_left(&self) -> Option<Pixels> {
        self.drawn.as_ref().map(|drawn| drawn.text_left - self.left)
    }

    /// The width of a letter.
    pub fn letter(&self) -> Option<Pixels> {
        let line = self.drawn.as_ref()?.lines.first()?;
        Some(line.x(line.start() + 1) - line.x(line.start()))
    }

    pub fn has_folds(&self) -> bool {
        !self.folds.all.is_empty()
    }

    /// Moves the cursor over what is hidden, as `Editor::go_with` wants it.
    pub(super) fn go_over(&mut self, motion: Motion, extend: bool, window: &Window, cx: &mut Context<Self>) {
        self.resolve_folds();
        let (wrapping, hidden) = (self.wrapping(window), self.folds.hidden.clone());
        self.update(cx, |e| {
            let (text, tab_size) = (e.snapshot(), e.tab_size);
            e.go_with(motion, extend, |at, goal| {
                let found = wrapping.as_ref().and_then(|wrapping| wrapping.go(at, motion, goal));
                found.or_else(|| hidden.go(&text, at, motion, goal, tab_size))
            });
            vec![]
        });
    }

    /// Notes whether the mouse is beside the text, where all arrows are shown then.
    pub(super) fn mouse_is_near_arrows(&mut self, is_near: bool, cx: &mut Context<Self>) {
        if self.folds.is_mouse_near != is_near {
            self.folds.is_mouse_near = is_near;
            cx.notify();
        }
    }

    /// Folds or opens a block if its arrow or its mark was clicked.
    pub(super) fn click_fold(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(drawn) = self.drawn.as_ref().filter(|_| self.can_fold()) else { return false };
        let row = drawn.above + ((at.y - drawn.bounds.top()) / self.line_height()) as f64;
        let Some(line) = drawn.lines.get(row.max(0.) as usize) else { return false };
        let index = self.editor.snapshot().rope().byte_to_line(line.start());
        let is_folded = self.folds.heads.binary_search(&index).is_ok();
        let arrows = drawn.text_left - self.fold_room() - px(4.)..drawn.text_left - px(2.);
        let is_arrow = self.fold_room() > px(0.) && arrows.contains(&at.x) && line.is_first_row();
        let mark = drawn.text_left - self.left + line.right() + px(MARK_GAP);
        let is_mark = is_folded && line.is_last_row() && (mark..mark + px(MARK_WIDTH)).contains(&at.x);
        if is_folded && (is_arrow || is_mark) {
            self.unfold_where(|head, _| head == index);
            cx.notify();
            return true;
        }
        let tab_size = self.editor.tab_size.max(1);
        if is_arrow && opens(&self.editor.snapshot(), index, tab_size) {
            let find = move |text: &Snapshot| {
                block_at(text, index, tab_size).map(|last| (index, last)).into_iter().collect()
            };
            self.fold_found(find, cx);
            return true;
        }
        false
    }

    /// The marks behind folded lines, which stand for what is hidden.
    pub(super) fn fold_marks(&self, lines: &[DrawnLine], area: &Area) -> Vec<PaintQuad> {
        let text = self.editor.snapshot();
        let mut quads = vec![];
        for (row, line) in lines.iter().enumerate().filter(|(_, line)| line.is_last_row()) {
            if self.folds.heads.binary_search(&text.rope().byte_to_line(line.start())).is_err() {
                continue;
            }
            let height = (area.line_height * 0.6).round();
            let place = point(
                area.origin + line.right() + px(MARK_GAP),
                area.y(row) + ((area.line_height - height) / 2.).round(),
            );
            let ground = Bounds::new(place, size(px(MARK_WIDTH), height));
            quads.push(fill(ground, theme::hover_strong()).corner_radii(px(4.)));
            for dot in 0..3 {
                let at = point(place.x + px(5. + 5. * dot as f32), place.y + height / 2. - px(1.));
                quads.push(fill(Bounds::new(at, size(px(2.), px(2.))), theme::muted()));
            }
        }
        quads
    }

    /// The arrows beside the lines: those of folded blocks, and all while the mouse is near.
    pub(super) fn paint_arrows(&self, lines: &[DrawnLine], area: &Area, window: &mut Window) {
        let (text, tab_size) = (self.editor.snapshot(), self.editor.tab_size.max(1));
        if self.fold_room() == px(0.) || !self.has_folds() && !self.folds.is_mouse_near {
            return;
        }
        for (row, line) in lines.iter().enumerate().filter(|(_, line)| line.is_first_row()) {
            let index = text.rope().byte_to_line(line.start());
            let is_folded = self.folds.heads.binary_search(&index).is_ok();
            if !is_folded && !(self.folds.is_mouse_near && opens(&text, index, tab_size)) {
                continue;
            }
            let middle = point(area.text_left - px(10.), area.y(row) + area.line_height / 2.);
            let at = |x: f32, y: f32| point(middle.x + px(x), middle.y + px(y));
            let points = match is_folded {
                true => [at(-2., -4.), at(2., 0.), at(-2., 4.)],
                false => [at(-4., -2.), at(0., 2.), at(4., -2.)],
            };
            let mut path = PathBuilder::stroke(px(1.5));
            path.move_to(points[0]);
            path.line_to(points[1]);
            path.line_to(points[2]);
            if let Ok(path) = path.build() {
                window.paint_path(path, theme::muted());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use text::Buffer;

    use super::*;

    const CODE: &str =
        "mod a {\n    fn b(\n        c: u8,\n    ) {\n        d();\n\n        e();\n    }\n}\n\nend\n";

    #[test]
    fn blocks_end_before_a_line_that_is_indented_as_little() {
        let text = Buffer::new(CODE).snapshot();
        assert_eq!(all_blocks(&text, 4), [(0, 7), (1, 2), (3, 6)]);
        for (head, last) in all_blocks(&text, 4) {
            assert_eq!(block_at(&text, head, 4), Some(last));
            assert!(opens(&text, head, 4));
        }
        assert!(!opens(&text, 8, 4) && !opens(&text, 5, 4) && !opens(&text, 11, 4));
        assert_eq!(block_around(&text, 5, &[], 4), Some((3, 6)), "an empty line is in the block around it");
        assert_eq!(block_around(&text, 6, &[3], 4), Some((0, 7)), "what is folded already does not count");
        assert_eq!(block_around(&text, 9, &[], 4), None);
        // Without anything after it, a block goes to the last line with text.
        let text = Buffer::new("a:\n\tb:\n\t\tc\n\n").snapshot();
        assert_eq!(all_blocks(&text, 4), [(0, 2), (1, 2)]);
        assert_eq!(all_blocks(&Buffer::new("").snapshot(), 4), []);
    }

    #[test]
    fn rows_leave_out_what_is_hidden() {
        let hidden = Hidden::new(vec![8..10, 2..5, 3..4]);
        let shown = [0, 1, 5, 6, 7, 10, 11];
        for (row, line) in shown.into_iter().enumerate() {
            assert_eq!((hidden.line(row), hidden.row(line)), (line, row));
        }
        assert_eq!(
            (hidden.row(3), hidden.row(9)),
            (1, 4),
            "hidden lines are in the row they are folded into"
        );
        assert_eq!((hidden.next(1), hidden.next(5), hidden.previous(5), hidden.previous(10)), (5, 6, 1, 7));
        assert_eq!(hidden.total(), 5);
    }
}
