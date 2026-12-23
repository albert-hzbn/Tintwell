//! The panel beside the text.

use gpui::prelude::*;
use std::rc::Rc;

use gpui::{
    AnyElement, ClipboardItem, Context, CursorStyle, FontWeight, IntoElement, MouseButton, SharedString, div,
    px,
};

use super::{LeaveAssistant, Send, Turn};
use crate::{commands::*, picker::field, problem::Severity, theme, workspace::Workspace};

/// Splits an answer at its code fences. The flag says whether a piece is code.
pub(super) fn pieces(answer: &str) -> Vec<(bool, String)> {
    let mut pieces = vec![(false, String::new())];
    let mut fence = 0;
    for line in answer.split_inclusive('\n') {
        let ticks = line.trim_start().bytes().take_while(|b| *b == b'`').count();
        let closes = fence > 0 && ticks >= fence && line.trim().bytes().all(|b| b == b'`');
        if closes || fence == 0 && ticks >= 3 {
            fence = if closes { 0 } else { ticks };
            pieces.push((fence > 0, String::new()));
        } else {
            pieces.last_mut().expect("never empty").1.push_str(line);
        }
    }
    pieces.retain(|(_, text)| !text.trim().is_empty());
    pieces.iter_mut().for_each(|(_, text)| text.truncate(text.trim_end().len()));
    pieces
}

impl Workspace {
    pub(crate) fn render_assistant(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.assistant.visible {
            return None;
        }
        let turns: Vec<_> =
            self.assistant.turns.iter().enumerate().map(|(i, t)| self.render_turn(i, t, cx)).collect();
        let (model, place, local) = match self.chosen() {
            Ok(Some(chosen)) => (chosen.model.clone(), chosen.place(), chosen.provider.is_local()),
            Ok(None) => ("Choose a model…".into(), String::new(), true),
            Err(_) => ("The settings have a mistake".into(), String::new(), true),
        };
        let has_selection = !self.editor().read(cx).editor().newest().is_empty();
        let what = if has_selection { "the selection in " } else { "" };
        let attach =
            format!("{} Include {what}{}", if self.assistant.attach { "☑" } else { "☐" }, self.title());
        let place_color = if local { theme::muted() } else { theme::severity(Severity::Warning) };
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(theme::border())
            .child(
                button("model", model)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|t, _, w, cx| t.choose_model(&ChooseModel, w, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_color(place_color)
                    .child(place),
            )
            .child(button("new-chat", "New").on_click(cx.listener(|t, _, w, cx| t.new_chat(&NewChat, w, cx))))
            .child(button("close-assistant", "×").on_click(cx.listener(|t, _, w, cx| t.leave(true, w, cx))));
        let send = if self.is_answering() {
            button("stop", "Stop").on_click(cx.listener(|t, _, w, cx| t.stop(&StopAnswer, w, cx)))
        } else {
            button("send", "Send").on_click(cx.listener(|t, _, w, cx| t.send(&Send, w, cx)))
        };
        let foot = div()
            .key_context("Assistant")
            .on_action(cx.listener(Self::send))
            .on_action(cx.listener(|t, _: &LeaveAssistant, w, cx| t.leave(false, w, cx)))
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .border_t_1()
            .border_color(theme::border())
            .child(div().id("attach").cursor_pointer().text_color(theme::muted()).child(attach).on_click(
                cx.listener(|this, _, _, cx| {
                    this.assistant.attach = !this.assistant.attach;
                    cx.notify();
                }),
            ))
            .child(
                div().flex().items_center().gap_1().child(field(&self.assistant.input).flex_1()).child(send),
            );
        let edge = div()
            .w(px(5.))
            .flex_none()
            .bg(theme::panel())
            .border_l_1()
            .border_color(theme::border())
            .hover(|edge| edge.bg(theme::accent()))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.assistant.resizing = true));
        let empty = turns.is_empty().then(|| {
            let help = "Ask a question about the open file, or select text and press the shortcut of \
                Edit with AI to have it changed. Text is only sent when you ask.";
            div().p_3().text_color(theme::muted()).child(help)
        });
        Some(
            div().flex_none().w(self.assistant.width).flex().child(edge).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .bg(theme::panel())
                    .child(head)
                    .child(
                        div()
                            .id("turns")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.assistant.scroll)
                            .children(empty)
                            .children(turns),
                    )
                    .child(foot),
            ),
        )
    }

    fn render_turn(&self, index: usize, turn: &Turn, cx: &mut Context<Self>) -> AnyElement {
        let last = index + 1 == self.assistant.turns.len();
        let working = last && self.is_answering();
        let blocks: Vec<_> =
            pieces(&turn.answer)
                .into_iter()
                .enumerate()
                .map(|(i, (code, text))| {
                    if !code {
                        return div().child(text).into_any_element();
                    }
                    let text: Rc<str> = text.into();
                    let (copied, inserted) = (text.clone(), text.clone());
                    let id = |what: &str| SharedString::from(format!("{what}-{index}-{i}"));
                    div()
                        .bg(theme::input())
                        .rounded_md()
                        .p_2()
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_1()
                                .child(button(id("copy"), "Copy").on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
                                }))
                                .child(button(id("insert"), "Insert").on_click(
                                    cx.listener(move |t, _, w, cx| t.insert_code(&inserted, w, cx)),
                                )),
                        )
                        .child(div().font(theme::code_font()).child(text.to_string()))
                        .into_any_element()
                })
                .collect();
        let whole = turn.answer.clone();
        let copy = (!working && !whole.is_empty()).then(|| {
            div().flex().child(button(("copy-answer", index), "Copy answer").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()));
            }))
        });
        div()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(theme::border())
            .child(div().font_weight(FontWeight::BOLD).child(turn.question.clone()))
            .children(
                turn.attached.clone().map(|a| div().text_color(theme::muted()).child(format!("with {a}"))),
            )
            .children(blocks)
            .when(working, |t| {
                t.child(div().text_color(theme::muted()).child(format!("{} is answering…", turn.model)))
            })
            .children(turn.error.clone().map(|e| div().text_color(theme::severity(Severity::Error)).child(e)))
            .children(copy)
            .into_any_element()
    }
}

pub(super) fn button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .px_2()
        .py(px(2.))
        .rounded_sm()
        .cursor_pointer()
        .hover(|b| b.bg(theme::hover()))
        .child(label.into())
}

pub(super) fn shortcut_of(action: &dyn gpui::Action) -> String {
    let entries = menus().into_iter().flat_map(|m| m.entries);
    let mut keys = entries.filter_map(|e| match e {
        Entry::Command { keys, action: a, .. } if a.partial_eq(action) => Some(shortcut_text(keys)),
        _ => None,
    });
    keys.next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_split_at_fences() {
        let answer = "Use this:\n```rust\nfn a() {}\n```\nDone.\n````md\n```\ninner\n```\n````";
        let expected =
            [(false, "Use this:"), (true, "fn a() {}"), (false, "Done."), (true, "```\ninner\n```")];
        assert_eq!(pieces(answer), expected.map(|(code, text)| (code, text.to_owned())));
        assert_eq!(pieces("```\nstill being wri"), [(true, "still being wri".to_owned())]);
    }
}
