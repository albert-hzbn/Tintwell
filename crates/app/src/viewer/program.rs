//! Programs with controls of their own: showing their picture, and passing on the keys and the mouse.

use std::time::Duration;

use extension::{
    Answer, Ask,
    program::{Drive, Driven, Input},
};
use gpui::{
    Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Entity, ExternalPaths, Hitbox,
    HitboxBehavior, IntoElement, KeyDownEvent, KeyUpEvent, Modifiers, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    Task, Window, canvas, div, prelude::*,
};

use super::{Viewer, ViewerEvent};
use crate::{
    clipboard::{self, Pasted},
    theme,
};

/// How many lines a step of the wheel has, and a line in pixels for wheels without steps.
const LINES: f32 = 3.;
const LINE: f32 = 20.;

/// How long a program has for saving before it seems to ask for something, and how often to look.
const SAVING: Duration = Duration::from_secs(3);
const LOOK: Duration = Duration::from_millis(50);

/// A program as it runs.
#[derive(Default)]
pub(super) struct Program {
    /// What the user did that it does not know yet.
    waiting: Vec<Input>,
    /// Where in it a paste belongs that has not arrived. It has to wait with all that follows.
    paste_at: Option<usize>,
    /// The size of the view in pixels, and how many a point has.
    size: (u32, u32),
    scale: f32,
    bounds: Bounds<Pixels>,
    is_on_screen: bool,
    is_focused: bool,
    held: Modifiers,
    pressed: Vec<MouseButton>,
    is_inside: bool,
    cursor: CursorStyle,
    is_unsaved: bool,
    /// How many times it has answered.
    frames: usize,
}

fn number(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::Navigate(gpui::NavigationDirection::Back) => 3,
        MouseButton::Navigate(gpui::NavigationDirection::Forward) => 4,
    }
}

impl Program {
    pub(super) fn is_unsaved(&self) -> bool {
        self.is_unsaved
    }

    fn has_news(&self) -> bool {
        self.paste_at.unwrap_or(self.waiting.len()) > 0
    }

    fn take_news(&mut self) -> Vec<Input> {
        let end = self.paste_at.as_mut().map_or(self.waiting.len(), std::mem::take);
        self.waiting.drain(..end).collect()
    }

    /// Puts what was pasted before the key that pasted it.
    fn arrived(&mut self, text: Option<String>) {
        if let Some(at) = self.paste_at.take()
            && let Some(text) = text
        {
            self.waiting.insert(at, Input::Clipboard(text));
        }
    }

    fn hold(&mut self, held: Modifiers) {
        if std::mem::replace(&mut self.held, held) != held {
            let Modifiers { control, shift, alt, platform, .. } = held;
            self.waiting.push(Input::Holding { control, shift, alt, command: platform });
        }
    }

    fn go_to(&mut self, at: Point<Pixels>) {
        self.is_inside = true;
        let from = at - self.bounds.origin;
        let [x, y] = [from.x, from.y].map(|at| f32::from(at) * self.scale);
        // While the program is busy, only the last place matters.
        if matches!(self.waiting.last(), Some(Input::Move { .. })) {
            self.waiting.pop();
        }
        self.waiting.push(Input::Move { x, y });
    }

    fn leave(&mut self) {
        if std::mem::take(&mut self.is_inside) {
            self.waiting.push(Input::Leave);
        }
    }

    fn release(&mut self, button: MouseButton) {
        if let Some(at) = self.pressed.iter().position(|pressed| *pressed == button) {
            self.pressed.remove(at);
            self.waiting.push(Input::Button { button: number(button), down: false });
        }
    }

    fn turn_wheel(&mut self, delta: ScrollDelta) {
        let by = match delta {
            ScrollDelta::Lines(lines) => [lines.x / LINES, lines.y / LINES],
            ScrollDelta::Pixels(pixels) => [pixels.x, pixels.y].map(|by| f32::from(by) / LINE / LINES),
        };
        if let Some(Input::Wheel { x, y }) = self.waiting.last_mut() {
            *x += by[0];
            *y += by[1];
        } else {
            self.waiting.push(Input::Wheel { x: by[0], y: by[1] });
        }
    }
}

impl Viewer {
    /// Where the shown file is on this computer.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Whether a program with controls of its own is shown.
    pub fn is_program(&self) -> bool {
        self.program.is_some()
    }

    /// How many frames the program has made, while it is on the screen.
    pub fn frames(&self) -> Option<usize> {
        self.program.as_ref().filter(|program| program.is_on_screen).map(|program| program.frames)
    }

