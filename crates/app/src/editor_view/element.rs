//! Drawing the text, its lines, colors and cursors.

use std::{ops::Range, rc::Rc};

use editor::DisplayLine;
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, ElementInputHandler, Entity, FontStyle, FontWeight,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseMoveEvent, Pixels, ShapedLine, SharedString,
    Size, Style, TextAlign, TextRun, UnderlineStyle, Window, fill, point, px, relative, size,
};
use syntax::Kind;

use super::{
    EditorEvent, EditorView,
    blocks::{self, Header},
    guides::Area,
    mouse::BAR_WIDTH,
    wrapping::{Row, closest},
};
use crate::theme;

/// What the last frame showed, for finding the text under the mouse.
pub(super) struct Drawn {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) text_left: Pixels,
    /// Rows between the first of `lines` and the top of the view.
    pub(super) above: f64,
    pub(super) lines: Vec<DrawnLine>,
    /// How many rows the whole text has, about if lines are wrapped.
    pub(super) all_rows: f32,
    /// The lines that are drawn over the first rows.
    pub(super) headers: Vec<usize>,
    /// The width of the small picture of the text.
    pub(super) minimap: Pixels,
}

/// One row, which is a whole line unless that is wrapped.
pub(super) struct DrawnLine {
    /// Where the line starts, and where this row does.
    line_start: usize,
    start: usize,
    display: Rc<DisplayLine>,
    row: Row,
    shaped: ShapedLine,
}

impl DrawnLine {
    pub(super) fn start(&self) -> usize {
        self.start
    }

    pub(super) fn x(&self, offset: usize) -> Pixels {
        let Range { start, end } = self.row.shown;
        let index = self.display.to_display(offset.saturating_sub(self.line_start)).clamp(start, end);
        self.row.indent + self.shaped.x_for_index(index - start)
    }

    /// Whether the line starts here.
    pub(super) fn is_first_row(&self) -> bool {
        self.start == self.line_start
    }

    /// The line that this row belongs to, as far as it is drawn.
    pub(super) fn whole(&self) -> Range<usize> {
        self.line_start..self.line_start + self.display.from_display(self.display.text.len())
    }

    /// The columns before the text of the line. An empty line has none.
    pub(super) fn indentation(&self) -> Option<usize> {
        self.display.text.find(|c| c != ' ')
    }

    /// Whether the line ends here.
    pub(super) fn is_last_row(&self) -> bool {
        self.row.is_last
    }

    pub(super) fn right(&self) -> Pixels {
        self.row.indent + self.shaped.width()
    }

    pub(super) fn offset(&self, x: Pixels) -> usize {
        self.line_start + self.display.from_display(closest(&self.shaped, &self.display, &self.row, x))
    }
}

pub(super) struct EditorElement(pub(super) Entity<EditorView>);

