//! Questions to a language model beside the text, and edits by it inside the text.

mod chat;
mod edit;
mod models;
mod panel;

pub(crate) use models::Chosen;

use std::path::PathBuf;

use ai::{Answer, AnswerEvent, Client};
use futures::StreamExt;
use gpui::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement, Pixels, ScrollHandle, Task, Window,
    actions, px,
};
use text::StepId;

use crate::{
    commands::*,
    editor_view::EditorView,
    problem::Severity,
    workspace::{NoticeAction, TabId, Workspace},
};

actions!(assistant, [Send, LeaveAssistant]);

pub fn bind_keys(cx: &mut App) {
    crate::bind(cx, "enter", Box::new(Send), "Assistant");
    crate::bind(cx, "escape", Box::new(LeaveAssistant), "Assistant");
}

struct Turn {
    /// What the user typed.
    question: String,
    /// The part of a file that went along, in words.
    attached: Option<String>,
    /// Everything that was sent, including that part.
    sent: String,
    model: String,
    answer: String,
    error: Option<String>,
}

enum Change {
    Running,
    /// Waiting for Keep or Undo.
    Made,
}

/// An edit by a model that the user has not decided on.
struct Editing {
    tab: TabId,
    model: String,
    step: StepId,
    change: Change,
}

pub(crate) struct Assistant {
    pub visible: bool,
    pub width: Pixels,
    pub resizing: bool,
    input: Entity<EditorView>,
    /// Started on first use.
    client: Option<Client>,
    settings: Option<PathBuf>,
    turns: Vec<Turn>,
    attach: bool,
    answering: Option<Task<()>>,
    editing: Option<Editing>,
    edit_task: Option<Task<()>>,
    steps: u64,
    scroll: ScrollHandle,
}

impl Assistant {
    pub fn new(cx: &mut Context<Workspace>) -> Self {
        Assistant {
            visible: false,
            width: px(380.),
            resizing: false,
            input: cx.new(|cx| EditorView::single_line("Ask about the text", cx)),
            client: None,
            settings: None,
            turns: vec![],
            attach: true,
            answering: None,
            editing: None,
            edit_task: None,
            steps: 0,
            scroll: ScrollHandle::new(),
        }
    }
}

impl Workspace {
    /// The answers so far, with errors, for tests.
    pub fn answers(&self) -> Vec<(String, Option<String>)> {
        self.assistant.turns.iter().map(|t| (t.answer.clone(), t.error.clone())).collect()
    }

    pub fn is_answering(&self) -> bool {
        self.assistant.answering.is_some()
    }

    /// Whether an edit by a model waits for the user's decision.
    pub fn is_reviewing(&self) -> bool {
        matches!(self.assistant.editing, Some(Editing { change: Change::Made, .. }))
    }

    pub(crate) fn is_ai_busy(&self) -> bool {
        self.is_answering() || self.assistant.edit_task.is_some()
    }

    fn complain(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.notify(Severity::Error, text.into(), NoticeAction::None, cx);
    }

    /// Opens the panel, moves the focus there, or closes it if the focus is there already.
    fn toggle_assistant(&mut self, _: &ToggleAssistant, window: &mut Window, cx: &mut Context<Self>) {
        // So that questions about the file can include it.
        if let Some(viewer) = self.active_viewer().cloned() {
            viewer.update(cx, |v, cx| v.read_text(cx));
        }
        let input = self.assistant.input.focus_handle(cx);
        self.assistant.visible = !(self.assistant.visible && input.is_focused(window));
        let next = if self.assistant.visible { input } else { self.focus_handle(cx) };
        window.focus(&next, cx);
        cx.notify();
    }

    fn leave(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.assistant.visible &= !close;
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    pub(crate) fn assistant_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(Self::toggle_assistant))
            .on_action(cx.listener(Self::new_chat))
            .on_action(cx.listener(Self::ask_for_edit))
            .on_action(cx.listener(Self::explain))
            .on_action(cx.listener(Self::fix_problem))
            .on_action(cx.listener(Self::keep_edit))
            .on_action(cx.listener(Self::undo_edit))
            .on_action(cx.listener(Self::stop))
            .on_action(cx.listener(Self::choose_model))
            .on_action(cx.listener(Self::open_ai_settings))
    }
}

/// Waits for events and takes all that are there, so that fast models cause fewer redraws.
async fn next_events(answer: &mut Answer) -> Option<Vec<AnswerEvent>> {
    let mut events = vec![answer.events.next().await?];
    while let Ok(event) = answer.events.try_recv() {
        events.push(event);
    }
    Some(events)
}
