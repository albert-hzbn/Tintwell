//! Copying from the terminal and pasting into it, by keyboard, mouse and menu.

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    term::TermMode,
};
use gpui::{Context, Keystroke, MouseDownEvent, MouseUpEvent, Window};

use super::{TerminalEvent, TerminalView};
use crate::{
    clipboard,
    editor_view::{Copy, Paste, SelectAll},
};

impl TerminalView {
    /// Types text as pasted, which shells do not run before Enter is pressed.
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        // The text must not be able to end the paste itself.
        let text = text.replace('\x1b', "");
        self.type_bytes(
            if bracketed { format!("\x1b[200~{text}\x1b[201~").into_bytes() } else { text.into_bytes() },
            cx,
        );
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
        if let Some(text) = clipboard::read(cx) {
            self.paste_text(&text, cx);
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
                let Some(text) = clipboard::read(cx) else { return false };
                self.paste_text(&text, cx);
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
        if let Some(text) = clipboard::selection(cx).and_then(|item| item.text()) {
            self.paste_text(&text, cx);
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
