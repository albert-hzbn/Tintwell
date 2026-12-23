//! Drawing the text, its lines, colors and cursors.

use std::ops::Range;

use editor::DisplayLine;
use gpui::{
    App, Bounds, Element, ElementId, ElementInputHandler, Entity, FontStyle, FontWeight, GlobalElementId,
    Hsla, InspectorElementId, LayoutId, Pixels, ShapedLine, SharedString, Style, TextAlign, TextRun,
    UnderlineStyle, Window, fill, point, px, relative, size,
};
use syntax::Kind;

use super::{EditorEvent, EditorView, mouse::BAR_WIDTH};
use crate::theme;

/// What the last frame showed, for finding the text under the mouse.
pub(super) struct Drawn {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) text_left: Pixels,
    pub(super) first: usize,
    pub(super) lines: Vec<DrawnLine>,
}

pub(super) struct DrawnLine {
    start: usize,
    display: DisplayLine,
    shaped: ShapedLine,
}

impl DrawnLine {
    pub(super) fn x(&self, offset: usize) -> Pixels {
        self.shaped.x_for_index(self.display.to_display(offset.saturating_sub(self.start)))
    }

    pub(super) fn offset(&self, x: Pixels) -> usize {
        // A placeholder is longer than the empty text it stands for.
        let index = self.shaped.closest_index_for_x(x).min(self.display.text.len());
        self.start + self.display.from_display(index)
    }
}

pub(super) struct EditorElement(pub(super) Entity<EditorView>);

