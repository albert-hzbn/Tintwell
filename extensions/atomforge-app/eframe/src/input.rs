//! What the user does, as the program understands it.

use std::{path::PathBuf, sync::Arc};

use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, TouchPhase, vec2};
use extension::program::Input;

/// What is held, and where the mouse is.
#[derive(Default)]
pub struct Hands {
    at: Pos2,
    held: Modifiers,
    pressed: Vec<PointerButton>,
    keys: Vec<Key>,
    clipboard: String,
    pub is_focused: bool,
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// The key with the editor's name for it.
fn key(name: &str) -> Option<Key> {
    let known = match name {
        "up" => Key::ArrowUp,
        "down" => Key::ArrowDown,
        "left" => Key::ArrowLeft,
        "right" => Key::ArrowRight,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "add" => Key::Plus,
        "subtract" => Key::Minus,
        "divide" => Key::Slash,
        "decimal" => Key::Period,
        // The others only differ in that they begin with a capital letter.
        name => {
            let mut letters = name.chars();
            let first = letters.next()?;
            return Key::from_name(&format!("{}{}", first.to_ascii_uppercase(), letters.as_str()));
        }
    };
    Some(known)
}

fn button(number: u8) -> Option<PointerButton> {
    use PointerButton::*;
    [Primary, Secondary, Middle, Extra1, Extra2].get(number as usize).copied()
}

impl Hands {
    pub fn new(is_focused: bool) -> Hands {
        Hands { is_focused, ..Default::default() }
    }

    /// Whether the program has to see what came before first. When frames take long, a whole drag may come in one, and
    /// egui forgets how far the mouse went if a button changes in the same frame.
    pub fn needs_frame(&self, input: &Input, raw: &egui::RawInput) -> bool {
        let has = |is: fn(&Event) -> bool| raw.events.iter().any(is);
        match input {
            Input::Move { .. } => has(|event| matches!(event, Event::PointerButton { pressed: true, .. })),
            Input::Button { down: false, .. } => has(|event| matches!(event, Event::PointerMoved(_))),
            _ => false,
        }
    }

    /// Adds an event to what the program gets in the next frame. Places are in pixels.
    pub fn take(&mut self, input: Input, pixels_per_point: f32, raw: &mut egui::RawInput) {
        let events = &mut raw.events;
        let modifiers = self.held;
        match input {
            Input::Move { x, y } => {
                self.at = Pos2::new(x, y) / pixels_per_point;
                events.push(Event::PointerMoved(self.at));
            }
            Input::Leave => events.push(Event::PointerGone),
            Input::Button { button: number, down } => {
                let Some(button) = button(number) else { return };
                if self.pressed.contains(&button) != down {
                    self.pressed.retain(|pressed| *pressed != button);
                    self.pressed.extend(down.then_some(button));
                    events.push(Event::PointerButton { pos: self.at, button, pressed: down, modifiers });
                }
            }
            Input::Wheel { x, y } => events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(x, y),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Wheel,
                modifiers,
            }),
            Input::Key { key: name, down } => {
                let Some(key) = key(&name) else { return };
                let repeat = self.keys.contains(&key);
                self.keys.retain(|held| *held != key);
                self.keys.extend(down.then_some(key));
                match key {
                    Key::C if down && modifiers.command_only() => events.push(Event::Copy),
                    Key::X if down && modifiers.command_only() => events.push(Event::Cut),
                    Key::V if down && modifiers.command_only() => {
                        if !self.clipboard.is_empty() {
                            events.push(Event::Paste(self.clipboard.replace("\r\n", "\n")));
                        }
                    }
                    key => {
                        events.push(Event::Key { key, physical_key: None, pressed: down, repeat, modifiers })
                    }
                }
            }
            Input::Holding { control, shift, alt, command } => {
                let is_mac = cfg!(target_os = "macos");
                self.held = Modifiers {
                    alt,
                    ctrl: control,
                    shift,
                    mac_cmd: is_mac && command,
                    command: if is_mac { command } else { control },
                };
                events.push(Event::ModifiersChanged(self.held));
            }
            Input::Text(text) => {
                if !modifiers.command && !text.chars().any(char::is_control) {
                    events.push(Event::Text(text));
                }
            }
            Input::Focus(is_focused) => {
                self.is_focused = is_focused;
                if !is_focused {
                    let modifiers = Modifiers::NONE;
                    for button in self.pressed.drain(..) {
                        events.push(Event::PointerButton { pos: self.at, button, pressed: false, modifiers });
                    }
                    for key in self.keys.drain(..) {
                        let (physical_key, pressed, repeat) = (None, false, false);
                        events.push(Event::Key { key, physical_key, pressed, repeat, modifiers });
                    }
                    self.held = modifiers;
                    events.push(Event::ModifiersChanged(modifiers));
                }
                events.push(Event::WindowFocused(is_focused));
            }
            Input::Clipboard(text) => self.clipboard = text,
            Input::Drop(files) => raw.dropped_files.extend(
                files.into_iter().map(|file| Arc::new(Dropped(file.into())) as egui::DroppedFileHandle),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_names_of_the_editor() {
        let names =
            ["a", "enter", "escape", "delete", "space", "pageup", "f5", "f12", "7", "+", "up", "insert"];
        let known = names.map(|name| key(name).unwrap_or_else(|| panic!("{name}")));
        use Key::*;
        assert_eq!(known, [A, Enter, Escape, Delete, Space, PageUp, F5, F12, Num7, Plus, ArrowUp, Insert]);
        assert_eq!((key("é"), key("")), (None, None));
    }

    #[test]
    fn a_quick_drag_has_a_frame_for_each_part() {
        let (mut hands, mut raw) = (Hands::new(true), egui::RawInput::default());
        let to = |x| Input::Move { x, y: 0. };
        let button = |down| Input::Button { button: 0, down };
        let mut frames = vec![];
        for input in [to(1.), button(true), to(2.), to(3.), button(false), button(true), button(false)] {
            let needs = hands.needs_frame(&input, &raw);
            if needs {
                raw.events.clear();
            }
            frames.push(needs);
            hands.take(input, 1., &mut raw);
        }
        assert_eq!(frames, [false, false, true, false, true, false, false]);
    }

    #[test]
    fn everything_is_let_go_when_the_keys_go_elsewhere() {
        let (mut hands, mut raw) = (Hands::default(), egui::RawInput::default());
        let held = Input::Holding { control: true, shift: false, alt: false, command: false };
        let down = |key: &str| Input::Key { key: key.into(), down: true };
        let all = [held, down("c"), down("g"), Input::Button { button: 0, down: true }, Input::Focus(false)];
        all.into_iter().for_each(|input| hands.take(input, 2., &mut raw));
        assert!(raw.events.contains(&Event::Copy));
        assert!(
            raw.events.iter().any(|event| matches!(event, Event::Key { key: Key::G, pressed: false, .. }))
        );
        assert!(raw.events.iter().any(|event| matches!(event, Event::PointerButton { pressed: false, .. })));
        assert_eq!((hands.held, hands.pressed.len()), (Modifiers::NONE, 0));
    }
}
