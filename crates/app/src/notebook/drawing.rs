//! How cells, what they printed, and the bar above them look.

use extension::notebook::{Act, Block, Cell, Kind, Run, State, Style};
use gpui::{
    AnyElement, App, Context, Entity, FontStyle, FontWeight, InteractiveText, IntoElement, MouseButton,
    Pixels, SharedString, StrikethroughStyle, StyledText, TextRun, UnderlineStyle, Window, div, img,
    prelude::*, px, relative,
};

use super::{
    FEW_LINES, MARGIN, NotebookView,
    cells::{CellView, Drawn, OutputView},
};
use crate::{editor_view::EditorView, picker, theme};

impl NotebookView {
    pub(super) fn size(&self, factor: f32) -> Pixels {
        px((theme::window_font_size() + 1.) * factor * self.zoom)
    }

    /// The width that is there for the content of cells.
    pub(super) fn width(&self) -> f32 {
        (self.wide - MARGIN * self.zoom - 40.).max(80.)
    }

    fn render_runs(&self, id: String, runs: &[Run], bold: bool) -> AnyElement {
        let mut text = String::new();
        let (mut all, mut links) = (vec![], vec![]);
        let words = self.font.clone();
        for run in runs {
            let start = text.len();
            text.push_str(&run.text);
            let is_link = ["https://", "http://", "mailto:"].iter().any(|kind| run.link.starts_with(kind));
            if is_link {
                links.push((start..text.len(), run.link.clone()));
            }
            let mut font = if run.code { theme::code_font() } else { words.clone() };
            font.weight = if run.bold || bold { FontWeight::BOLD } else { FontWeight::NORMAL };
            font.style = if run.italic { FontStyle::Italic } else { FontStyle::Normal };
            let color = if run.link.is_empty() { theme::text() } else { theme::accent() };
            all.push(TextRun {
                len: run.text.len(),
                font,
                color: color.into(),
                background_color: run.code.then(|| theme::hover().into()),
                underline: is_link.then(|| UnderlineStyle { thickness: px(1.), ..Default::default() }),
                strikethrough: run
                    .strike
                    .then(|| StrikethroughStyle { thickness: px(1.), color: Some(color.into()) }),
            });
        }
        let styled = StyledText::new(text).with_runs(all);
        if links.is_empty() {
            return styled.into_any_element();
        }
        let (ranges, targets): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        InteractiveText::new(SharedString::from(id), styled)
            .on_click(ranges, move |index, _, cx| cx.open_url(&targets[index]))
            .into_any_element()
    }

    fn render_block(&self, id: &str, block: &Drawn) -> AnyElement {
        let block = match block {
            Drawn::Block(block) => block,
            Drawn::Broken => {
                return div()
                    .text_color(theme::muted())
                    .child("A picture that cannot be read")
                    .into_any_element();
            }
            Drawn::Picture(image, width, height) => {
                // Many pictures have dark letters and nothing behind them.
                let paper = div().flex_none().bg(gpui::white()).rounded_sm().overflow_hidden();
                let picture = img(image.clone());
                if *width < 1. || *height < 1. {
                    return div()
                        .flex()
                        .child(paper.child(picture.max_w(px(self.width()))))
                        .into_any_element();
                }
                let scale = self.zoom.min(self.width() / width);
                let picture = picture.w(px(width * scale)).h(px(height * scale));
                return div().flex().child(paper.child(picture)).into_any_element();
            }
        };
        match block {
            Block::Text { style, depth, mark, runs } => {
                let (size, bold) = match style {
                    Style::Heading(level) => {
                        ([1.9, 1.55, 1.3, 1.15, 1.05, 1.][(level - 1) as usize % 6], true)
                    }
                    _ => (1.05, false),
                };
                let text = div().flex_1().min_w_0().child(self.render_runs(id.to_owned(), runs, bold));
                let step = self.size(1.6);
                let row = div()
                    .flex()
                    .pl(step * *depth as f32)
                    .text_size(self.size(size))
                    .line_height(relative(1.5));
                let row = match mark.is_empty() {
                    true => row.child(text),
                    // The mark is left of the text.
                    false => row
                        .pl(step * depth.saturating_sub(1) as f32)
                        .child(
                            div()
                                .flex_none()
                                .min_w(step)
                                .pr_1()
                                .text_color(theme::muted())
                                .child(mark.clone()),
                        )
                        .child(text),
                };
                let row = if *style == Style::Quote {
                    row.border_l_2().border_color(theme::muted()).pl(step * (*depth as f32 + 0.6))
                } else {
                    row
                };
                row.when(bold, |row| row.pt(self.size(0.4))).into_any_element()
            }
            Block::Code { text } => {
                let code = div().p_2().rounded_md().bg(theme::input()).font(theme::code_font());
                code.text_size(self.size(1.)).child(text.clone()).into_any_element()
            }
            Block::Table(rows) => {
                let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                let long = |column: usize| {
                    let size = |row: &Vec<Vec<Run>>| {
                        row.get(column)
                            .map_or(0, |runs| runs.iter().map(|run| run.text.chars().count()).sum())
                    };
                    rows.iter().map(size).max().unwrap_or(0).clamp(3, 60)
                };
                let widths: Vec<Pixels> =
                    (0..columns).map(|column| self.size(long(column) as f32 * 0.62 + 1.6)).collect();
                let rows = rows.iter().enumerate().map(|(at, row)| {
                    let cells = row.iter().enumerate().map(|(column, runs)| {
                        let text = self.render_runs(format!("{id}-{at}-{column}"), runs, at == 0);
                        div().w(widths[column]).px_2().py_1().min_w_0().child(text)
                    });
                    let row = div().flex().border_b_1().border_color(theme::border());
                    row.when(at == 0, |row| row.bg(theme::hover())).children(cells.collect::<Vec<_>>())
                });
                let table = div().text_size(self.size(1.)).border_1().border_color(theme::border());
                div().flex().child(table.children(rows.collect::<Vec<_>>())).into_any_element()
            }
            Block::Rule => div().h(px(1.)).my_2().bg(theme::border()).into_any_element(),
            Block::Picture(_) => div().into_any_element(),
        }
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
                let blocks = blocks.iter().enumerate();
                let blocks =
                    blocks.map(|(i, block)| self.render_block(&format!("output-{id}-{at}-{i}"), block));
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
                    let blocks = view.words.iter().enumerate();
                    let blocks =
                        blocks.map(|(i, block)| self.render_block(&format!("words-{id}-{i}"), block));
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