pub(super) struct Frame {
    first: usize,
    lines: Vec<DrawnLine>,
    numbers: Vec<ShapedLine>,
    text_left: Pixels,
    top: f64,
    left: Pixels,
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
        style.size.height = relative(1.).into();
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
                let line = view.editor.position().line as f32;
                let top = bounds.top() + view.line_height() * line;
                cx.emit(EditorEvent::Reveal(top..top + view.line_height()));
            }
            view.colors.show(frame.first..frame.first + frame.lines.len());
            view.color(cx);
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
        let view = self.0.read(cx);
        let line_height = view.line_height();
        let (single_line, is_cell) = (view.single_line, view.is_cell);
        let selections = view.editor.selections().to_vec();
        let end = frame.lines.last().map_or(0, |l| l.start + l.display.text.len());
        let begin = frame.lines.first().map_or(0, |l| l.start);
        let from = view.matches.partition_point(|m| m.end < begin);
        let to = view.matches.partition_point(|m| m.start <= end);
        let matches = view.matches[from.min(to)..to].to_vec();

        let y = |index: usize| bounds.top() + line_height * ((frame.first + index) as f64 - frame.top) as f32;
        let across = |y| Bounds::new(point(bounds.left(), y), size(bounds.size.width, line_height));
        let text_area =
            Bounds::from_corners(point(frame.text_left - px(4.), bounds.top()), bounds.bottom_right());
        let origin = frame.text_left - frame.left;
        let shows = |line: &DrawnLine, at: usize, next: Option<usize>| {
            at >= line.start && next.is_none_or(|n| at < n)
        };

        for (i, line) in frame.lines.iter().enumerate() {
            let next = frame.lines.get(i + 1).map(|l| l.start);
            if let [only] = selections.as_slice()
                && only.is_empty()
                && !single_line
                && (!is_cell || focused)
                && shows(line, only.head, next)
            {
                window.paint_quad(fill(across(y(i)), theme::current_line()));
            }
        }
        window.with_content_mask(Some(gpui::ContentMask { bounds: text_area }), |window| {
            for (i, line) in frame.lines.iter().enumerate() {
                let next = frame.lines.get(i + 1).map(|l| l.start);
                let marked = matches.iter().map(|m| (m.clone(), theme::search_match()));
                let selected = selections.iter().map(|s| (s.range(), theme::selection()));
                for (range, color) in marked.chain(selected).filter(|(r, _)| !r.is_empty()) {
                    if range.end < line.start || next.is_some_and(|n| range.start >= n) {
                        continue;
                    }
                    let left = line.x(range.start);
                    // A selected line break shows as a little extra width.
                    let right = match next {
                        Some(next) if range.end >= next => line.shaped.width() + px(6.),
                        _ => line.x(range.end),
                    };
                    let area = Bounds::from_corners(
                        point(origin + left, y(i)),
                        point(origin + right, y(i) + line_height),
                    );
                    window.paint_quad(fill(area, color));
                }
                // Missing glyphs are drawn as boxes, so errors here only concern the GPU atlas.
                let _ =
                    line.shaped.paint(point(origin, y(i)), line_height, TextAlign::Left, None, window, cx);
            }
            for (i, line) in frame.lines.iter().enumerate().filter(|_| focused) {
                let next = frame.lines.get(i + 1).map(|l| l.start);
                for s in selections.iter().filter(|s| shows(line, s.head, next)) {
                    let at = point(origin + line.x(s.head), y(i));
                    window.paint_quad(fill(Bounds::new(at, size(px(2.), line_height)), theme::cursor()));
                }
            }
        });
        for (i, number) in frame.numbers.iter().enumerate() {
            let at = point(frame.text_left - px(16.) - number.width(), y(i));
            let _ = number.paint(at, line_height, TextAlign::Left, None, window, cx);
        }

        let (first, text_left) = (frame.first, frame.text_left);
        let lines = std::mem::take(&mut frame.lines);
        let bar = self.0.update(cx, |view, _| {
            view.drawn = Some(Drawn { bounds, text_left, first, lines });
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
        if self.is_cell {
            self.top = 0.;
        } else if self.reveal {
            let line = cursor_line as f64;
            self.top = self.top.min(line).max(line + 1. - rows.max(1.));
        }
        // Allow scrolling until only the last line is left, as VS Code does.
        self.top = self.top.clamp(0., (count - 1) as f64);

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

        self.resolve_marks();
        let mut first = self.top as usize;
        let mut last = (first + rows.ceil() as usize + 1).min(count);
        if self.is_cell {
            // Only what can be seen of it.
            let seen = window.content_mask().bounds.intersect(&bounds);
            first = ((seen.top() - bounds.top()) / line_height).max(0.) as usize;
            last = ((seen.bottom() - bounds.top()) / line_height).max(0.).ceil() as usize;
            (first, last) = (first.min(count), last.clamp(first.min(count), count));
        }
        let mut lines = vec![];
        let mut numbers = vec![];
        for index in first..last {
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
            let shaped = if count == 1 && display.text.is_empty() && !self.placeholder.is_empty() {
                let hint = self.placeholder.to_string();
                let runs = [run(hint.len(), theme::muted().into())];
                shape(window, hint, &runs)
            } else {
                shape(window, display.text.clone(), &runs)
            };
            lines.push(DrawnLine { start, display, shaped });

            let number = (index + 1).to_string();
            let color = if index == cursor_line { theme::text() } else { theme::line_number() };
            if self.line_numbers {
                let runs = [run(number.len(), color.into())];
                numbers.push(shape(window, number, &runs));
            }
        }

        let digits = count.to_string().len().max(3);
        let widest = shape(window, "0".repeat(digits), &[run(digits, style.color)]);
        let gutter = if self.line_numbers { widest.width() + px(32.) } else { px(6.) };
        let text_left = bounds.left() + gutter;
        let width = bounds.right() - text_left;
        if std::mem::take(&mut self.reveal)
            && let Some(line) = cursor_line.checked_sub(first).and_then(|i| lines.get(i))
        {
            let x = line.x(cursor);
            self.left = self.left.min(x).max(x + px(24.) - width);
        }
        let widest = lines.iter().map(|l| l.shaped.width()).fold(px(0.), Pixels::max);
        self.left = self.left.min(widest - width / 2.).max(px(0.));
        Frame { first, lines, numbers, text_left, top: self.top, left: self.left }
    }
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
