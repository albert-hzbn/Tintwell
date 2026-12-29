//! Keys and the mouse.

use gpui::{
    KeyUpEvent, Keystroke, Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, point, px,
};

use crate::{Test, WIDTH};

impl Test {
    /// Presses keys, separated by spaces: `"ctrl-k h down enter"`.
    pub fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            let key = Keystroke::parse(key).unwrap();
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
            self.draw();
        }
    }

    /// Presses keys so fast that nothing in the background is done in between.
    pub fn quick_keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            let key = Keystroke::parse(key).unwrap();
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
        }
    }

    /// Presses a key and lets it go again, which matters to programs that look at what is held.
    pub fn press_key(&mut self, key: &'static str) {
        self.keys(key);
        self.event(PlatformInput::KeyUp(KeyUpEvent { keystroke: Keystroke::parse(key).unwrap() }));
        self.event(PlatformInput::ModifiersChanged(ModifiersChangedEvent::default()));
    }

    /// Types letters as an input method would send them.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let key = Keystroke { key: c.to_string(), key_char: Some(c.to_string()), ..Default::default() };
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
        }
        self.draw();
    }

    pub fn event(&mut self, event: impl Into<PlatformInput>) {
        let event = event.into();
        let _ = self.cx.update_window(self.window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
        self.draw();
    }

    pub fn click(&mut self, x: f32, y: f32, click_count: usize, modifiers: Modifiers) {
        let position = point(px(x), px(y));
        let button = MouseButton::Left;
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
    }

    /// A plain click with the left button.
    pub fn click_at(&mut self, x: f32, y: f32) {
        self.click(x, y, 1, Modifiers::default());
    }

    /// Presses another button than the left one.
    pub fn press(&mut self, button: MouseButton, x: f32, y: f32) {
        let (position, modifiers) = (point(px(x), px(y)), Modifiers::default());
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
    }

    /// Opens the menu of what is at a place, and chooses an entry of it.
    pub fn choose(&mut self, x: f32, y: f32, entry: &str) {
        self.press(MouseButton::Right, x, y);
        for _ in 0..40 {
            self.keys("down");
            if self.menu().expect("a menu").1 == Some(entry) {
                return self.keys("enter");
            }
        }
        panic!("the menu does not offer {entry}, or not now");
    }

    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32), click_count: usize) {
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        let position = point(px(from.0), px(from.1));
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        }));
        let position = point(px(to.0), px(to.1));
        self.event(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(button),
            modifiers,
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
    }

    /// Turns the wheel. A positive number goes up.
    pub fn wheel(&mut self, at: (f32, f32), by: f32, with_control: bool) {
        self.event(PlatformInput::Scroll(ScrollEvent {
            position: point(px(at.0), px(at.1)),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            modifiers: Modifiers { control: with_control, ..Default::default() },
            ..Default::default()
        }));
    }

    /// Clicks the first button in the picture, found by its color.
    pub fn click_button(&mut self) {
        let image = self.screenshot();
        let color = app::theme::button();
        let wanted = [color.r, color.g, color.b].map(|v| (v * 255.).round() as i32);
        let matches = |p: &image::Rgba<u8>| wanted.iter().zip(p.0).all(|(w, p)| (w - p as i32).abs() <= 2);
        let (x, y, _) = image.enumerate_pixels().find(|(_, _, p)| matches(p)).expect("a button");
        let scale = image.width() as f32 / WIDTH;
        let at = (x as f32 / scale + 6., y as f32 / scale + 6.);
        self.click_at(at.0, at.1);
    }
}
