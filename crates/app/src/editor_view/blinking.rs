//! Lets the cursor blink, if that is wanted, while the text has the keyboard.

use std::time::Duration;

use gpui::{Context, Task};

use super::EditorView;

const PAUSE: Duration = Duration::from_millis(530);

#[derive(Default)]
pub(super) struct Blinking {
    pub is_hidden: bool,
    /// Something was typed or moved, so the cursor stays for another round.
    pub is_busy: bool,
    /// Whether the last frame had a cursor.
    pub is_seen: bool,
    /// Runs only while there is something to blink.
    round: Option<Task<()>>,
}

impl EditorView {
    /// Shows the cursor at once after something happened.
    pub(super) fn keep_cursor(&mut self) {
        self.blinking.is_busy = true;
        self.blinking.is_hidden = false;
    }

    /// Goes on blinking for as long as the cursor is seen.
    pub(super) fn blink(&mut self, is_seen: bool, cx: &mut Context<Self>) {
        self.blinking.is_seen = is_seen && self.looks.blinking;
        if !self.blinking.is_seen {
            self.blinking.is_hidden = false;
        } else if self.blinking.round.is_none() {
            self.blinking.round = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(PAUSE).await;
                    let goes_on = this.update(cx, |this, cx| {
                        let blinking = &mut this.blinking;
                        if !blinking.is_seen {
                            blinking.round = None;
                            return false;
                        }
                        blinking.is_hidden = !std::mem::take(&mut blinking.is_busy) && !blinking.is_hidden;
                        cx.notify();
                        true
                    });
                    if !goes_on.unwrap_or(false) {
                        break;
                    }
                }
            }));
        }
    }
}
