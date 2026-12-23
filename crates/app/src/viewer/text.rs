//! The text on pages: finding, selecting and copying it.

use std::ops::Range;

use extension::{Answer, Ask, Page, Text};
use gpui::{Bounds, ClipboardItem, Context, Pixels, Point, Window, px};

use super::{State, Viewer, ViewerEvent, mouse::Drag};
use crate::editor_view::{Copy, SelectAll};

pub(super) enum Texts {
    None,
    Loading,
    /// The text of each page and where it starts in the whole.
    Ready(Vec<(usize, Text)>),
}

/// A place on a page, in points.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    page: usize,
    x: f32,
    y: f32,
}

impl Viewer {
    pub fn is_reading_text(&self) -> bool {
        matches!(self.texts, Texts::Loading)
    }

    /// Reads the text of all pages, unless that was done.
    pub fn read_text(&mut self, cx: &mut Context<Self>) {
        if !matches!((&self.state, &self.texts), (State::Shown, Texts::None)) {
            return;
        }
        self.texts = Texts::Loading;
        let opening = self.opening;
        let count = self.pages.len();
        cx.spawn(async move |this, cx| {
            let mut texts = vec![];
            for page in 0..count {
                // One at a time, so that pages to draw come between them.
                let Ok(answer) = this
                    .update(cx, |this, _| (this.opening == opening).then(|| this.ask(Ask::Text { page })))
                else {
                    return;
                };
                let Some(answer) = answer else { return };
                texts.push(if let Ok(Answer::Text(text)) = answer.await { text } else { Text::default() });
            }
            let _ = this.update(cx, |this, cx| {
                if this.opening == opening {
                    this.set_texts(texts, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn set_texts(&mut self, texts: Vec<Text>, cx: &mut Context<Self>) {
        let mut all = String::new();
        let mut placed = vec![];
        for text in texts {
            if !all.is_empty() {
                all.push('\n');
            }
            placed.push((all.len(), text));
            all += &placed[placed.len() - 1].1.text;
        }
        self.texts = Texts::Ready(placed);
        self.text.update(cx, |t, cx| t.set_content(&all, cx));
        self.selected = 0..0;
        self.start_here(cx);
        self.select_dragged(cx);
        cx.emit(ViewerEvent::TextReady);
        cx.notify();
    }

    /// Puts the cursor on the page in view, unless something in view is selected, so that searches
    /// start there.
    pub fn start_here(&mut self, cx: &mut Context<Self>) {
        let Texts::Ready(texts) = &self.texts else { return };
        let page = self.page();
        let Some((start, text)) = texts.get(page) else { return };
        let (start, end) = (*start, start + text.text.len());
        if self.selected.is_empty() || self.selected.end < start || self.selected.start > end {
            self.select(start..start, cx);
        }
    }

    pub(super) fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        // Known already, so the view does not jump there.
        self.selected = range.clone();
        self.text.update(cx, |t, cx| t.show(range, cx));
    }

    /// The boxes on a page that a range of the whole text covers, joined where they touch.
    pub(super) fn boxes(&self, page: usize, range: &Range<usize>) -> Vec<[f32; 4]> {
        let Texts::Ready(texts) = &self.texts else { return vec![] };
        let Some((start, text)) = texts.get(page) else { return vec![] };
        let local = range.start.saturating_sub(*start)..range.end.saturating_sub(*start);
        let first = text.ends.partition_point(|end| *end as usize <= local.start);
        let mut boxes: Vec<[f32; 4]> = vec![];
        for index in first..text.ends.len() {
            let begin = index.checked_sub(1).map_or(0, |i| text.ends[i] as usize);
            if begin >= local.end {
                break;
            }
            let [left, top, right, bottom] = text.boxes[index];
            if right <= left {
                continue;
            }
            let height = bottom - top;
            match boxes.last_mut() {
                Some(last)
                    if (last[1] - top).abs() < height * 0.4
                        && left >= last[0]
                        && left - last[2] < height * 1.5 =>
                {
                    *last = [last[0], last[1].min(top), last[2].max(right), last[3].max(bottom)];
                }
                _ => boxes.push([left, top, right, bottom]),
            }
        }
        boxes
    }

    /// Scrolls to a range of the text if it is out of view.
    pub(super) fn reveal(&mut self, range: &Range<usize>) {
        let Texts::Ready(texts) = &self.texts else { return };
        let page = texts.partition_point(|(start, _)| *start <= range.start).saturating_sub(1);
        let Some([left, top, right, bottom]) = self.boxes(page, range).first().copied() else { return };
        let start = self.starts[page];
        let (top, bottom) = (start + top as f64, start + bottom as f64);
        let height = self.visible_height();
        if top < self.top || bottom > self.top + height {
            self.top = top - height / 3.;
        }
        if let Some((bounds, scale)) = self.view {
            let width = f32::from(bounds.size.width) as f64 / scale;
            let margin = (self.width - self.pages[page].width as f64) / 2.;
            let (left, right) = (margin + left as f64, margin + right as f64);
            if width < self.width && (left < self.left || right > self.left + width) {
                self.left = left - width / 3.;
            }
        }
    }

    /// The place on a page nearest to a point in the window.
    pub(super) fn spot_at(&self, position: Point<Pixels>) -> Option<Spot> {
        let (bounds, scale) = self.view?;
        let y = self.top + f32::from(position.y - bounds.top()) as f64 / scale;
        let page = self.starts.partition_point(|start| *start <= y).saturating_sub(1);
        let size = self.pages.get(page)?;
        let x = f32::from(position.x - self.page_left(size, &bounds, scale)) as f64 / scale;
        Some(Spot { page, x: x as f32, y: (y - self.starts[page]) as f32 })
    }

    pub(super) fn page_left(&self, page: &Page, bounds: &Bounds<Pixels>, scale: f64) -> Pixels {
        let space = f32::from(bounds.size.width) as f64 / scale;
        let left = if space >= self.width { (space - self.width) / 2. } else { -self.left };
        bounds.left() + px(((left + (self.width - page.width as f64) / 2.) * scale) as f32)
    }

    /// The offset in the text that is nearest to a place.
    fn offset_at(&self, spot: Spot) -> Option<usize> {
        let Texts::Ready(texts) = &self.texts else { return None };
        let (start, text) = texts.get(spot.page)?;
        let distance = |[left, top, right, bottom]: &[f32; 4]| {
            let outside = |at: f32, from: f32, to: f32| (from - at).max(at - to).max(0.);
            // Text in the same line is nearer than anything in the next.
            outside(spot.x, *left, *right) + outside(spot.y, *top, *bottom) * 10.
        };
        let places = text.boxes.iter().enumerate().filter(|(_, b)| b[2] > b[0]);
        let (index, place) = places.min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))?;
        let before = index.checked_sub(1).map_or(0, |i| text.ends[i] as usize);
        let is_after = spot.x > (place[0] + place[2]) / 2.;
        Some(start + if is_after { text.ends[index] as usize } else { before })
    }

    pub(super) fn select_dragged(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag else { return };
        let (Some(from), Some(to)) = (self.offset_at(drag.from), self.offset_at(drag.to)) else { return };
        let pick = |at: usize| {
            let editor = self.text.read(cx).editor();
            match drag.clicks {
                1 => at..at,
                2 => editor.word_at(at),
                _ => {
                    let text = editor.snapshot();
                    let line = text.rope().byte_to_line(at);
                    let start = text.rope().line_to_byte(line);
                    start..start + text.rope().line(line).to_string().trim_end().len()
                }
            }
        };
        let (from, to) = (pick(from), pick(to));
        self.select(from.start.min(to.start)..from.end.max(to.end), cx);
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let text = self.text.read(cx).editor().snapshot();
            let text = text.rope().byte_slice(self.selected.clone()).to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.read_text(cx);
        let last = self.pages.len().saturating_sub(1);
        let end = self.pages.last().map_or(0., |p| p.width.max(p.height));
        if let Texts::Ready(_) = self.texts {
            let length = self.text.read(cx).editor().snapshot().len();
            return self.select(0..length, cx);
        }
        // As if the mouse had done it, which is remembered until the text has been read.
        let (from, to) = (Spot { page: 0, x: 0., y: 0. }, Spot { page: last, x: end, y: end });
        self.drag = Some(Drag { from, to, clicks: 1 });
    }
}
