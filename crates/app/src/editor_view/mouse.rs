//! Clicking, dragging and scrolling.

use editor::Selection;
use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent,
    Window, point, px, size,
};

use super::{EditorEvent, EditorView};
use crate::{clipboard, menu::ShowFieldMenu};

/// Keys for moving and typing, the same as in VS Code. Menu items bring their own keys.
/// Of the scroll bar.
pub(super) const BAR_WIDTH: f32 = 14.;

impl EditorView {
    /// The text offset nearest to a point in the window.
    pub(super) fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let drawn = self.drawn.as_ref()?;
        let row = drawn.above + ((position.y - drawn.bounds.top()) / self.line_height()) as f64;
        let index = row.max(0.) as usize;
        let line = drawn.lines.get(index).or(drawn.lines.last())?;
        let offset = line.offset(position.x - drawn.text_left + self.left);
        Some(offset.min(self.editor.buffer().len()))
    }

    pub(super) fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.keep_cursor();
        if let Some(bar) = self.scroll_bar().filter(|bar| event.position.x >= bar.left()) {
            let inside = bar.top() <= event.position.y && event.position.y <= bar.bottom();
            self.grabbed = Some(if inside { event.position.y - bar.top() } else { bar.size.height / 2. });
            return self.drag_bar(event.position.y, cx);
        }
        if self.grab_minimap(event.position) {
            return cx.notify();
        }
        if let Some(line) = self.header_at(event.position.y) {
            return self.update(cx, |e| {
                e.go_to_line(line, 0);
                vec![]
            });
        }
        if self.click_fold(event.position, cx) {
            return;
        }
        let Some(at) = self.offset_at(event.position) else { return };
        let picked = match event.click_count {
            1 => at..at,
            2 => self.editor.word_at(at),
            _ => {
                let text = self.editor.snapshot();
                let line = text.rope().byte_to_line(at);
                // With what is folded into it.
                let next = self.folds.hidden.next(line);
                let end =
                    if next < text.rope().len_lines() { text.rope().line_to_byte(next) } else { text.len() };
                text.rope().line_to_byte(line)..end
            }
        };
        let mut selections = if event.modifiers.alt { self.editor.selections().to_vec() } else { vec![] };
        if event.modifiers.shift && event.click_count == 1 {
            let anchor = self.editor.newest().anchor;
            self.drag = Some(anchor..anchor);
            selections.push(Selection::new(anchor, at));
        } else {
            selections.push(Selection::new(picked.start, picked.end));
            self.drag = Some(picked);
        }
        self.composing = None;
        self.select_by_hand(selections);
        cx.notify();
    }

    pub(super) fn right_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if let Some(at) = self.offset_at(event.position)
            && !self.editor.selections().iter().any(|s| s.range().start <= at && at <= s.range().end)
        {
            self.select_by_hand(vec![Selection::cursor(at)]);
        }
        if self.single_line {
            // Fields are in many places, and all have the same menu.
            window.dispatch_action(Box::new(ShowFieldMenu(event.position)), cx);
        } else {
            cx.emit(EditorEvent::MenuWanted(event.position));
        }
        cx.notify();
    }

    pub(super) fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.editor.selections().iter().any(|s| !s.is_empty());
        if self.drag.take().is_some() && selected && !self.masked {
            if self.copies_much() {
                let editor = self.editor.clone();
                return clipboard::offer_selection_later(move || editor.copy(), cx);
            }
            clipboard::offer_selection(self.editor.copy(), cx);
        }
    }

    /// Pastes what is selected, here or in another program, where the mouse is.
    pub(super) fn middle_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_copying(cx);
        let (Some(text), Some(at)) = (clipboard::pasted_selection(cx), self.offset_at(event.position)) else {
            return;
        };
        window.focus(&self.focus, cx);
        self.select_by_hand(vec![Selection::cursor(at)]);
        self.paste_item(text, cx);
    }

    pub(super) fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            self.grabbed = None;
            self.map_grabbed = None;
        }
        if self.map_grabbed.is_some() {
            self.drag_minimap(event.position.y);
            return cx.notify();
        }
        if self.grabbed.is_some() {
            return self.drag_bar(event.position.y, cx);
        }
        let (Some(origin), Some(at)) = (self.drag.clone(), self.offset_at(event.position)) else { return };
        // Keep the word or line that was picked first inside the selection.
        let selection = if at < origin.start {
            Selection::new(origin.end, at)
        } else {
            Selection::new(origin.start, at.max(origin.end))
        };
        self.select_by_hand(vec![selection]);
        self.reveal = true;
        cx.notify();
    }

    /// Where the part of the scroll bar is that can be moved, if not all lines fit.
    pub(super) fn scroll_bar(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.drawn.as_ref()?.bounds;
        let all = self.drawn.as_ref()?.all_rows;
        let rows = bounds.size.height / self.line_height();
        if self.single_line || self.is_cell || all <= rows {
            return None;
        }
        let beyond = if self.looks.past_end { all - 1. } else { all - rows };
        let height = (bounds.size.height * (rows / (beyond + rows))).max(px(28.));
        let place = (self.top_row() / self.scroll_end()).min(1.) as f32;
        let top = bounds.top() + (bounds.size.height - height) * place;
        Some(Bounds::new(point(bounds.right() - px(BAR_WIDTH), top), size(px(BAR_WIDTH), height)))
    }

    /// What `top_row` is at most, about.
    pub(super) fn scroll_end(&self) -> f64 {
        let lines = self.row_count();
        if !self.looks.past_end
            && self.wrap_width.is_none()
            && let Some(drawn) = &self.drawn
        {
            let rows = (drawn.bounds.size.height / self.line_height()) as f64;
            return (lines as f64 - rows).max(1.);
        }
        // The last line may have many rows, and be the only one.
        if self.wrap_width.is_some() { lines as f64 } else { (lines - 1).max(1) as f64 }
    }

    fn drag_bar(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let (Some(bar), Some(grabbed), Some(drawn)) = (self.scroll_bar(), self.grabbed, &self.drawn) else {
            return;
        };
        let room = drawn.bounds.size.height - bar.size.height;
        let share = ((y - grabbed - drawn.bounds.top()) / room).clamp(0., 1.) as f64;
        self.set_top_row(share * self.scroll_end());
        cx.notify();
    }

    pub(super) fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(self.line_height());
        if !self.is_cell {
            let rows = -(delta.y / self.line_height()) as f64;
            self.resolve_folds();
            match self.wrapping(window) {
                Some(wrapping) => self.top = wrapping.moved(self.top, rows),
                None => self.set_top_row(self.top_row() + rows),
            }
        }
        self.left -= delta.x;
        cx.notify();
    }
}
