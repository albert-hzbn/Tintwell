//! How a page of an extension looks.

use extension::{
    board::{Button, Field, Row},
    form::Ink,
};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, Render, SharedString, Window, div, list,
    prelude::*, px,
};

use super::{Back, BoardView, Item, LeaveField, Next, Previous};
use crate::{
    blocks::{Drawn, Paper},
    form::drawing::color,
    picker, theme,
};

/// How many lines of a long field are on screen.
const HIGH: f32 = 7.;

fn button(id: &str, name: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(format!("press-{id}")))
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .whitespace_nowrap()
        .child(name.to_owned())
}

impl BoardView {
    fn is_chosen(&self, index: usize, id: &str, window: &Window) -> bool {
        self.focus.is_focused(window) && self.chosen.as_ref().is_some_and(|(at, of)| *at == index && of == id)
    }

    fn render_item(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.items.get(index) else { return div().into_any_element() };
        let item = match item {
            Item::Heading(text) => {
                div().pt_3().font_weight(FontWeight::BOLD).child(text.clone()).into_any_element()
            }
            Item::Row(row) => self.render_row(index, row, window, cx),
            Item::Words { about, blocks } => self.render_words(index, about, blocks, window),
            Item::Lines(lines) => {
                let line = |(ink, text): &(Ink, String)| {
                    // An empty line has its height too.
                    let text = if text.is_empty() { " ".into() } else { text.replace('\t', "    ") };
                    // As beside the lines of a file.
                    let color = match ink {
                        Ink::Good => theme::added(),
                        Ink::Bad => theme::removed(),
                        ink => color(*ink),
                    };
                    div().text_color(color).child(text)
                };
                let lines: Vec<_> = lines.iter().map(line).collect();
                let code = div().px_2().bg(theme::input()).font(theme::code_font()).children(lines);
                return div().px_4().child(code).into_any_element();
            }
            Item::Field(field) => self.render_field(index, field, window, cx),
            Item::Buttons(buttons) => {
                let buttons = buttons.iter().map(|one| self.render_button(index, one, window, cx));
                div()
                    .py_1()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(buttons.collect::<Vec<_>>())
                    .into_any_element()
            }
        };
        div().px_4().py(px(3.)).child(item).into_any_element()
    }