    /// Whether the program has something that would be lost without saving.
    pub(crate) fn is_unsaved(&self) -> bool {
        self.program.as_ref().is_some_and(Program::is_unsaved)
    }

    pub(super) fn show_program(&mut self, cx: &mut Context<Self>) {
        self.program = Some(Program::default());
        cx.emit(ViewerEvent::ProgramShown);
    }

    /// Stops asking for frames, while nobody can see them.
    pub(super) fn rest_program(&mut self) {
        if let Some(program) = &mut self.program {
            program.is_on_screen = false;
            self.clock = None;
        }
    }

    /// Tells the program to save. The result is whether it has done so soon, as it may have to ask for a name.
    pub(crate) fn save_program(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let hold = |control| Input::Holding { control, shift: false, alt: false, command: false };
        let press = |down| Input::Key { key: "s".into(), down };
        let change = |program: &mut Program| {
            program.held = Modifiers::default();
            program.waiting.extend([hold(true), press(true), press(false), hold(false)]);
        };
        self.with_program(change, cx);
        cx.spawn(async move |this, cx| {
            for _ in 0..SAVING.as_millis() / LOOK.as_millis() {
                cx.background_executor().timer(LOOK).await;
                let is_unsaved = this.read_with(cx, |this, _| this.program.as_ref().map(|p| p.is_unsaved));
                match is_unsaved {
                    Ok(Some(true)) => {}
                    Ok(Some(false)) => return true,
                    _ => return false,
                }
            }
            false
        })
    }

    /// Does something with the program, and lets it answer.
    fn with_program(&mut self, change: impl FnOnce(&mut Program), cx: &mut Context<Self>) {
        if let Some(program) = &mut self.program {
            change(program);
        }
        self.drive(false, cx);
    }

