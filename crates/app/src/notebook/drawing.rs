//! How cells, what they printed, and the bar above them look.

use extension::notebook::{Act, Cell, Kind, State};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, MouseButton, Pixels, SharedString, Window, div,
    prelude::*, px,
};

use super::{
    FEW_LINES, MARGIN, NotebookView,
    cells::{CellView, OutputView},
};
use crate::{blocks::Paper, editor_view::EditorView, picker, theme};

impl NotebookView {
    pub(super) fn size(&self, factor: f32) -> Pixels {
        self.paper().size(factor)
    }

    fn paper(&self) -> Paper {
        Paper { zoom: self.zoom, width: self.width(), font: self.font.clone() }
    }

    /// The width that is there for the content of cells.
    pub(super) fn width(&self) -> f32 {
        (self.wide - MARGIN * self.zoom - 40.).max(80.)
    }

    fn render_text(&self, view: &Entity<EditorView>, most: Option<usize>, cx: &App) -> gpui::Div {
        let view_ = view.read(cx);
        let height = match most {
            Some(most) => Some(view_.line_height() * most as f32),
            // It measures itself, since that takes the width.
            None if view_.word_wrap => None,
            None => Some(view_.whole_height()),
        };
        div().when_some(height, |text, height| text.h(height)).overflow_hidden().child(view.clone())
    }