    fn render_button(
        &self,
        index: usize,
        one: &Button,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = one.id.clone();
        button(&id, &one.name)
            .bg(theme::hover())
            .border_1()
            .border_color(if self.is_chosen(index, &id, window) { theme::accent() } else { theme::border() })
            .hover(|button| button.bg(theme::hover_strong()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = Some((index, id.clone()));
                this.press(&id, cx);
            }))
    }

    fn render_row(&self, index: usize, row: &Row, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let dot = div().flex_none().mt(px(6.)).size(px(9.)).rounded_full().bg(color(row.mark));
        let about = (!row.about.is_empty())
            .then(|| div().text_sm().text_color(theme::muted()).child(row.about.clone()));
        let words = div().flex_1().min_w_0().child(row.name.clone()).children(about);
        let label = div().flex_none().text_sm().text_color(theme::muted()).child(row.label.clone());
        let line = div()
            .id(index)
            .px_2()
            .py_1()
            .flex()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .child(dot)
            .child(words)
            .child(label);
        if row.id.is_empty() {
            return line.into_any_element();
        }
        let id = row.id.clone();
        line.cursor_pointer()
            .when(self.is_chosen(index, &id, window), |line| {
                line.bg(theme::hover()).border_color(theme::accent())
            })
            .hover(|line| line.bg(theme::hover()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = Some((index, id.clone()));
                this.press(&id, cx);
            }))
            .into_any_element()
    }

    fn render_words(&self, index: usize, about: &str, blocks: &[Drawn], window: &Window) -> AnyElement {
        let paper = Paper { zoom: 1., width: self.wide, font: window.text_style().font() };
        let about = (!about.is_empty()).then(|| {
            let line = div().px_3().py_1().border_b_1().border_color(theme::border()).bg(theme::hover());
            line.text_color(theme::muted()).child(about.to_owned())
        });
        let blocks = blocks.iter().enumerate();
        let blocks = blocks.map(|(at, block)| paper.render(&format!("board-{index}-{at}"), block));
        let blocks: Vec<_> = blocks.collect();
        div()
            .my_1()
            .rounded_md()
            .border_1()
            .border_color(theme::border())
            .overflow_hidden()
            .children(about)
            .child(div().p_3().flex().flex_col().gap_2().children(blocks))
            .into_any_element()
    }

    fn render_field(
        &self,
        index: usize,
        field: &Field,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(input) = self.inputs.get(&field.id) else { return div().into_any_element() };
        let name = (!field.name.is_empty()).then(|| div().child(field.name.clone()));
        let hint = (field.is_long && !field.hint.is_empty())
            .then(|| div().text_sm().text_color(theme::muted()).child(field.hint.clone()));
        let typed = picker::field(&input.editor);
        let typed = if field.is_long { typed.h(input.editor.read(cx).line_height() * HIGH) } else { typed };
        let is_chosen = self.is_chosen(index, &field.id, window);
        let typed = typed.when(is_chosen, |typed| typed.border_color(theme::accent()));
        let id = field.id.clone();
        div()
            .key_context(if field.is_long { "BoardText" } else { "BoardLine" })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| this.chosen = Some((index, id.clone()))),
            )
            .flex()
            .flex_col()
            .gap_1()
            .children(name)
            .child(typed)
            .children(hint)
            .into_any_element()
    }

    /// The way back, the tabs, and whether something is on its way.
    fn render_head(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let back = (!self.board.back.is_empty()).then(|| {
            button("back", "←")
                .hover(|back| back.bg(theme::hover()))
                .on_click(cx.listener(|this, _, window, cx| this.go_back(&Back, window, cx)))
        });
        let tabs = self.board.tabs.iter().map(|tab| {
            let id = tab.id.clone();
            button(&format!("tab-{id}"), &tab.name)
                .hover(|tab| tab.bg(theme::hover_strong()))
                .when(tab.id == self.board.tab, |tab| tab.bg(theme::hover()).text_color(theme::accent()))
                .on_click(cx.listener(move |this, _, _, cx| this.press(&id, cx)))
        });
        let tabs: Vec<_> = tabs.collect();
        let state = if self.asked.is_some() { "Loading…" } else { "" };
        div()
            .flex_none()
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(theme::border())
            .children(back)
            .children(tabs)
            .child(div().flex_1())
            .child(div().px_2().text_color(theme::muted()).child(state))
    }

    fn render_question(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let question = self.question.as_ref()?;
        let yes = button("yes", &question.name).bg(theme::button()).text_color(theme::button_text());
        let no = button("no", "Cancel").bg(theme::hover());
        let bar = div().flex_none().px_4().py_2().flex().items_center().gap_2().bg(theme::input());
        let bar = bar.border_b_1().border_color(theme::accent());
        Some(
            bar.child(div().flex_1().min_w_0().child(question.question.clone()))
                .child(yes.on_click(cx.listener(|this, _, _, cx| this.agree(cx))))
                .child(no.on_click(cx.listener(|this, _, window, cx| this.go_back(&Back, window, cx)))),
        )
    }

    fn render_note(&self) -> Option<impl IntoElement + use<>> {
        let note = self.board.note.as_ref()?;
        let ink = color(if note.is_problem { Ink::Bad } else { Ink::Good });
        let line = div().flex_none().mx_4().my_2().px_3().py_1().border_l_2().border_color(ink);
        Some(line.child(note.text.clone()))
    }
}

impl Render for BoardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wait_for_news(cx);
        // The list cannot be asked while it is drawn.
        self.wide = (f32::from(self.list.viewport_bounds().size.width) - 60.).max(80.);
        let view = cx.entity();
        let items = list(self.list.clone(), move |index, window, cx| {
            view.update(cx, |view, cx| view.render_item(index, window, cx))
        });
        let title = div().flex_none().px_4().pt_3().pb_1().text_size(theme::scaled(18.));
        div()
            .key_context("Board")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .cursor_default()
            .text_color(theme::text())
            .on_action(cx.listener(|this, _: &Next, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &Previous, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(Self::use_chosen))
            .on_action(cx.listener(Self::go_back))
            .on_action(cx.listener(Self::send_field))
            .on_action(cx.listener(|this, _: &LeaveField, window, cx| {
                window.focus(&this.focus, cx);
                cx.notify();
            }))
            .child(self.render_head(cx))
            .children(self.render_question(cx))
            .child(title.child(self.board.title.clone()))
            .children(self.render_note())
            .child(items.flex_1().min_h_0())
    }
}
