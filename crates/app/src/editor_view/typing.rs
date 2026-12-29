//! What the system's input methods need, also for composing characters.

use std::ops::Range;

use editor::Selection;
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point};
use text::Snapshot;

use super::EditorView;

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.editor.snapshot();
        let range = Self::from_utf16(&text, &range);
        *actual = Some(Self::to_utf16(&text, &range));
        Some(text.rope().byte_slice(range).to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let newest = self.editor.newest();
        Some(UTF16Selection {
            range: Self::to_utf16(&self.editor.snapshot(), &newest.range()),
            reversed: newest.head < newest.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.as_ref().map(|r| Self::to_utf16(&self.editor.snapshot(), r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing = None;
        cx.notify();
    }

    /// Receives ordinary typing as well as finished input method text.
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if range.is_some() || self.composing.is_some() {
            self.catch_up(cx);
        }
        let range = range.map(|r| Self::from_utf16(&self.editor.snapshot(), &r)).or(self.composing.take());
        if let Some(range) = range {
            return self.update(cx, |e| e.replace(range, text));
        }
        let text = text.to_owned();
        self.run(move |e| e.type_text(&text), false, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.catch_up(cx);
        let range = range
            .map(|r| Self::from_utf16(&self.editor.snapshot(), &r))
            .or(self.composing.take())
            .unwrap_or(self.editor.newest().range());
        let start = range.start;
        self.update(cx, |e| {
            let changes = e.replace(range, text);
            if let Some(selected) = selected {
                // Given in UTF-16 units from the start of the composed text.
                let byte = |units: usize| {
                    let mut left = units;
                    let fits = text.char_indices().find(|(_, c)| {
                        let done = left == 0;
                        left = left.saturating_sub(c.len_utf16());
                        done
                    });
                    start + fits.map_or(text.len(), |(i, _)| i)
                };
                e.select(vec![Selection::new(byte(selected.start), byte(selected.end))]);
            }
            changes
        });
        self.composing = (!text.is_empty()).then(|| start..start + text.len());
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let text = self.editor.snapshot();
        let range = Self::from_utf16(&text, &range);
        let drawn = self.drawn.as_ref()?;
        let line_height = self.line_height();
        let index = drawn.lines.partition_point(|row| row.start() <= range.start).checked_sub(1)?;
        let row = &drawn.lines[index];
        let y = drawn.bounds.top() + line_height * (index as f64 - drawn.above) as f32;
        let left = drawn.text_left - self.left;
        Some(Bounds::from_corners(
            point(left + row.x(range.start), y),
            point(left + row.x(range.end), y + line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_at(at)?;
        Some(Self::to_utf16(&self.editor.snapshot(), &(offset..offset)).start)
    }
}

impl EditorView {
    /// Reads a UTF-16 range, as input methods use, as bytes.
    fn from_utf16(text: &Snapshot, range: &Range<usize>) -> Range<usize> {
        let rope = text.rope();
        let byte = |at: usize| rope.char_to_byte(rope.utf16_cu_to_char(at.min(rope.len_utf16_cu())));
        byte(range.start)..byte(range.end)
    }

    fn to_utf16(text: &Snapshot, range: &Range<usize>) -> Range<usize> {
        let rope = text.rope();
        let utf16 = |at: usize| rope.char_to_utf16_cu(rope.byte_to_char(at));
        utf16(range.start)..utf16(range.end)
    }
}