    fn render_output(
        &self,
        at: usize,
        view: &CellView,
        output: &(u64, OutputView),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = view.cell.id;
        match &output.1 {
            OutputView::Blocks(blocks) => {
                let paper = self.paper();
                let blocks = blocks.iter().enumerate();
                let blocks = blocks.map(|(i, block)| paper.render(&format!("output-{id}-{at}-{i}"), block));
                div().flex().flex_col().gap_2().py_1().children(blocks.collect::<Vec<_>>()).into_any_element()
            }
            OutputView::Text(text, is_problem) => {
                let lines = text.read(cx).editor().snapshot().rope().len_lines();
                let width = px(self.width());
                let is_cut = !view.is_long
                    && text.update(cx, |text, _| text.is_higher_than(FEW_LINES + 6, width, window));
                let shown = self.render_text(text, is_cut.then_some(FEW_LINES), cx);
                let more = is_cut.then(|| {
                    let label = match lines > FEW_LINES {
                        true => format!("Show all {lines} lines"),
                        // Few lines, but long ones.
                        false => "Show all".to_owned(),
                    };
                    button(format!("more-{id}-{at}"), label).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(index) = this.index(id) {
                            this.cells[index].is_long = true;
                            cx.notify();
                        }
                    }))
                });
                let color = if *is_problem { theme::danger() } else { gpui::rgba(0) };
                div()
                    .py_1()
                    .child(div().border_l_2().border_color(color).child(shown))
                    .children(more.map(|more| div().flex().pt_1().child(more)))
                    .into_any_element()
            }
        }
    }

    pub(super) fn render_cell(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(view) = self.cells.get(index) else { return div().into_any_element() };
        let cell = &view.cell;
        let id = cell.id;
        let is_chosen = self.chosen == Some(id);
        let is_code = cell.kind == Kind::Code;
        let shows_words = cell.kind == Kind::Words && !view.is_open;

        let content = if shows_words {
            let words = div().id(("words", id)).flex().flex_col().gap_2().py_1().cursor_text();
            let words = words.on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.type_in(id, window, cx);
                }
            }));
            match cell.blocks.is_empty() {
                true => words.text_color(theme::muted()).text_size(self.size(1.05)).child("Empty text"),
                false => {
                    let paper = self.paper();
                    let blocks = view.words.iter().enumerate();
                    let blocks = blocks.map(|(i, block)| paper.render(&format!("words-{id}-{i}"), block));
                    words.children(blocks.collect::<Vec<_>>())
                }
            }
            .into_any_element()
        } else {
            div()
                .py(px(6.))
                .rounded_md()
                .bg(theme::background())
                .border_1()
                .border_color(theme::border())
                .child(self.render_text(&view.editor, None, cx))
                .into_any_element()
        };
        let outputs: Vec<_> = view
            .outputs
            .iter()
            .enumerate()
            .map(|(at, output)| self.render_output(at, view, output, window, cx))
            .collect();

        let can_run = is_code && self.about.can_run;
        let is_running = cell.is_running;
        let run = button(format!("run-{id}"), if is_running { "■" } else { "▶" }.into())
            .text_size(self.size(0.85))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose(id, cx);
                match is_running {
                    true => this.act(Act::Interrupt, cx),
                    false => this.run(window, cx),
                }
            }));
        let margin = div()
            .flex_none()
            .w(px(MARGIN * self.zoom))
            .pt(px(7.))
            .pr_2()
            .flex()
            .justify_end()
            .items_start()
            .gap_1()
            .text_size(self.size(0.9))
            .text_color(if is_running { theme::accent() } else { theme::muted() })
            .children((can_run && (is_chosen || is_running)).then_some(run))
            .child(div().font(theme::code_font()).child(cell.label.clone()));
        let tools = is_chosen.then(|| {
            let tool = |name: &str, label: &str, act: Act| {
                button(format!("{name}-{id}"), label.to_owned())
                    .on_click(cx.listener(move |this, _, _, cx| this.act(act.clone(), cx)))
            };
            let other = if is_code { ("Text", Kind::Words) } else { ("Code", Kind::Code) };
            div()
                .absolute()
                .top(px(if index == 0 { 2. } else { -10. }))
                .right(px(14.))
                .flex()
                .gap_1()
                .p(px(2.))
                .rounded_md()
                .bg(theme::panel())
                .border_1()
                .border_color(theme::border())
                .text_size(self.size(0.85))
                .child(tool("kind", other.0, Act::Change { cell: id, kind: other.1 }))
                .child(tool("up", "↑", Act::Move { cell: id, up: true }))
                .child(tool("down", "↓", Act::Move { cell: id, up: false }))
                .child(tool("remove", "×", Act::Remove { cell: id }))
        });
        div()
            .relative()
            .w_full()
            .flex()
            .pt_3()
            // Room for the buttons of the first one.
            .when(index == 0, |cell| cell.pt_6())
            .pr_5()
            .pb_1()
            .border_l_2()
            .border_color(if is_chosen { theme::accent() } else { gpui::rgba(0) })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if this.chosen != Some(id) {
                        this.chosen = Some(id);
                        cx.notify();
                    }
                    if this.typed_in(window, cx).is_none() && shows_words {
                        window.focus(&this.focus, cx);
                    }
                }),
            )
            .child(margin)
            .child(div().flex_1().min_w_0().child(content).children(outputs))
            .children(tools)
            .into_any_element()
    }

    pub(super) fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = self.about.state;
        let is_on = matches!(state, State::Busy | State::Starting);
        let tool = |name: &str, label: &str| button(format!("bar-{name}"), label.to_owned());
        let light = match state {
            State::Off => theme::muted(),
            State::Starting | State::Busy => gpui::rgb(0xd9952c),
            State::Ready => gpui::rgb(0x3fa564),
        };
        let program = match &self.python {
            Some(input) => div()
                .key_context("NotebookPython")
                .on_action(cx.listener(Self::accept_python))
                .on_action(cx.listener(Self::cancel_python))
                .w(theme::scaled(380.))
                .child(picker::field(input))
                .into_any_element(),
            None => {
                let light = div().flex_none().size(px(8.)).rounded_full().bg(light);
                let name = div().overflow_hidden().whitespace_nowrap().child(self.about.program.clone());
                let label =
                    div().id("python").min_w_0().flex().items_center().gap_2().px_2().py_1().rounded_md();
                let label = label.text_color(theme::muted()).child(light).child(name);
                match self.about.can_run {
                    true => label
                        .cursor_pointer()
                        .hover(|label| label.bg(theme::hover()))
                        .on_click(cx.listener(|this, _, window, cx| this.type_python(window, cx)))
                        .into_any_element(),
                    false => label.into_any_element(),
                }
            }
        };
        let running = self.about.can_run.then(|| {
            [
                tool("all", "Run All").on_click(cx.listener(|this, _, _, cx| this.run_all(cx))),
                tool("stop", "Stop")
                    .when(!is_on, |stop| stop.text_color(theme::muted()))
                    .on_click(cx.listener(|this, _, _, cx| this.act(Act::Interrupt, cx))),
                tool("restart", "Restart").on_click(cx.listener(|this, _, _, cx| this.act(Act::Restart, cx))),
            ]
        });
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(theme::border())
            .child(
                tool("code", "+ Code")
                    .on_click(cx.listener(|this, _, _, cx| this.add(true, Kind::Code, true, cx))),
            )
            .child(
                tool("words", "+ Text")
                    .on_click(cx.listener(|this, _, _, cx| this.add(true, Kind::Words, true, cx))),
            )
            .children(running.into_iter().flatten())
            .child(
                tool("clear", "Clear Outputs")
                    .on_click(cx.listener(|this, _, _, cx| this.act(Act::Clear, cx))),
            )
            .child(div().flex_1())
            .child(program)
    }
}

fn button(id: String, label: String) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .flex_none()
        .px_2()
        .py(px(2.))
        .rounded_md()
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(|button| button.bg(theme::hover_strong()))
        .child(label)
}

pub(super) fn language_of(cell: &Cell, language: &'static str) -> &'static str {
    match cell.kind {
        Kind::Code => language,
        Kind::Words => "markdown",
        Kind::Raw => "plaintext",
    }
}
