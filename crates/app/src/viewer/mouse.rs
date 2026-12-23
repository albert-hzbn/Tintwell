//! What the mouse does.

use gpui::{Context, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, ScrollEvent, Window, px};

use super::{Viewer, solid::STRAIGHT, text::Spot};

pub(super) struct Drag {
    pub(super) from: Spot,
    pub(super) to: Spot,
    pub(super) clicks: usize,
}

impl Viewer {
    pub(super) fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.is_picture {
            self.pan = Some(event.position);
            if self.space.is_some() {
                if event.click_count == 2 {
                    self.turned.turn = STRAIGHT;
                    self.reset_zoom(cx);
                }
                return;
            }
            if let Some((_, scale)) = self.view.filter(|_| event.click_count == 2) {
                // Between the whole picture and its real size.
                let is_real = (scale - 1.).abs() < 0.001;
                self.zoom_by(if is_real { 1. / self.zoom } else { 1. / scale }, cx);
            }
            return;
        }
        let Some(spot) = self.spot_at(event.position) else { return };
        self.read_text(cx);
        self.drag = Some(Drag { from: spot, to: spot, clicks: event.click_count });
        self.select_dragged(cx);
    }

    pub(super) fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            self.pan = None;
        } else if self.video.as_ref().is_some_and(|video| video.dragged.is_some()) {
            return self.drag_time(event.position.x, cx);
        } else if self.space.as_ref().is_some_and(|space| space.is_sliding) {
            return self.slide_to(event.position.x, cx);
        }
        if let (Some(from), Some((_, scale))) = (self.pan, self.view) {
            self.pan = Some(event.position);
            if self.space.is_some() {
                return self.drag_solid(event.position - from, event.modifiers.shift, cx);
            }
            let moved = |by: Pixels| -f32::from(by) as f64 / scale;
            return self.move_by(moved(event.position.x - from.x), moved(event.position.y - from.y), cx);
        }
        let spot = self.spot_at(event.position);
        if let (Some(drag), Some(spot)) = (&mut self.drag, spot) {
            drag.to = spot;
            self.select_dragged(cx);
        }
    }

    pub(super) fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((_, scale)) = self.view else { return };
        let delta = event.delta.pixel_delta(px(40.));
        // Pictures fit the window, so there is no other use for the wheel.
        if event.modifiers.secondary(cx) || self.is_picture {
            return self.zoom_at((f32::from(delta.y) as f64 / 600.).exp(), event.position, cx);
        }
        self.move_by(-f32::from(delta.x) as f64 / scale, -f32::from(delta.y) as f64 / scale, cx);
    }
}
