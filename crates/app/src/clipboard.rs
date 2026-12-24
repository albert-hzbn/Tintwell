//! Copying and pasting, also with what is selected on Linux, which the middle mouse button pastes.

use gpui::{App, ClipboardEntry, ClipboardItem};

/// Goes along with lines that were copied without selecting them.
const WHOLE_LINES: &str = "whole lines";

/// Copies a text. Nothing never replaces what was copied before.
pub fn copy(text: String, cx: &App) {
    if !text.is_empty() {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

/// Copies lines that should become lines of their own again, wherever the cursor is.
pub fn copy_lines(text: String, cx: &App) {
    if !text.is_empty() {
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, WHOLE_LINES.into()));
    }
}

pub fn read(cx: &App) -> Option<String> {
    cx.read_from_clipboard()?.text()
}

/// What was copied, and whether it is lines that were not selected.
pub fn read_lines(cx: &App) -> Option<(String, bool)> {
    let item = cx.read_from_clipboard()?;
    let is_lines = |e: &ClipboardEntry| matches!(e, ClipboardEntry::String(s) if s.metadata.as_deref() == Some(WHOLE_LINES));
    let whole = item.entries().iter().any(is_lines);
    Some((item.text()?, whole))
}

/// Offers a selection to the middle mouse button, here and in other programs.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn offer_selection(text: String, cx: &App) {
    if !text.is_empty() {
        cx.write_to_primary(ClipboardItem::new_string(text));
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn selection(cx: &App) -> Option<String> {
    cx.read_from_primary()?.text()
}

/// Other systems have no such thing.
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn offer_selection(_: String, _: &App) {}

#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn selection(_: &App) -> Option<String> {
    None
}