pub(super) struct Frame {
    /// The lines of the text that are drawn.
    shown: Range<usize>,
    above: f64,
    lines: Vec<DrawnLine>,
    /// Line numbers, and the row of each.
    numbers: Vec<(usize, ShapedLine)>,
    text_left: Pixels,
    /// Where the line numbers end.
    numbers_right: Pixels,
    left: Pixels,
    /// The width of a letter.
    letter: Pixels,
    all_rows: f32,
    headers: Vec<Header>,
    minimap: Pixels,
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        // Around a cell with wrapped lines there is no height, so that the cell is asked for its own.
        style.size.height = relative(1.).into();
        let view = self.0.read(cx);
        if view.is_cell && view.word_wrap {
            let view = self.0.clone();
            let measure = move |known: Size<Option<Pixels>>,
                                space: Size<AvailableSpace>,
                                window: &mut Window,
                                cx: &mut App| {
                let width = known.width.or(match space.width {
                    AvailableSpace::Definite(width) => Some(width),
                    _ => None,
                });
                view.update(cx, |view, _| match (width, known.height) {
                    (Some(width), None) => size(width, view.cell_height(width, window)),
                    (width, height) => size(width.unwrap_or_default(), height.unwrap_or(view.line_height())),
                })
            };
            return (window.request_measured_layout(style, measure), ());
        }
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        self.0.update(cx, |view, cx| {
            let had_reveal = view.reveal;
            let frame = view.lay_out(bounds, window);
            if view.is_cell && had_reveal {
                let line = view.cursor_row(window) as f32;
                let top = bounds.top() + view.line_height() * line;
                cx.emit(EditorEvent::Reveal(top..top + view.line_height()));
            }
            let map = view.minimap_lines(bounds.size.height);
            view.colors.show(frame.shown.clone());
            view.colors.show_small(if frame.minimap > px(0.) { map } else { 0..0 });
            view.color(cx);
            view.find_changes(cx);
            frame
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let focused = focus.is_focused(window);
        let is_seen = focused && window.is_window_active();
        self.0.update(cx, |view, cx| view.blink(is_seen, cx));
        let view = self.0.read(cx);
        let has_cursors = focused && !view.blinking.is_hidden;
        let map = Bounds::from_corners(
            point(bounds.right() - px(BAR_WIDTH) - frame.minimap, bounds.top()),
            point(bounds.right() - px(BAR_WIDTH), bounds.bottom()),
        );
        let line_height = view.line_height();
        let (single_line, is_cell) = (view.single_line, view.is_cell);
        let end = frame.lines.last().map_or(0, |l| l.line_start + l.display.text.len());
        let begin = frame.lines.first().map_or(0, |l| l.start);
        let from = view.matches.partition_point(|m| m.end < begin);
        let to = view.matches.partition_point(|m| m.start <= end);
        let matches = view.matches[from.min(to)..to].to_vec();
        // There may be thousands of cursors, of which only a few are in view.
        let all = view.editor.selections();
        let is_only = all.len() == 1;
        let from = all.partition_point(|s| s.range().end < begin);
        let to = all.partition_point(|s| s.range().start <= end);
        let selections = all[from.min(to)..to].to_vec();

        let area = Area {
            bounds,
            origin: frame.text_left - frame.left,
            text_left: frame.text_left,
            above: frame.above,
            line_height,
            letter: frame.letter,
        };
        let marked = view.marked_ranges(&frame.lines);
        let guides = view.guides(&frame.lines, &area);
        let whitespace = view.whitespace(&frame.lines, &area);
        let color_marks = view.color_marks(&frame.lines, &area);
        let change_quads = view.change_quads(&frame.lines, &area);
        let fold_marks = view.fold_marks(&frame.lines, &area);
        view.paint_arrows(&frame.lines, &area, window);
        let map_quads = match frame.minimap > px(0.) {
            true => view.minimap_quads(map, (bounds.size.height / line_height) as f64),
            false => vec![],
        };
        let view_folds = view.fold_room();
        let shows_line = view.looks.current_line;
        let y = |index: usize| area.y(index);
        let across = |y| Bounds::new(point(bounds.left(), y), size(bounds.size.width, line_height));
        let text_right = if frame.minimap > px(0.) { map.left() } else { bounds.right() };
        let text_area = Bounds::from_corners(
            point(frame.text_left - px(4.), bounds.top()),
            point(text_right, bounds.bottom()),
        );
        let origin = area.origin;
        let shows = |line: &DrawnLine, at: usize, next: Option<usize>| {
            at >= line.start && next.is_none_or(|n| at < n)
        };

        change_quads.into_iter().for_each(|quad| window.paint_quad(quad));
        let mut cursors = vec![];
        for (i, line) in frame.lines.iter().enumerate().filter(|_| has_cursors) {
            let next = frame.lines.get(i + 1).map(|l| l.start);
            let here = selections.iter().filter(|s| shows(line, s.head, next));
            cursors.extend(here.map(|s| view.cursor_quad(s.head, line, i, &area)));
        }

        for (i, line) in frame.lines.iter().enumerate().filter(|_| shows_line) {
            let next = frame.lines.get(i + 1).map(|l| l.start);
            if let [only] = selections.as_slice()
                && is_only
                && only.is_empty()
                && !single_line
                && (!is_cell || focused)
                && shows(line, only.head, next)
            {
                window.paint_quad(fill(across(y(i)), theme::current_line()));
            }
        }
        window.with_content_mask(Some(gpui::ContentMask { bounds: text_area }), |window| {
            guides.into_iter().for_each(|guide| window.paint_quad(guide));
            for (i, line) in frame.lines.iter().enumerate() {
                let next = frame.lines.get(i + 1).map(|l| l.start);
                let found = matches.iter().map(|m| (m.clone(), theme::search_match()));
                let marked = marked.iter().cloned().chain(found);
                let selected = selections.iter().map(|s| (s.range(), theme::selection()));
                for (range, color) in marked.chain(selected).filter(|(r, _)| !r.is_empty()) {
                    if range.end < line.start || next.is_some_and(|n| range.start >= n) {
                        continue;
                    }
                    let left = line.x(range.start);
                    // A selected line break shows as a little extra width.
                    let right = match next {
                        Some(next) if range.end >= next && line.row.is_last => line.right() + px(6.),
                        Some(next) if range.end >= next => line.right(),
                        _ => line.x(range.end),
                    };
                    let area = Bounds::from_corners(
                        point(origin + left, y(i)),
                        point(origin + right, y(i) + line_height),
                    );
                    window.paint_quad(fill(area, color).corner_radii(px(2.)));
                }
                // Missing glyphs are drawn as boxes, so errors here only concern the GPU atlas.
                let _ = line.shaped.paint(
                    point(origin + line.row.indent, y(i)),
                    line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            let above = whitespace.into_iter().chain(color_marks).chain(fold_marks).chain(cursors);
            above.for_each(|quad| window.paint_quad(quad));
        });
        for (i, number) in &frame.numbers {
            let at = point(frame.numbers_right - number.width(), y(*i));
            let _ = number.paint(at, line_height, TextAlign::Left, None, window, cx);
        }

        let head = Bounds::from_corners(bounds.origin, point(text_right, bounds.bottom()));
        blocks::paint(
            &frame.headers,
            head,
            line_height,
            (origin, frame.text_left, frame.numbers_right),
            window,
            cx,
        );
        map_quads.into_iter().for_each(|quad| window.paint_quad(quad));

        if view_folds > px(0.) {
            let arrows = Bounds::from_corners(bounds.origin, point(frame.text_left, bounds.bottom()));
            let view = self.0.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                view.update(cx, |view, cx| view.mouse_is_near_arrows(arrows.contains(&event.position), cx));
            });
        }

        let (above, text_left, all_rows) = (frame.above, frame.text_left, frame.all_rows);
        let (headers, minimap) = (frame.headers.iter().map(|h| h.line).collect(), frame.minimap);
        let lines = std::mem::take(&mut frame.lines);
        let bar = self.0.update(cx, |view, _| {
            view.drawn = Some(Drawn { bounds, text_left, above, lines, all_rows, headers, minimap });
            view.scroll_bar().map(|bar| (bar, view.grabbed.is_some()))
        });
        if let Some((bar, is_grabbed)) = bar {
            let inner = Bounds::from_corners(
                point(bar.left() + px(3.), bar.top() + px(2.)),
                point(bar.right() - px(3.), bar.bottom() - px(2.)),
            );
            let color = if is_grabbed { theme::muted() } else { theme::hover_strong() };
            window.paint_quad(fill(inner, color).corner_radii(px((BAR_WIDTH - 6.) / 2.)));
        }
    }
}

impl EditorView {
    fn lay_out(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Frame {
        let text = self.editor.snapshot();
        let rope = text.rope();
        let count = rope.len_lines();
        let line_height = self.line_height();
        let rows = (bounds.size.height / line_height) as f64;
        let cursor = self.editor.newest().head;
        let cursor_line = rope.byte_to_line(cursor);
        let style = window.text_style();
        let font_size = px(self.font_size() * self.zoom);
        let run = |len: usize, color: Hsla| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shape = |window: &Window, text: String, runs: &[TextRun]| {
            window.text_system().shape_line(SharedString::from(text), font_size, runs, None)
        };

        let digits = count.to_string().len().max(3) + self.sign_width();
        let widest = shape(window, "0".repeat(digits), &[run(digits, style.color)]);
        let gutter = if self.line_numbers { widest.width() + px(32.) + self.fold_room() } else { px(6.) };
        let text_left = bounds.left() + gutter;
        let numbers_right = text_left - self.fold_room() - px(16.);
        self.unfold_cursors();
        let hidden = self.folds.hidden.clone();
        let minimap = self.minimap_width(bounds.size.width, rows);
        let width = bounds.right() - text_left - minimap;
        // The scroll bar and the cursor at the end of a row need some space.
        let wraps = self.word_wrap && !self.single_line;
        self.wrap_width = match (self.is_cell, self.wrap_width) {
            _ if !wraps => None,
            (false, _) => Some((width - px(BAR_WIDTH + 4.)).max(px(40.))),
            (true, before) => {
                // The layout is rounded to pixels after a cell was measured, which must not break other lines.
                let now = Self::cell_wrap_width(bounds.size.width);
                Some(before.filter(|before| (*before - now).abs() < px(2.)).unwrap_or(now))
            }
        };
        self.scroll_into_place(rows, window);

        self.resolve_marks();
        self.find_pair();
        let letter = widest.width() / digits as f32;
        let mut first = self.top as usize;
        let mut last = count;
        if self.is_cell {
            // Only what can be seen of it.
            let seen = window.content_mask().bounds.intersect(&bounds);
            first = ((seen.top() - bounds.top()) / line_height).max(0.) as usize;
            last = ((seen.bottom() - bounds.top()) / line_height).max(0.).ceil() as usize;
            if wraps {
                // Rows, of which the lines are wanted.
                let starts = self.cell_rows(last, window);
                first = starts.partition_point(|start| *start <= first).saturating_sub(1);
                last = starts.partition_point(|start| *start < last);
            }
            (first, last) = (first.min(count), last.clamp(first.min(count), count));
        }
        let wrapping = self.wrapping(window);
        let mut above = match self.is_cell {
            true if wraps => -(self.cell_rows(0, window).get(first).copied().unwrap_or(0) as f64),
            true => -(first as f64),
            false => self.top - first as f64,
        };
        let mut lines: Vec<DrawnLine> = vec![];
        let mut numbers = vec![];
        // Hidden lines are left out.
        let all = std::iter::successors(Some(first), |line| Some(hidden.next(*line)));
        let most = if self.is_cell { usize::MAX } else { rows.ceil() as usize + 1 };
        let wanted: Vec<_> = all.take_while(|line| *line < last).take(most).collect();
        last = wanted.last().map_or(last, |line| line + 1);
        for index in wanted {
            if wrapping.is_some() && lines.len() as f64 > above + rows + 1. {
                last = index;
                break;
            }
            let start = rope.line_to_byte(index);
            let content = rope.line(index).to_string();
            let content = content.trim_end_matches(['\n', '\r']);
            let display = if self.masked {
                DisplayLine::masked(content)
            } else {
                DisplayLine::new(content, self.editor.tab_size)
            };

            let end = start + content.len();
            let mut underlines: Vec<(Range<usize>, UnderlineStyle)> = vec![];
            for (mark, range) in self.marks.iter().zip(&self.mark_ranges.1) {
                if range.start <= end && range.end >= start {
                    let mut range = display
                        .range_to_display(range.start.saturating_sub(start)..range.end.saturating_sub(start));
                    if range.is_empty() {
                        // Point at the character before, or the whole line if it starts here.
                        range.start = display.text[..range.start].char_indices().last().map_or(0, |(i, _)| i);
                    }
                    let color = Some(theme::severity(mark.severity).into());
                    underlines.push((range, UnderlineStyle { color, thickness: px(1.), wavy: true }));
                }
            }
            if let Some(range) = self.composing.as_ref().filter(|r| r.start >= start && r.end <= end) {
                let range = display.range_to_display(range.start - start..range.end - start);
                underlines.push((range, UnderlineStyle { color: None, thickness: px(1.), wavy: false }));
            }
            let colors: Vec<_> =
                self.colors.line(index).iter().map(|(end, kind)| (display.to_display(*end), *kind)).collect();
            let runs = split_runs(run(display.text.len(), style.color), &colors, &underlines);
            let hint = if count == 1 && display.text.is_empty() && !self.placeholder.is_empty() {
                let hint = self.placeholder.to_string();
                let runs = [run(hint.len(), theme::muted().into())];
                Some(shape(window, hint, &runs))
            } else {
                None
            };
            let top_row = lines.len();
            if let Some(wrapping) = &wrapping {
                let parts = wrapping.rows(&display);
                // What is above the view is left out, since a line may have hundreds of rows.
                let mut hidden = 0;
                if index == first && !self.is_cell {
                    above *= parts.len() as f64;
                    hidden = above as usize;
                    above = above.fract();
                }
                let room = (rows + above).ceil() as usize + 1;
                let (display, line_start) = (Rc::new(display), start);
                for (i, row) in parts.into_iter().enumerate().take(hidden + room) {
                    if i >= hidden {
                        // Of a line with hundreds of rows only a few are in view.
                        let shown = display.text[row.shown.clone()].to_owned();
                        let shaped = hint
                            .clone()
                            .unwrap_or_else(|| shape(window, shown, &runs_within(&runs, &row.shown)));
                        let start = start + display.from_display(row.shown.start);
                        lines.push(DrawnLine { line_start, start, display: display.clone(), row, shaped });
                    }
                }
                if hidden > 0 {
                    continue;
                }
            } else {
                let row = Row { shown: 0..display.text.len(), indent: px(0.), is_last: true };
                let shaped = hint.unwrap_or_else(|| shape(window, display.text.clone(), &runs));
                lines.push(DrawnLine { line_start: start, start, display: Rc::new(display), row, shaped });
            }

            let number = self.line_name(index).unwrap_or_else(|| match index.abs_diff(cursor_line) {
                away if away > 0 && self.looks.relative_numbers => away.to_string(),
                _ => (index + 1).to_string(),
            });
            let color = if index == cursor_line { theme::text() } else { theme::line_number() };
            if self.line_numbers {
                let runs = [run(number.len(), color.into())];
                numbers.push((top_row, shape(window, number, &runs)));
            }
        }

        if std::mem::take(&mut self.reveal)
            && !wraps
            && let Some(line) = lines.iter().find(|line| line.line_start == rope.line_to_byte(cursor_line))
        {
            let x = line.x(cursor);
            self.left = self.left.min(x).max(x + px(24.) - width);
        }
        let widest = lines.iter().map(|l| l.shaped.width()).fold(px(0.), Pixels::max);
        self.left = if wraps { px(0.) } else { self.left.min(widest - width / 2.).max(px(0.)) };
        // While all rows are in view, they are counted.
        let all_rows = match &wrapping {
            Some(wrapping) if self.top == 0. && last > wrapping.last() && lines.len() as f64 <= rows => {
                lines.len() as f32
            }
            Some(wrapping) => wrapping.estimate().max(rows as f32 + 1.),
            None => self.row_count() as f32,
        };
        let headers = self.lines_of_headers().into_iter().map(|line| {
            let content = rope.line(line).to_string();
            let content = content.trim_end_matches(['\n', '\r']);
            let display = DisplayLine::new(content, self.editor.tab_size);
            // What is far above has no colors any more, but such lines mean the same without what is before.
            let known = match self.colors.line(line) {
                [] => self.colors.alone(content),
                known => known.to_vec(),
            };
            let colors: Vec<_> = known.iter().map(|(end, kind)| (display.to_display(*end), *kind)).collect();
            let runs = split_runs(run(display.text.len(), style.color), &colors, &[]);
            let number = self.line_name(line).unwrap_or_else(|| (line + 1).to_string());
            let number_runs = [run(number.len(), theme::line_number().into())];
            let number = self.line_numbers.then(|| shape(window, number, &number_runs));
            Header { line, text: shape(window, display.text.clone(), &runs), number }
        });
        let headers = headers.collect();
        let (shown, left) = (first..last, self.left);
        Frame {
            shown,
            above,
            lines,
            numbers,
            text_left,
            numbers_right,
            left,
            letter,
            all_rows,
            headers,
            minimap,
        }
    }

    /// Keeps the view within the text, and moves it to the cursor if that is wanted.
    fn scroll_into_place(&mut self, rows: f64, window: &Window) {
        let text = self.editor.snapshot();
        let cursor = self.editor.newest().head;
        // The line at the top may have been folded into one above.
        if let Some(range) = self.folds.hidden.around(self.top.max(0.) as usize) {
            self.top = range.start as f64 - 1.;
        }
        if self.is_cell {
            self.top = 0.;
        } else if let Some(wrapping) = self.wrapping(window) {
            let last = wrapping.last();
            let line = (self.top.max(0.) as usize).min(last);
            let height = wrapping.height(line);
            // While its line gets longer, the row at the top stays where it is.
            if self.top_rows.0 == line && self.top_rows.1 != height {
                let row = (self.top - line as f64) * self.top_rows.1 as f64;
                self.top = line as f64 + row.min(height as f64 - 1.) / height as f64;
            }
            if self.reveal {
                let place = wrapping.place(cursor);
                let margin = (self.looks.margin as f64).min(((rows - 1.) / 2.).max(0.).floor());
                let highest = wrapping.moved(place, -margin);
                self.top = self.top.min(highest).max(wrapping.moved(place, 1. + margin - rows.max(1.)));
            }
            // Until only the last row is left.
            let end = last as f64 + 1. - 1. / wrapping.height(last) as f64;
            self.top = self.top.clamp(0., end);
            let line = self.top as usize;
            self.top_rows = (line, wrapping.height(line));
        } else {
            let mut top = self.top_row();
            if self.reveal {
                let line = self.folds.hidden.row(text.rope().byte_to_line(cursor)) as f64;
                let (above, below) = self.margins(rows);
                top = top.min(line - above).max(line + 1. + below - rows.max(1.));
            }
            // Until only the last line is left, as VS Code does, or until it is at the bottom.
            let count = self.row_count() as f64;
            let end = if self.looks.past_end { count - 1. } else { (count - rows).max(0.) };
            self.set_top_row(top.clamp(0., end));
        }
    }
}

/// The runs of a part of a line.
fn runs_within(runs: &[TextRun], part: &Range<usize>) -> Vec<TextRun> {
    let mut end = 0;
    let parts = runs.iter().filter_map(|run| {
        let start = end;
        end += run.len;
        let len = end.min(part.end).saturating_sub(start.max(part.start));
        (len > 0).then(|| TextRun { len, ..run.clone() })
    });
    parts.collect()
}

/// Splits one run where colors and underlines start and end. Colors are given by their ends. Of
/// overlapping underlines, the first wins.
fn split_runs(
    run: TextRun,
    colors: &[(usize, Kind)],
    underlines: &[(Range<usize>, UnderlineStyle)],
) -> Vec<TextRun> {
    let mut edges: Vec<usize> = underlines.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    edges.extend(colors.iter().map(|(end, _)| *end));
    edges.extend([0, run.len]);
    edges.retain(|e| *e <= run.len);
    edges.sort_unstable();
    edges.dedup();
    let part = |edge: &[usize]| {
        let covers = |r: &Range<usize>| r.start <= edge[0] && edge[1] <= r.end;
        let underline = underlines.iter().find(|(r, _)| covers(r)).map(|(_, u)| *u);
        let mut part = TextRun { len: edge[1] - edge[0], underline, ..run.clone() };
        let kind = colors.get(colors.partition_point(|(end, _)| *end <= edge[0])).map(|(_, kind)| *kind);
        if let Some(kind) = kind.filter(|kind| *kind != Kind::Plain) {
            part.color = theme::syntax(kind).into();
            let style = theme::style(kind);
            if style.bold || matches!(kind, Kind::Bold | Kind::Heading) {
                part.font.weight = FontWeight::BOLD;
            }
            if style.italic || kind == Kind::Italic {
                part.font.style = FontStyle::Italic;
            }
        }
        part
    };
    edges.windows(2).map(part).collect()
}