    /// Asks for the next frame if there is a reason to. The one before is answered first, so that a slow program is
    /// not asked more than it can do.
    fn drive(&mut self, is_due: bool, cx: &mut Context<Self>) {
        let again = self.pictures.is_empty();
        let Some(program) = self.program.as_mut().filter(|program| program.is_on_screen) else { return };
        let is_fit = self.pictures.values().all(|picture| picture.size == program.size);
        if self.drawing || !(is_due || again || !is_fit || program.has_news()) {
            return;
        }
        self.drawing = true;
        self.clock = None;
        let (width, height) = program.size;
        let events = program.take_news();
        let scale = program.scale;
        let dark = Some(!theme::current().light);
        let drive = Drive { width, height, scale, again: again || !is_fit, dark, events, got: None };
        let answer = self.ask(Ask::Drive(drive));
        let fetch = self.far.as_ref().map(|far| far.fetch.clone());
        let opening = self.opening;
        cx.spawn(async move |this, cx| {
            let mut answer = answer.await;
            // Its dialogs show the files of the host, which come here when it needs them.
            while let Ok(Answer::Driven(Driven { needs: Some(path), .. })) = &answer {
                let (path, fetch) = (path.clone(), fetch.clone());
                let got = cx.background_spawn(async move {
                    match fetch {
                        Some(fetch) => fetch(&path).err().unwrap_or_default(),
                        None => "it is not on this computer".into(),
                    }
                });
                let drive = Drive { got: Some(got.await), ..Drive::default() };
                let next = this
                    .read_with(cx, |this, _| (this.opening == opening).then(|| this.ask(Ask::Drive(drive))));
                let Ok(Some(next)) = next else { return };
                answer = next.await;
            }
            let _ = this.update(cx, |this, cx| {
                if this.opening != opening {
                    return;
                }
                this.drawing = false;
                match answer {
                    Ok(Answer::Driven(driven)) => this.show_driven(driven, (width, height), cx),
                    Ok(Answer::Failed { reason }) => {
                        this.fail(reason, cx);
                        cx.notify();
                    }
                    _ => {
                        this.fail("the extension gave no picture".into(), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn show_driven(&mut self, driven: Driven, asked: (u32, u32), cx: &mut Context<Self>) {
        let Driven { width, height, cursor, copied, shown, unsaved, ended, wait, pixels, .. } = driven;
        if ended {
            return cx.emit(ViewerEvent::Ended);
        }
        if let Some(text) = copied {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        shown.into_iter().for_each(|what| cx.emit(ViewerEvent::ShowElsewhere(what)));
        let Some(program) = &mut self.program else { return };
        program.frames += 1;
        if std::mem::replace(&mut program.is_unsaved, unsaved) != unsaved {
            cx.emit(ViewerEvent::Unsaved(unsaved));
        }
        if !program.is_on_screen {
            return;
        }
        let cursor = match cursor.as_str() {
            "text" => CursorStyle::IBeam,
            "hand" => CursorStyle::PointingHand,
            "cross" => CursorStyle::Crosshair,
            "sideways" => CursorStyle::ResizeLeftRight,
            "upwards" => CursorStyle::ResizeUpDown,
            _ => CursorStyle::Arrow,
        };
        let mut has_changed = std::mem::replace(&mut program.cursor, cursor) != cursor;
        if (1..=8192).contains(&width) && (1..=8192).contains(&height) {
            self.replace_picture(0, (width, height), asked, pixels);
            has_changed = true;
        }
        // The window is only drawn anew if it looks different.
        if has_changed {
            cx.notify();
        }
        let timer = cx.background_executor().timer(Duration::from_millis(wait.max(1) as u64));
        self.clock = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| this.drive(true, cx));
        }));
        self.drive(false, cx);
    }

    /// Notes where the program is on the screen.
    fn lay_out_program(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.old.drain(..).for_each(|image| cx.drop_image(image, Some(window)));
        let has_keys = self.focus.is_focused(window) && window.is_window_active();
        let Some(program) = &mut self.program else { return };
        program.scale = window.scale_factor();
        let pixels = |side: Pixels| (f32::from(side) * program.scale).round().clamp(1., 8192.) as u32;
        program.size = (pixels(bounds.size.width), pixels(bounds.size.height));
        program.bounds = bounds;
        let was_on_screen = std::mem::replace(&mut program.is_on_screen, true);
        if std::mem::replace(&mut program.is_focused, has_keys) != has_keys {
            program.waiting.push(Input::Focus(has_keys));
            if !has_keys {
                program.held = Modifiers::default();
                program.pressed.clear();
            }
        }
        self.drive(!was_on_screen, cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let Modifiers { control, shift, alt, platform, .. } = keystroke.modifiers;
        let pastes = keystroke.key == "v" && (control || platform) || keystroke.key == "insert" && shift;
        let pasted = pastes.then(|| clipboard::pasted(cx)).flatten();
        let clipboard = pasted.as_ref().and_then(|pasted| pasted.item()?.text());
        // While one is on its way, pressing the key again does nothing more.
        let is_free = self.program.as_ref().is_some_and(|program| program.paste_at.is_none());
        let coming = pasted.filter(|pasted| is_free && matches!(pasted, Pasted::Coming(_)));
        let is_coming = coming.is_some();
        if let Some(coming) = coming {
            let opening = self.opening;
            cx.spawn(async move |this, cx| {
                coming.clone().arrives().await;
                let text = cx.background_spawn(async move { coming.item()?.text() }).await;
                let _ = this.update(cx, |this, cx| {
                    if this.opening == opening {
                        this.with_program(|program| program.arrived(text), cx);
                    }
                });
            })
            .detach();
        }
        // With AltGr, both are held.
        let types = !platform && control == alt;
        let typed = keystroke.key_char.as_ref().filter(|text| types && !text.chars().any(char::is_control));
        let change = |program: &mut Program| {
            program.hold(keystroke.modifiers);
            if is_coming {
                program.paste_at = Some(program.waiting.len());
            }
            program.waiting.extend(clipboard.map(Input::Clipboard));
            program.waiting.push(Input::Key { key: keystroke.key.clone(), down: true });
            program.waiting.extend(typed.cloned().map(Input::Text));
        };
        self.with_program(change, cx);
        cx.stop_propagation();
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.clone();
        self.with_program(|program| program.waiting.push(Input::Key { key, down: false }), cx);
    }

    fn dropped(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let files = files.paths().iter().map(|path| path.to_string_lossy().into_owned()).collect();
        let at = window.mouse_position();
        let change = |program: &mut Program| {
            program.go_to(at);
            program.waiting.push(Input::Drop(files));
        };
        self.with_program(change, cx);
    }

    pub(super) fn render_program(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let painted = view.clone();
        div()
            // Its keys belong to it as those of a terminal do.
            .key_context("Program Terminal")
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                this.with_program(|program| program.hold(event.modifiers), cx);
            }))
            .on_drop(cx.listener(Self::dropped))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        view.update(cx, |view, cx| view.lay_out_program(bounds, window, cx));
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |bounds, hitbox, window, cx| paint(&painted, bounds, &hitbox, window, cx),
                )
                .size_full(),
            )
    }
}

fn paint(
    view: &Entity<Viewer>,
    bounds: Bounds<Pixels>,
    hitbox: &Hitbox,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let this = view.read(cx);
    let Some(program) = &this.program else { return };
    window.set_cursor_style(program.cursor, hitbox);
    if let Some(picture) = this.pictures.get(&0) {
        // While the size changes, the last picture stays as it was instead of getting blurred.
        let size = picture.size;
        let side = |pixels: u32| gpui::px(pixels as f32 / program.scale);
        let area = Bounds::new(bounds.origin, gpui::size(side(size.0), side(size.1)));
        let image = picture.image.clone();
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            let _ = window.paint_image(area, area, Default::default(), image, 0, false);
        });
    }
    let (at, there) = (hitbox.clone(), view.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && at.is_hovered(window) {
            there.update(cx, |this, cx| {
                window.focus(&this.focus, cx);
                let change = |program: &mut Program| {
                    program.hold(event.modifiers);
                    program.go_to(event.position);
                    if !program.pressed.contains(&event.button) {
                        program.pressed.push(event.button);
                        program.waiting.push(Input::Button { button: number(event.button), down: true });
                    }
                };
                this.with_program(change, cx);
            });
            // The view behind this would take the keys.
            window.prevent_default();
            cx.stop_propagation();
        }
    });
    let there = view.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            there.update(cx, |this, cx| {
                if this.program.as_ref().is_some_and(|program| program.pressed.contains(&event.button)) {
                    let change = |program: &mut Program| {
                        program.go_to(event.position);
                        program.release(event.button);
                    };
                    this.with_program(change, cx);
                }
            });
        }
    });
    let (at, there) = (hitbox.clone(), view.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let is_here = at.is_hovered(window);
        there.update(cx, |this, cx| {
            let Some(program) = &this.program else { return };
            // What is dragged goes on outside of the view too.
            let is_dragged = !program.pressed.is_empty();
            if !is_here && !is_dragged && !program.is_inside {
                return;
            }
            let change = |program: &mut Program| {
                program.hold(event.modifiers);
                if event.pressed_button.is_none() {
                    // It was let go where nobody saw it.
                    program.pressed.clone().into_iter().for_each(|button| program.release(button));
                }
                match is_here || is_dragged {
                    true => program.go_to(event.position),
                    false => program.leave(),
                }
            };
            this.with_program(change, cx);
        });
    });
    let there = view.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            there.update(cx, |this, cx| {
                if this.program.as_ref().is_some_and(|p| p.is_inside && p.pressed.is_empty()) {
                    this.with_program(Program::leave, cx);
                }
            });
        }
    });
    let (at, there) = (hitbox.clone(), view.clone());
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && at.is_hovered(window) {
            there.update(cx, |this, cx| {
                let change = |program: &mut Program| {
                    program.hold(event.modifiers);
                    program.go_to(event.position);
                    program.turn_wheel(event.delta);
                };
                this.with_program(change, cx);
            });
            cx.stop_propagation();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    #[test]
    fn a_busy_program_hears_only_of_the_last_place_but_of_all_buttons() {
        let mut program = Program { scale: 2., ..Default::default() };
        program.go_to(point(px(1.), px(1.)));
        program.go_to(point(px(3.), px(4.)));
        program.pressed.push(MouseButton::Left);
        program.waiting.push(Input::Button { button: 0, down: true });
        program.go_to(point(px(5.), px(6.)));
        program.release(MouseButton::Left);
        program.release(MouseButton::Left);
        program.turn_wheel(ScrollDelta::Lines(point(0., 3.)));
        program.turn_wheel(ScrollDelta::Lines(point(0., 3.)));
        program.leave();
        program.leave();
        let wanted = vec![
            Input::Move { x: 6., y: 8. },
            Input::Button { button: 0, down: true },
            Input::Move { x: 10., y: 12. },
            Input::Button { button: 0, down: false },
            Input::Wheel { x: 0., y: 2. },
            Input::Leave,
        ];
        assert_eq!(program.waiting, wanted);
    }

    #[test]
    fn what_follows_a_paste_waits_until_it_has_arrived() {
        let key = |down| Input::Key { key: "v".into(), down };
        let mut program =
            Program { waiting: vec![Input::Focus(true)], paste_at: Some(1), ..Default::default() };
        program.waiting.push(key(true));
        assert_eq!(program.take_news(), [Input::Focus(true)]);
        assert!(!program.has_news());
        program.waiting.push(key(false));
        assert_eq!(program.take_news(), []);
        program.arrived(Some("text".into()));
        assert!(program.has_news());
        assert_eq!(program.take_news(), [Input::Clipboard("text".into()), key(true), key(false)]);
    }
}
