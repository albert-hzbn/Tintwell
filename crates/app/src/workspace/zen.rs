//! Zen Mode: only the text, in the middle of the window.

use gpui::{Context, Focusable, Window};

use super::{Workspace, notices::NoticeAction};
use crate::{
    commands::{self, ToggleZen},
    problem::Severity,
};

/// How wide the text gets, without what is around it.
pub(super) const WIDTH: f32 = 960.;

/// What was open before, to open it again.
pub(super) struct Zen {
    tree: bool,
    search: bool,
    terminal: bool,
    assistant: bool,
    /// The message that says how to leave.
    notice: usize,
}

impl Workspace {
    pub fn is_zen(&self) -> bool {
        self.zen.is_some()
    }

    pub(super) fn toggle_zen(&mut self, _: &ToggleZen, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.zen.take() {
            // What was opened meanwhile stays.
            self.sidebar.visible |= before.tree;
            self.searching.visible |= before.search;
            self.panels.terminal_visible |= before.terminal && !self.panels.terminals.is_empty();
            self.assistant.visible |= before.assistant;
            self.take_notice(before.notice);
            self.update_tree(cx);
            return cx.notify();
        }
        let keys = commands::shortcut_of(&ToggleZen).unwrap_or_default();
        let text = format!("Zen Mode. {keys} leaves it.");
        let notice = self.notify_for_now(Severity::Info, text, NoticeAction::None, cx);
        self.zen = Some(Zen {
            tree: std::mem::take(&mut self.sidebar.visible),
            search: std::mem::take(&mut self.searching.visible),
            terminal: std::mem::take(&mut self.panels.terminal_visible),
            assistant: std::mem::take(&mut self.assistant.visible),
            notice,
        });
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    /// Whether the tree is open, or will be after Zen Mode.
    pub(super) fn has_tree(&self) -> bool {
        self.sidebar.visible || self.zen.as_ref().is_some_and(|before| before.tree)
    }
}
