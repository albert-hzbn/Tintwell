//! Copying from the terminal and pasting into it, by keyboard, mouse and menu.

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    term::TermMode,
};
use gpui::{AppContext, Context, Keystroke, MouseDownEvent, MouseUpEvent, Window};

use super::{TerminalEvent, TerminalView};
use crate::{
    clipboard::{self, Pasted},
    editor_view::{AT_ONCE, Copy, Paste, SelectAll},
};

/// What waits until a paste before it has arrived.
pub(super) enum Held {
    Typed(Vec<u8>),
    /// With what to type if it turns out to be no text.
    Pasted(Pasted, Vec<u8>),
}

/// What a terminal gets for a pasted text.
fn as_pasted(text: &str, is_bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    // The text must not be able to end the paste itself.
    let text = text.replace('\x1b', "");
    if is_bracketed { format!("\x1b[200~{text}\x1b[201~").into_bytes() } else { text.into_bytes() }
}

impl TerminalView {
    /// Types text as pasted, which shells do not run before Enter is pressed.
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bytes = as_pasted(text, self.is_bracketed());
        self.type_bytes(bytes, cx);
    }

    fn is_bracketed(&self) -> bool {
        self.term.lock().mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// Pastes what may still have to arrive. What is typed meanwhile comes after it. If it is no text, `instead`
    /// is typed.
    pub(super) fn paste_item(&mut self, pasted: Pasted, instead: Vec<u8>, cx: &mut Context<Self>) {
        let is_waiting = !self.held.is_empty();
        if let Some(item) = pasted.item().filter(|item| !is_waiting && clipboard::size(item) <= AT_ONCE) {
            return match item.text() {
                Some(text) => self.paste_text(&text, cx),
                None => self.type_bytes(instead, cx),
            };
        }
        self.held.push_back(Held::Pasted(pasted, instead));
        if is_waiting {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, cx| {
                    this.type_held(cx);
                    let Held::Pasted(pasted, instead) = this.held.front()? else { return None };
                    Some((pasted.clone(), instead.clone(), this.is_bracketed()))
                });
                let Ok(Some((pasted, instead, is_bracketed))) = next else { return };
                pasted.clone().arrives().await;
                let bytes = cx.background_spawn(async move {
                    let text = pasted.item().and_then(|item| item.text());
                    text.map_or(instead, |text| as_pasted(&text, is_bracketed))
                });
                let bytes = bytes.await;
                let is_there = this.update(cx, |this, _| {
                    if let Some(first) = this.held.front_mut() {
                        *first = Held::Typed(bytes);
                    }
                });
                if is_there.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Types what was held back, up to the next paste that has not arrived.
    fn type_held(&mut self, cx: &mut Context<Self>) {
        let is_paste = |held: &Held| matches!(held, Held::Pasted(..));
        let end = self.held.iter().position(is_paste).unwrap_or(self.held.len());
        let later = self.held.split_off(end);
        for held in std::mem::take(&mut self.held) {
            if let Held::Typed(bytes) = held {
                self.type_bytes(bytes, cx);
            }
        }
        self.held = later;
    }

    /// What is selected, if anything is.
    pub fn selected_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            clipboard::copy(text, cx);
        }
    }

    pub(super) fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(pasted) = clipboard::pasted(cx) {
            self.paste_item(pasted, vec![], cx);
        }
    }

    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        let start = GridPoint::new(term.topmost_line(), Column(0));
        let end = GridPoint::new(term.bottommost_line(), term.last_column());
        let mut all = Selection::new(SelectionType::Simple, start, Side::Left);
        all.update(end, Side::Right);
        term.selection = Some(all);
        drop(term);
        cx.notify();
    }

    /// Ctrl+C copies if something is selected, and Ctrl+V pastes if there is a text to paste. Otherwise
    /// they are for the program, which `false` says.
    pub(super) fn copied_or_pasted(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let m = key.modifiers;
        if cfg!(target_os = "macos") || !m.control || m.shift || m.alt || m.platform {
            return false;
        }
        match key.key.as_str() {
            "c" => {
                let Some(text) = self.selected_text() else { return false };
                clipboard::copy(text, cx);
                // So that pressing it again stops the program.
                self.term.lock().selection = None;
                cx.notify();
                true
            }
            "v" => {
                let Some(pasted) = clipboard::pasted(cx) else { return false };
                // Without a text, the program gets the key.
                self.paste_item(pasted, vec![0x16], cx);
                true
            }
            _ => false,
        }
    }

    pub(super) fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.selecting)
            && let Some(text) = self.selected_text()
        {
            clipboard::offer_selection(text, cx);
        }
    }

    pub(super) fn middle_click(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(pasted) = clipboard::pasted_selection(cx) {
            self.paste_item(pasted, vec![], cx);
        }
    }

    pub(super) fn right_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        cx.emit(TerminalEvent::MenuWanted(event.position));
    }
}
