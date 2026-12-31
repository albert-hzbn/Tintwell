//! Pages under each other: scrolling, zooming, and which parts are drawn how sharply.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use extension::{Answer, Ask, Page};
use gpui::{
    App, Bounds, Context, Pixels, Point, RenderImage, SharedString, TextRun, Window, fill, point, px, rgb,
    rgba, size,
};

use super::{Picture, Viewer, playing::MOST_VIDEO_PIXELS, text::Texts};
use crate::theme;

/// Between pages, in points.
pub(super) const GAP: f64 = 12.;

/// Pages fit the width of the window, but do not get larger than this by themselves. In pixels per point.
pub(super) const LARGEST_FIT: f64 = 5. / 3.;

/// Larger pictures are stretched instead, because graphics cards and memory have limits.
pub(super) const LONGEST_SIDE: f64 = 4096.;

pub(super) const MOST_PIXELS: f64 = 16_000_000.;

/// A page as it goes on the screen.
pub(super) struct Sheet {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) image: Option<Arc<RenderImage>>,
    pub(super) marks: Vec<(Bounds<Pixels>, u32)>,
    pub(super) message: Option<String>,
    pub(super) is_paper: bool,
}

impl Viewer {
    /// The page in the upper part of the view, counting from 0.
    pub fn page(&self) -> usize {
        let look = self.top + self.visible_height() / 3.;
        self.starts.partition_point(|start| *start <= look).saturating_sub(1)
    }

    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(start) = self.starts.get(page) {
            self.top = start - GAP / 2.;
            cx.notify();
        }
    }

    /// Whether what is shown can be made larger and smaller.
    pub fn has_zoom(&self) -> bool {
        self.is_shown() && !self.is_program() && self.board.is_none()
    }

    pub fn zoom_by(&mut self, factor: f64, cx: &mut Context<Self>) {
        if let Some(notebook) = self.notebook.clone() {
            self.zoom = (self.zoom * factor).clamp(0.4, 5.);
            notebook.update(cx, |view, cx| view.set_zoom(self.zoom as f32, cx));
            return cx.notify();
        }
        let middle = self.view.map(|(bounds, _)| bounds.center());
        self.zoom_at(factor, middle.unwrap_or_default(), cx);
    }

    /// Zooms around a point in the window, so that what is there stays there.
    pub(super) fn zoom_at(&mut self, factor: f64, point: Point<Pixels>, cx: &mut Context<Self>) {
        if let (Some(space), Some((bounds, _))) = (&mut self.space, self.view) {
            let zoom = (self.zoom * factor).clamp(0.2, 50.);
            let side = f32::from(bounds.size.width.min(bounds.size.height)).max(1.);
            let from = point - bounds.center();
            let grows = (zoom / self.zoom) as f32;
            for (shift, from) in self.turned.shift.iter_mut().zip([from.x, from.y]) {
                let from = f32::from(from) / side;
                *shift = from + (*shift - from) * grows;
            }
            space.is_moving = true;
            self.zoom = zoom;
            return cx.notify();
        }
        // Small pictures can get much larger, to see their pixels.
        let fit = self.view.map_or(1., |(_, scale)| scale / self.zoom);
        let largest = if self.is_picture { (32. / fit).max(8.) } else { 8. };
        let zoom = (self.zoom * factor).clamp(0.2, largest);
        if let Some((bounds, scale)) = self.view {
            // How much less there is to see between the edge and the point.
            let less = 1. / scale - self.zoom / zoom / scale;
            self.top += f32::from(point.y - bounds.top()) as f64 * less;
            self.left += f32::from(point.x - bounds.left()) as f64 * less;
            self.view = Some((bounds, scale * zoom / self.zoom));
        }
        self.zoom = zoom;
        cx.notify();
    }

    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        if self.space.is_some() {
            self.turned.shift = [0.; 2];
            self.zoom = 1.;
            return cx.notify();
        }
        self.zoom_by(1. / self.zoom, cx);
    }

    pub(super) fn visible_height(&self) -> f64 {
        self.view.map_or(0., |(bounds, scale)| f32::from(bounds.size.height) as f64 / scale)
    }

    pub(super) fn move_by(&mut self, x: f64, y: f64, cx: &mut Context<Self>) {
        self.left += x;
        self.top += y;
        cx.notify();
    }

    /// Works out what is on screen, and asks for pictures that are missing.
    pub(super) fn lay_out(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Sheet> {
        self.old.drain(..).for_each(|image| cx.drop_image(image, Some(window)));
        if !self.is_shown() {
            return vec![];
        }
        let (width, height) = (f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64);
        if self.space.is_some() {
            return self.lay_out_solid(bounds, window, cx);
        }
        let fit = if self.is_picture {
            (width / self.width).min(height / self.height).min(1.)
        } else {
            ((width - 24.).max(50.) / self.width).min(LARGEST_FIT)
        };
        let scale = fit * self.zoom;
        self.view = Some((bounds, scale));
        let keep = |at: f64, whole: f64, seen: f64, centered: bool| match whole - seen {
            space if space <= 0. => {
                if centered {
                    space / 2.
                } else {
                    0.
                }
            }
            most => at.clamp(0., most),
        };
        self.top = keep(self.top, self.height, height / scale, self.is_picture);
        self.left = keep(self.left, self.width, width / scale, true);

        let first = self.starts.partition_point(|start| *start <= self.top).saturating_sub(1);
        let last = self.starts.partition_point(|start| *start < self.top + height / scale).max(first + 1);
        let last = last.min(self.pages.len());
        let near = first.saturating_sub(1)..(last + 1).min(self.pages.len());
        let far: Vec<_> = self.pictures.keys().copied().filter(|page| !near.contains(page)).collect();
        for page in far {
            let picture = self.pictures.remove(&page).expect("just listed");
            cx.drop_image(picture.image, Some(window));
        }

        let device = window.scale_factor() as f64;
        let wanted = |page: &Page| {
            let (width, height) = (page.width as f64 * scale * device, page.height as f64 * scale * device);
            let by_side = LONGEST_SIDE / width.max(height);
            let most = if self.video.is_some() { MOST_VIDEO_PIXELS } else { MOST_PIXELS };
            let by_area = (most / (width * height)).sqrt();
            let shrink = by_side.min(by_area).min(1.);
            let pixels = |size: f64| (size * shrink).round().max(1.) as u32;
            (pixels(width), pixels(height))
        };
        // Those in view come first.
        let mut missing = (first..last).chain(near).filter(|page| {
            let current = self.pictures.get(page).map(|p| p.size);
            !self.broken.contains_key(page) && current != Some(wanted(&self.pages[*page]))
        });
        let missing = missing.next();
        if self.video.is_some() {
            if !self.drawing && !self.broken.contains_key(&0) && (self.is_due || missing.is_some()) {
                self.watch(wanted(&self.pages[0]), cx);
            }
        } else if self.is_due
            && !self.drawing
            && !self.broken.contains_key(&0)
            && missing.is_none_or(|_| self.pictures.contains_key(&0))
        {
            let frame = (self.frame + 1) % self.frames.len().max(1);
            self.draw(0, frame, wanted(&self.pages[0]), cx);
        } else if let Some(page) = missing.filter(|_| !self.drawing) {
            self.draw(page, if self.is_picture { self.frame } else { page }, wanted(&self.pages[page]), cx);
        }

        let snap = |at: Pixels| px(((f32::from(at) as f64 * device).round() / device) as f32);
        let (matches, selected) = (self.text.read(cx).matches(), &self.selected);
        let sheets = (first..last).map(|index| {
            let page = &self.pages[index];
            let left = snap(self.page_left(page, &bounds, scale));
            let top = snap(bounds.top() + px(((self.starts[index] - self.top) * scale) as f32));
            let picture = self.pictures.get(&index);
            let length = |size: f32| px(((size as f64 * scale * device).round() / device) as f32);
            let sheet = Bounds::new(point(left, top), size(length(page.width), length(page.height)));
            let place = |[x0, y0, x1, y1]: [f32; 4]| {
                let at = |x: f32, y: f32| point(left + px(x * scale as f32), top + px(y * scale as f32));
                Bounds::from_corners(at(x0, y0), at(x1, y1))
            };
            let mut marks = vec![];
            if let Texts::Ready(texts) = &self.texts {
                let (start, text) = &texts[index];
                let end = start + text.text.len();
                let from = matches.partition_point(|m| m.end <= *start);
                let found = matches[from..].iter().take_while(|m| m.start < end).filter(|m| *m != selected);
                marks.extend(found.flat_map(|m| self.boxes(index, m)).map(|b| (place(b), 0xffc80070)));
                if !selected.is_empty() {
                    marks.extend(self.boxes(index, selected).into_iter().map(|b| (place(b), 0x2f7fff60)));
                }
            }
            Sheet {
                bounds: sheet,
                image: picture.map(|p| p.image.clone()),
                marks,
                message: self.broken.get(&index).cloned(),
                is_paper: !self.is_picture,
            }
        });
        sheets.collect()
    }

    /// Asks for the picture of a page. For moving pictures, `part` is the frame, otherwise the same page.
    pub(super) fn draw(&mut self, page: usize, part: usize, size: (u32, u32), cx: &mut Context<Self>) {
        self.drawing = true;
        let is_new = !self.pictures.contains_key(&page) || part != self.frame;
        let start = Instant::now();
        let opening = self.opening;
        let answer = self.ask(Ask::Draw { page: part, width: size.0, height: size.1 });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.opening != opening {
                    return;
                }
                this.drawing = false;
                match answer {
                    Ok(Answer::Drawn { width, height, pixels }) if width <= 8192 && height <= 8192 => {
                        this.replace_picture(page, (width, height), size, pixels);
                        if this.is_picture && is_new {
                            this.frame = part;
                            this.wait_for_next_frame(start.elapsed(), cx);
                        }
                    }
                    Ok(Answer::Failed { reason }) => {
                        if this.has_lost_process() {
                            this.fail(reason, cx);
                        } else {
                            this.broken.insert(page, reason);
                        }
                    }
                    _ => {
                        this.broken.insert(page, "the extension gave no picture".into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn replace_picture(
        &mut self,
        page: usize,
        (width, height): (u32, u32),
        size: (u32, u32),
        pixels: Vec<u8>,
    ) {
        let buffer = image::ImageBuffer::from_raw(width, height, pixels);
        let frame = image::Frame::new(buffer.expect("the size was checked"));
        let image = Arc::new(RenderImage::new(vec![frame]));
        let before = self.pictures.insert(page, Picture { image, size });
        self.old.extend(before.map(|p| p.image));
    }

    pub(super) fn wait(&mut self, time: Duration, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(time);
        self.clock = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                this.is_due = true;
                cx.notify();
            });
        }));
    }
}

pub(super) fn paint(sheets: Vec<Sheet>, view: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    window.with_content_mask(Some(gpui::ContentMask { bounds: view }), |window| {
        for sheet in sheets {
            if sheet.is_paper {
                window.paint_quad(fill(sheet.bounds, rgb(0xffffff)));
            }
            if let Some(image) = sheet.image {
                let _ = window.paint_image(sheet.bounds, sheet.bounds, Default::default(), image, 0, false);
            }
            for (bounds, color) in sheet.marks {
                window.paint_quad(fill(bounds, rgba(color)));
            }
            if let Some(message) = sheet.message {
                let text = SharedString::from(format!("This cannot be shown: {message}"));
                let run = TextRun {
                    len: text.len(),
                    font: theme::code_font(),
                    color: rgb(0xb00020).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(text, px(13.), &[run], None);
                let at = sheet.bounds.origin + point(px(16.), px(16.));
                let _ = line.paint(at, px(18.), gpui::TextAlign::Left, None, window, cx);
            }
        }
    });
}
