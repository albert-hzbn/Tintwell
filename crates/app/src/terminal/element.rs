//! Drawing the grid of letters.

use alacritty_terminal::{
    index::Point as GridPoint,
    term::cell::Flags,
    vte::ansi::{Color, CursorShape, NamedColor},
};
use gpui::{
    App, Bounds, Element, ElementId, ElementInputHandler, Entity, FontStyle, FontWeight, GlobalElementId,
    Hsla, InspectorElementId, LayoutId, Pixels, Point, SharedString, StrikethroughStyle, Style, TextAlign,
    TextRun, UnderlineStyle, Window, fill, point, px, relative, size,
};

use super::{GridSize, TerminalView, colors::resolve};
use crate::theme;

pub(super) struct TerminalElement(pub(super) Entity<TerminalView>);

/// Text in one style, starting at a cell.
struct Batch {
    at: Point<Pixels>,
    columns: usize,
    text: String,
    run: TextRun,
    background: Option<Hsla>,
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let base = window.text_style().font();
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let focused = focus.is_focused(window);
        let zoom = self.0.read(cx).zoom;
        let font_size = px(theme::font_size() * zoom);
        let plain = |text: &str, color: Hsla| TextRun {
            len: text.len(),
            font: base.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shape = |window: &Window, text: String, run: TextRun, width| {
            window.text_system().shape_line(SharedString::from(text), font_size, &[run], width)
        };
        let measured = shape(window, "0".into(), plain("0", theme::text().into()), None).width();
        let cell = size(measured, px((theme::font_size() * 1.3 * zoom).round()));
        let origin = bounds.origin + point(px(8.), px(4.));
        let columns = ((bounds.size.width - px(12.)) / cell.width) as usize;
        let lines = ((bounds.size.height - px(8.)) / cell.height) as usize;
        self.0.update(cx, |view, _| {
            view.origin = origin;
            view.resize(GridSize { columns: columns.max(2), lines: lines.max(1), cell });
        });

        let view = self.0.read(cx);
        let mut batches: Vec<Batch> = vec![];
        let place =
            |line: i32, column: usize| origin + point(cell.width * column as f32, cell.height * line as f32);
        let cursor = {
            let term = view.term.lock();
            let content = term.renderable_content();
            let offset = content.display_offset as i32;
            // Extends the last batch only when the cell is its direct neighbour.
            let mut next = None;
            for item in content.display_iter {
                let flags = item.flags;
                if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                let bold = flags.contains(Flags::BOLD);
                let mut color = resolve(item.fg, bold, content.colors);
                let mut back = resolve(item.bg, false, content.colors);
                let mut has_back = item.bg != Color::Named(NamedColor::Background);
                if flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut color, &mut back);
                    has_back = true;
                }
                if flags.contains(Flags::DIM) {
                    color.a *= 0.66;
                }
                if content.selection.is_some_and(|s| s.contains(item.point)) {
                    (back, has_back) = (theme::selection().into(), true);
                }
                let hidden = flags.contains(Flags::HIDDEN) || item.c == '\t';
                let mut text = String::from(if hidden { ' ' } else { item.c });
                text.extend(item.zerowidth().into_iter().flatten());
                let background = has_back.then_some(back);
                let line = flags.intersects(Flags::ALL_UNDERLINES).then(|| UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: flags.contains(Flags::UNDERCURL),
                });
                if text == " " && background.is_none() && line.is_none() {
                    next = None;
                    continue;
                }
                let mut face = base.clone();
                if bold {
                    face.weight = FontWeight::BOLD;
                }
                if flags.contains(Flags::ITALIC) {
                    face.style = FontStyle::Italic;
                }
                let strike = flags.contains(Flags::STRIKEOUT);
                let run = TextRun {
                    len: text.len(),
                    font: face,
                    color,
                    background_color: None,
                    underline: line,
                    strikethrough: strike
                        .then(|| StrikethroughStyle { color: Some(color), thickness: px(1.) }),
                };
                let wide = flags.contains(Flags::WIDE_CHAR);
                let simple = !wide && item.c.is_ascii() && item.zerowidth().is_none();
                match batches.last_mut() {
                    Some(last)
                        if simple
                            && next == Some(item.point)
                            && last.background == background
                            && TextRun { len: run.len, ..last.run.clone() } == run =>
                    {
                        last.text.push_str(&text);
                        last.run.len += text.len();
                        last.columns += 1;
                    }
                    _ => batches.push(Batch {
                        at: place(item.point.line.0 + offset, item.point.column.0),
                        columns: if wide { 2 } else { 1 },
                        text,
                        run,
                        background,
                    }),
                }
                // Other scripts may not fit the grid, so each such character is placed by itself.
                next = simple.then(|| GridPoint::new(item.point.line, item.point.column + 1usize));
            }
            let cursor = content.cursor;
            (cursor.shape != CursorShape::Hidden)
                .then(|| (place(cursor.point.line.0 + offset, cursor.point.column.0), cursor.shape))
        };
        let composing = view.composing.clone();

        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for batch in &batches {
                if let Some(color) = batch.background {
                    let area = size(cell.width * batch.columns as f32, cell.height);
                    window.paint_quad(fill(Bounds::new(batch.at, area), color));
                }
            }
            for batch in batches {
                let width = (batch.columns == batch.text.len()).then_some(cell.width);
                let line = shape(window, batch.text, batch.run, width);
                let _ = line.paint(batch.at, cell.height, TextAlign::Left, None, window, cx);
            }
            let Some((at, shape_of_cursor)) = cursor else { return };
            let color = theme::cursor();
            if !composing.is_empty() {
                let run = plain(&composing, theme::text().into());
                let line = shape(window, composing, run, None);
                window.paint_quad(fill(Bounds::new(at, size(line.width(), cell.height)), theme::panel()));
                let _ = line.paint(at, cell.height, TextAlign::Left, None, window, cx);
            } else if !focused {
                window.paint_quad(gpui::outline(Bounds::new(at, cell), color, gpui::BorderStyle::Solid));
            } else {
                let area = match shape_of_cursor {
                    CursorShape::Beam => Bounds::new(at, size(px(2.), cell.height)),
                    CursorShape::Underline => {
                        Bounds::new(at + point(px(0.), cell.height - px(2.)), size(cell.width, px(2.)))
                    }
                    _ => Bounds::new(at, cell),
                };
                let see_through = Hsla { a: 0.6, ..color.into() };
                window.paint_quad(fill(area, if area.size == cell { see_through } else { color.into() }));
            }
        });
    }
}
