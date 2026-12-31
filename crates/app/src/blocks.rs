//! Draws texts with headings, lists, tables and pictures, which extensions send as blocks.

use std::sync::Arc;

use base64::Engine;
use extension::notebook::{Block, Picture, Run, Style};
use gpui::{
    AnyElement, FontStyle, FontWeight, Image, ImageFormat, InteractiveText, IntoElement, Pixels,
    SharedString, StrikethroughStyle, StyledText, TextRun, UnderlineStyle, div, img, prelude::*, px,
    relative,
};

use crate::theme;

/// A block that is ready to be drawn.
pub(crate) enum Drawn {
    Block(Block),
    Picture(Arc<Image>, f32, f32),
    /// It cannot be read.
    Broken,
}

pub(crate) fn drawn(blocks: Vec<Block>) -> Vec<Drawn> {
    let ready = |block| match block {
        Block::Picture(picture) => load(&picture)
            .map_or(Drawn::Broken, |image| Drawn::Picture(Arc::new(image), picture.width, picture.height)),
        block => Drawn::Block(block),
    };
    blocks.into_iter().map(ready).collect()
}

fn load(picture: &Picture) -> Option<Image> {
    let format = match picture.format.as_str() {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "svg" => ImageFormat::Svg,
        _ => return None,
    };
    let data = base64::engine::general_purpose::STANDARD.decode(&picture.data).ok()?;
    Some(Image::from_bytes(format, data))
}

/// What blocks are drawn on.
pub(crate) struct Paper {
    pub zoom: f32,
    pub width: f32,
    /// Of the window.
    pub font: gpui::Font,
}

impl Paper {
    pub fn size(&self, factor: f32) -> Pixels {
        px((theme::window_font_size() + 1.) * factor * self.zoom)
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

    pub fn render(&self, id: &str, block: &Drawn) -> AnyElement {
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
                    return div().flex().child(paper.child(picture.max_w(px(self.width)))).into_any_element();
                }
                let scale = self.zoom.min(self.width / width);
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
}
