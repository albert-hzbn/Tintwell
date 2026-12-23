//! Messages at the lower right, with a button for what can be done.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use text::StepId;

use super::{TabId, Workspace};
use crate::{
    problem::Severity,
    theme::{self},
    workspace::extensions::Then,
};

pub(super) struct Notice {
    id: usize,
    severity: Severity,
    text: SharedString,
    pub(super) action: NoticeAction,
}

pub(crate) enum NoticeAction {
    /// Offers to add an extension by its id.
    AddExtension(String, Then),
    /// Offers to save a tab over a file that another program changed.
    Overwrite(TabId),
    /// Goes away by itself after logging in.
    Login,
    /// Offers to log in again.
    Reconnect(String),
    /// Offers to remember a host.
    SaveHost(String),
    /// Offers to undo an edit by a model although the user worked on the same text.
    UndoAnyway(TabId, StepId),
    None,
}

impl Workspace {
    /// What the notices on screen say.
    pub fn notices(&self) -> impl Iterator<Item = &str> {
        self.notices.iter().map(|n| n.text.as_ref())
    }

    pub(crate) fn login_over(&mut self) {
        self.notices.retain(|n| !matches!(n.action, NoticeAction::Login | NoticeAction::Reconnect(_)));
    }

    pub(crate) fn notify(
        &mut self,
        severity: Severity,
        text: impl Into<SharedString>,
        action: NoticeAction,
        cx: &mut Context<Self>,
    ) {
        self.notices.push(Notice { id: self.next_notice, severity, text: text.into(), action });
        self.next_notice += 1;
        cx.notify();
    }

    fn take_notice(&mut self, id: usize) -> Option<Notice> {
        let index = self.notices.iter().position(|n| n.id == id)?;
        Some(self.notices.remove(index))
    }

    pub(super) fn notice(&self, notice: &Notice, cx: &mut Context<Self>) -> AnyElement {
        let notice_id = notice.id;
        let buttons: Vec<SharedString> = match &notice.action {
            NoticeAction::AddExtension(..) => vec!["Add It".into()],
            NoticeAction::Overwrite(_) => vec!["Overwrite".into()],
            NoticeAction::Reconnect(_) => vec!["Connect Again".into()],
            NoticeAction::SaveHost(_) => vec!["Save It".into()],
            NoticeAction::UndoAnyway(..) => vec!["Undo Anyway".into()],
            NoticeAction::Login | NoticeAction::None => vec![],
        };
        let button = |id: usize, label: SharedString| {
            let id = SharedString::from(format!("notice-{notice_id}-{id}"));
            div().id(id).flex_none().px_2().py(px(2.)).rounded_md().cursor_pointer().child(label)
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .p_3()
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .rounded_lg()
            .shadow_lg()
            .child(div().flex_none().size(px(8.)).rounded_full().bg(theme::severity(notice.severity)))
            // Clicks must not reach the text behind.
            .occlude()
            .child(div().flex_1().min_w_0().child(notice.text.clone()))
            .children(buttons.into_iter().enumerate().map(|(i, label)| {
                button(i, label).bg(theme::button()).text_color(theme::button_text()).on_click(cx.listener(
                    move |this, _, window, cx| {
                        match this.take_notice(notice_id).map(|n| n.action) {
                            Some(NoticeAction::AddExtension(id, then)) => {
                                this.add_extension(id, then, window, cx)
                            }
                            Some(NoticeAction::Overwrite(tab)) => this.overwrite(tab, cx),
                            Some(NoticeAction::SaveHost(host)) => this.save_host(&host, cx),
                            Some(NoticeAction::Reconnect(host)) => this.connect(&host, window, cx),
                            Some(NoticeAction::UndoAnyway(tab, step)) => {
                                this.undo_ai_step(tab, step, true, cx)
                            }
                            Some(NoticeAction::Login | NoticeAction::None) | None => {}
                        }
                        cx.notify();
                    },
                ))
            }))
            .child(button(usize::MAX, "×".into()).on_click(cx.listener(move |this, _, _, cx| {
                this.take_notice(notice_id);
                cx.notify();
            })))
            .into_any_element()
    }
}
