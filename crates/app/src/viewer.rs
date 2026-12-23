//! Shows a file that is not text, page by page, with an extension that can draw it. Only pages on screen
//! and next to it are kept as pictures. A file can also be a single picture, which may move.
//!
//! The text of the pages goes into an `EditorView` that is never shown. So finding, copying and asking
//! a model work on it as on any text, and this view marks the results on the pages.

use std::{
    collections::HashMap,
    ops::Range,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use extension::{Answer, Ask, Page, Process, Text, Video};
use futures::channel::oneshot;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, RenderImage,
    ScrollEvent, SharedString, Subscription, Task, TextRun, Window, actions, canvas, div, fill, point,
    prelude::*, px, relative, rgb, rgba, size,
};

use crate::{
    editor_view::{
        Copy, DocumentEnd, DocumentStart, Down, EditorView, Left, PageDown, PageUp, Right, SelectAll,
        SingleCursor, Up,
    },
    picker::field,
    theme,
};

actions!(viewer, [EnterPassword, PlayOrPause, SoundOnOrOff]);

/// Between pages, in points.
const GAP: f64 = 12.;
/// Pages fit the width of the window, but do not get larger than this by themselves. In pixels per point.
const LARGEST_FIT: f64 = 5. / 3.;
/// Larger pictures are stretched instead, because graphics cards and memory have limits.
const LONGEST_SIDE: f64 = 4096.;
const MOST_PIXELS: f64 = 16_000_000.;
/// Videos have less time for each picture.
const MOST_VIDEO_PIXELS: f64 = 3_700_000.;
/// How far the arrow keys go in a video, in milliseconds.
const JUMP: i64 = 5_000;

pub fn bind_keys(cx: &mut App) {
    macro_rules! bind {
        ($($keys:literal => $action:expr),* $(,)?) => {
            $(crate::bind(cx, $keys, Box::new($action), "Viewer");)*
        };
    }
    bind! {
        "up" => Up, "down" => Down, "left" => Left, "right" => Right,
        "pageup" => PageUp, "pagedown" => PageDown, "shift-space" => PageUp, "space" => PageDown,
        "home" => DocumentStart, "end" => DocumentEnd,
        "secondary-home" => DocumentStart, "secondary-end" => DocumentEnd,
        "secondary-up" => DocumentStart, "secondary-down" => DocumentEnd,
        "secondary-c" => Copy, "ctrl-insert" => Copy, "secondary-a" => SelectAll, "escape" => SingleCursor,
    }
    crate::bind(cx, "enter", Box::new(EnterPassword), "Password");
    crate::bind(cx, "space", Box::new(PlayOrPause), "Video");
    crate::bind(cx, "m", Box::new(SoundOnOrOff), "Video");
}

pub enum ViewerEvent {
    /// The text of the pages can be searched now.
    TextReady,
    /// A right click at a place in the window.
    MenuWanted(Point<Pixels>),
    /// The user wants to start the extension again, or to add it.
    Retry,
}

enum State {
    /// No extension has the file.
    Closed,
    Opening,
    Password {
        again: bool,
    },
    Shown,
    Failed(String),
}

enum Texts {
    None,
    Loading,
    /// The text of each page and where it starts in the whole.
    Ready(Vec<(usize, Text)>),
}

struct Picture {
    image: Arc<RenderImage>,
    /// The size that was asked for.
    size: (u32, u32),
}

/// A video as it plays.
struct Playing {
    about: Video,
    /// The time in it, in milliseconds.
    at: u32,
    is_on: bool,
    is_silent: bool,
    /// The place on the bar that the mouse holds, and the last one that the extension was told.
    dragged: Option<(u32, u32)>,
    /// Where the bar for the time is.
    bar: Bounds<Pixels>,
}

/// A place on a page, in points.
#[derive(Clone, Copy)]
struct Spot {
    page: usize,
    x: f32,
    y: f32,
}

struct Drag {
    from: Spot,
    to: Spot,
    clicks: usize,
}

pub struct Viewer {
    /// The extension's name, for messages.
    name: String,
    path: PathBuf,
    /// When the file was changed last before it was read.
    changed: Option<SystemTime>,
    /// The text of all pages, and what is selected and found in it.
    text: Entity<EditorView>,
    focus: FocusHandle,
    state: State,
    process: Option<(Arc<Process>, u64)>,
    /// Counts how often the file was opened, to leave out answers about an earlier time.
    opening: usize,
    password: Entity<EditorView>,
    pages: Vec<Page>,
    /// Whether the only page is a picture, which fits the window and is dragged with the mouse.
    is_picture: bool,
    /// How long each frame of a moving picture stays, in milliseconds.
    frames: Vec<u32>,
    frame: usize,
    /// Whether it is time for the next frame.
    is_due: bool,
    /// Waits for that. There is only one, so that the picture never moves at double speed.
    clock: Option<Task<()>>,
    video: Option<Playing>,
    /// Where the mouse has dragged the picture to.
    pan: Option<Point<Pixels>>,
    /// Where each page starts, in points from the top of the first.
    starts: Vec<f64>,
    height: f64,
    /// The widest page.
    width: f64,
    /// What is at the top left of the view, in points.
    top: f64,
    left: f64,
    zoom: f64,
    pictures: HashMap<usize, Picture>,
    /// Replaced pictures that still use the graphics card's memory.
    old: Vec<Arc<RenderImage>>,
    broken: HashMap<usize, String>,
    drawing: bool,
    texts: Texts,
    /// The selection that was shown last.
    selected: Range<usize>,
    drag: Option<Drag>,
    /// Where the view was drawn, with pixels per point.
    view: Option<(Bounds<Pixels>, f64)>,
    _subscriptions: [Subscription; 2],
}

/// A page as it goes on the screen.
struct Sheet {
    bounds: Bounds<Pixels>,
    image: Option<Arc<RenderImage>>,
    marks: Vec<(Bounds<Pixels>, u32)>,
    message: Option<String>,
    is_paper: bool,
}

impl EventEmitter<ViewerEvent> for Viewer {}

impl Focusable for Viewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Viewer {
    /// `text` gets the text of the pages. Its focus is that of this view.
    pub fn new(
        name: String,
        path: PathBuf,
        text: Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let selection = cx.observe(&text, |this, text, cx| {
            let selected = text.read(cx).editor().newest().range();
            if this.selected != selected {
                this.selected = selected.clone();
                if this.drag.is_none() && !selected.is_empty() {
                    this.reveal(&selected);
                }
            }
            cx.notify();
        });
        let password = cx.new(|cx| EditorView::password("Password", cx));
        let focus = text.focus_handle(cx);
        let focused = cx.on_focus(&focus, window, |this, window, cx| {
            if matches!(this.state, State::Password { .. }) {
                window.focus(&this.password.focus_handle(cx), cx);
            }
        });
        Viewer {
            name,
            path,
            changed: None,
            text,
            focus,
            state: State::Closed,
            process: None,
            opening: 0,
            password,
            pages: vec![],
            is_picture: false,
            frames: vec![],
            frame: 0,
            is_due: false,
            clock: None,
            video: None,
            pan: None,
            starts: vec![],
            height: 0.,
            width: 1.,
            top: 0.,
            left: 0.,
            zoom: 1.,
            pictures: HashMap::new(),
            old: vec![],
            broken: HashMap::new(),
            drawing: false,
            texts: Texts::None,
            selected: 0..0,
            drag: None,
            view: None,
            _subscriptions: [selection, focused],
        }
    }

    /// Reads the file, with the password that was typed, if any. The place on the page stays.
    pub fn open(&mut self, process: Arc<Process>, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        self.state = State::Opening;
        self.changed = self.modified();
        let document = process.new_document();
        self.process = Some((process, document));
        let password = self.password.read(cx).text();
        let answer = self.ask(Ask::Open { path: self.path.clone(), password: password.clone() });
        let opening = self.opening;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.opening != opening {
                    return;
                }
                match answer {
                    Ok(Answer::Opened { pages, picture, frames, video }) => {
                        this.show(pages, picture, frames, video);
                    }
                    Ok(Answer::NeedsPassword) => {
                        this.state = State::Password { again: !password.is_empty() };
                        this.process = None;
                        if this.focus.is_focused(window) {
                            window.focus(&this.password.focus_handle(cx), cx);
                        }
                    }
                    Ok(Answer::Failed { reason }) => this.fail(reason, cx),
                    _ => this.fail("the extension gave no answer".into(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Shows another copy of the file from the next time that it is opened.
    pub fn set_path(&mut self, path: PathBuf) {
        self.path = path;
    }

    /// Lets go of the extension, which ends if nothing else uses it.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let Some((process, document)) = self.process.take() {
            process.close(document);
        }
        self.opening += 1;
        self.state = State::Closed;
        self.old.extend(self.pictures.drain().map(|(_, p)| p.image));
        self.broken.clear();
        self.drawing = false;
        self.texts = Texts::None;
        self.drag = None;
        self.pan = None;
        self.clock = None;
        cx.notify();
    }

    pub fn fail(&mut self, reason: String, cx: &mut Context<Self>) {
        self.close(cx);
        self.state = State::Failed(reason);
    }

    fn show(&mut self, pages: Vec<Page>, is_picture: bool, frames: Vec<u32>, video: Option<Video>) {
        self.state = State::Shown;
        self.is_picture = is_picture;
        self.frames = frames;
        self.frame = 0;
        self.is_due = video.is_some();
        self.video = video.map(|about| Playing {
            about,
            at: 0,
            is_on: false,
            is_silent: false,
            dragged: None,
            bar: Bounds::default(),
        });
        self.starts.clear();
        let gap = if is_picture { 0. } else { GAP };
        let mut at = gap;
        for page in &pages {
            self.starts.push(at);
            at += page.height as f64 + gap;
        }
        self.height = at;
        self.width = pages.iter().map(|p| p.width as f64).fold(1., f64::max);
        self.pages = pages;
    }

    fn modified(&self) -> Option<SystemTime> {
        self.path.metadata().and_then(|m| m.modified()).ok()
    }

    /// Whether another program wrote the file since it was read.
    pub fn is_outdated(&self) -> bool {
        let now = self.modified();
        now.is_some() && now != self.changed
    }

    fn ask(&self, ask: Ask) -> oneshot::Receiver<Answer> {
        let (sender, answer) = oneshot::channel();
        if let Some((process, document)) = &self.process {
            process.ask(*document, ask, move |answer| drop(sender.send(answer)));
        }
        answer
    }

    /// Frees the pictures, for a tab that is not on screen any more.
    pub fn rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_playing() {
            self.play(false, cx);
        }
        self.old.extend(self.pictures.drain().map(|(_, p)| p.image));
        self.old.drain(..).for_each(|image| cx.drop_image(image, Some(window)));
    }

    pub fn is_shown(&self) -> bool {
        matches!(self.state, State::Shown)
    }

    /// Whether no extension is at work on the file.
    pub fn is_closed(&self) -> bool {
        matches!(self.state, State::Closed)
    }

    /// Why there are no pages to see, if that is so.
    pub fn problem(&self) -> Option<String> {
        match &self.state {
            State::Closed => Some(format!("{} is needed to show this file.", self.name)),
            State::Failed(reason) => Some(format!("{} cannot show this file: {reason}.", self.name)),
            State::Password { again: false } => Some("This file needs a password.".into()),
            State::Password { again: true } => Some("That is not the password.".into()),
            State::Opening | State::Shown => None,
        }
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn is_picture(&self) -> bool {
        self.is_picture
    }

    /// The frame of a moving picture that is on screen, counting from 0.
    pub fn frame(&self) -> usize {
        self.frame
    }

    /// Where the user is in the file, for the status bar.
    pub fn place(&self) -> String {
        match self.pages.first() {
            Some(picture) if self.is_picture => {
                format!("{} × {}", picture.width, picture.height)
            }
            _ => format!("Page {} of {}", self.page() + 1, self.page_count()),
        }
    }

    /// How large everything is, in percent: of the real size for pictures, of the width that fits for pages.
    pub fn percent(&self) -> u32 {
        let size = if self.is_picture { self.view.map_or(1., |(_, scale)| scale) } else { self.zoom };
        (size * 100.).round() as u32
    }

    /// The page in the upper part of the view, counting from 0.
    pub fn page(&self) -> usize {
        let look = self.top + self.visible_height() / 3.;
        self.starts.partition_point(|start| *start <= look).saturating_sub(1)
    }

    /// The pages that are kept as pictures.
    pub fn pictures(&self) -> usize {
        self.pictures.len()
    }

    /// The process that shows the file.
    pub fn process_id(&self) -> Option<u32> {
        self.process.as_ref().and_then(|(p, _)| p.id())
    }

    pub fn is_reading_text(&self) -> bool {
        matches!(self.texts, Texts::Loading)
    }

    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(start) = self.starts.get(page) {
            self.top = start - GAP / 2.;
            cx.notify();
        }
    }

    pub fn zoom_by(&mut self, factor: f64, cx: &mut Context<Self>) {
        let middle = self.view.map(|(bounds, _)| bounds.center());
        self.zoom_at(factor, middle.unwrap_or_default(), cx);
    }

    /// Zooms around a point in the window, so that what is there stays there.
    fn zoom_at(&mut self, factor: f64, point: Point<Pixels>, cx: &mut Context<Self>) {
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
        self.zoom_by(1. / self.zoom, cx);
    }

    fn visible_height(&self) -> f64 {
        self.view.map_or(0., |(bounds, scale)| f32::from(bounds.size.height) as f64 / scale)
    }

    fn move_by(&mut self, x: f64, y: f64, cx: &mut Context<Self>) {
        self.left += x;
        self.top += y;
        cx.notify();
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

    fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        // Known already, so the view does not jump there.
        self.selected = range.clone();
        self.text.update(cx, |t, cx| t.show(range, cx));
    }

    /// The boxes on a page that a range of the whole text covers, joined where they touch.
    fn boxes(&self, page: usize, range: &Range<usize>) -> Vec<[f32; 4]> {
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
    fn reveal(&mut self, range: &Range<usize>) {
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
    fn spot_at(&self, position: Point<Pixels>) -> Option<Spot> {
        let (bounds, scale) = self.view?;
        let y = self.top + f32::from(position.y - bounds.top()) as f64 / scale;
        let page = self.starts.partition_point(|start| *start <= y).saturating_sub(1);
        let size = self.pages.get(page)?;
        let x = f32::from(position.x - self.page_left(size, &bounds, scale)) as f64 / scale;
        Some(Spot { page, x: x as f32, y: (y - self.starts[page]) as f32 })
    }

    fn page_left(&self, page: &Page, bounds: &Bounds<Pixels>, scale: f64) -> Pixels {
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

    fn select_dragged(&mut self, cx: &mut Context<Self>) {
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

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.is_picture {
            self.pan = Some(event.position);
            if let Some((_, scale)) = self.view.filter(|_| event.click_count == 2) {
                // Between the whole picture and its real size.
                let is_real = (scale - 1.).abs() < 0.001;
                self.zoom_by(if is_real { 1. / self.zoom } else { 1. / scale }, cx);
            }
            return;
        }
        let Some(spot) = self.spot_at(event.position) else { return };
        self.read_text(cx);
        self.drag = Some(Drag { from: spot, to: spot, clicks: event.click_count });
        self.select_dragged(cx);
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            self.pan = None;
        } else if self.video.as_ref().is_some_and(|video| video.dragged.is_some()) {
            return self.drag_time(event.position.x, cx);
        }
        if let (Some(from), Some((_, scale))) = (self.pan, self.view) {
            self.pan = Some(event.position);
            let moved = |by: Pixels| -f32::from(by) as f64 / scale;
            return self.move_by(moved(event.position.x - from.x), moved(event.position.y - from.y), cx);
        }
        let spot = self.spot_at(event.position);
        if let (Some(drag), Some(spot)) = (&mut self.drag, spot) {
            drag.to = spot;
            self.select_dragged(cx);
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((_, scale)) = self.view else { return };
        let delta = event.delta.pixel_delta(px(40.));
        // Pictures fit the window, so there is no other use for the wheel.
        if event.modifiers.secondary(cx) || self.is_picture {
            return self.zoom_at((f32::from(delta.y) as f64 / 600.).exp(), event.position, cx);
        }
        self.move_by(-f32::from(delta.x) as f64 / scale, -f32::from(delta.y) as f64 / scale, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let text = self.text.read(cx).editor().snapshot();
            let text = text.rope().byte_slice(self.selected.clone()).to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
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

    /// Works out what is on screen, and asks for pictures that are missing.
    fn lay_out(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Sheet> {
        self.old.drain(..).for_each(|image| cx.drop_image(image, Some(window)));
        if !self.is_shown() {
            return vec![];
        }
        let (width, height) = (f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64);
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
    fn draw(&mut self, page: usize, part: usize, size: (u32, u32), cx: &mut Context<Self>) {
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

    pub fn is_playing(&self) -> bool {
        self.video.as_ref().is_some_and(|video| video.is_on)
    }

    /// The time in a video, in milliseconds.
    pub fn time(&self) -> Option<u32> {
        self.video.as_ref().map(|video| video.at)
    }

    /// Tells the video something, and looks at once what comes of it.
    fn tell(&mut self, ask: Ask, cx: &mut Context<Self>) {
        drop(self.ask(ask));
        self.is_due = true;
        cx.notify();
    }

    pub fn play(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        video.is_on = on;
        self.tell(Ask::Play { on }, cx);
    }

    fn play_or_pause(&mut self, cx: &mut Context<Self>) {
        self.play(!self.is_playing(), cx);
    }

    fn sound_on_or_off(&mut self, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        video.is_silent = !video.is_silent;
        let percent = if video.is_silent { 0 } else { 100 };
        self.tell(Ask::Volume { percent }, cx);
    }

    /// Goes on or back in a video.
    fn jump(&mut self, by: i64, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        let to = (video.at as i64 + by).clamp(0, video.about.duration as i64) as u32;
        video.at = to;
        self.tell(Ask::Seek { to }, cx);
    }

    /// Goes to where the mouse is on the bar for the time.
    fn drag_time(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        let part = f32::from(x - video.bar.left()) / f32::from(video.bar.size.width).max(1.);
        let to = (part.clamp(0., 1.) as f64 * video.about.duration as f64) as u32;
        video.at = to;
        let told = video.dragged.map(|(_, told)| told);
        video.dragged = Some((to, told.unwrap_or(u32::MAX)));
        self.is_due = true;
        cx.notify();
    }

    /// Asks what a video shows now.
    fn watch(&mut self, size: (u32, u32), cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        // While the mouse moves, each place waits until the one before is on screen.
        if let Some((to, told)) = &mut video.dragged
            && to != told
        {
            *told = *to;
            let to = *to;
            drop(self.ask(Ask::Seek { to }));
        }
        self.drawing = true;
        self.is_due = false;
        self.clock = None;
        let opening = self.opening;
        let (width, height) = size;
        let answer = self.ask(Ask::Watch { width, height, again: !self.pictures.contains_key(&0) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.opening != opening {
                    return;
                }
                this.drawing = false;
                match answer {
                    Ok(Answer::Shown { width, height, at, playing, again, pixels })
                        if width <= 8192 && height <= 8192 =>
                    {
                        if width > 0 {
                            this.replace_picture(0, (width, height), size, pixels);
                        }
                        // The answer may be older than what the user did since.
                        if let Some(video) = this.video.as_mut().filter(|_| !this.is_due) {
                            video.is_on = playing;
                            video.at = video.dragged.map_or(at, |(to, _)| to);
                        }
                        if let Some(again) = again {
                            this.wait(Duration::from_millis(again as u64), cx);
                        }
                    }
                    Ok(Answer::Failed { reason }) if this.has_lost_process() => this.fail(reason, cx),
                    Ok(Answer::Failed { reason }) => drop(this.broken.insert(0, reason)),
                    _ => drop(this.broken.insert(0, "the extension gave no picture".into())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn has_lost_process(&self) -> bool {
        self.process.as_ref().is_some_and(|(process, _)| process.has_ended())
    }

    fn replace_picture(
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

    fn wait(&mut self, time: Duration, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(time);
        self.clock = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                this.is_due = true;
                cx.notify();
            });
        }));
    }

    /// The next frame comes only if this one gets drawn, so a picture that nobody sees costs nothing.
    fn wait_for_next_frame(&mut self, late: Duration, cx: &mut Context<Self>) {
        self.is_due = false;
        let Some(stays) = self.frames.get(self.frame).filter(|_| self.frames.len() > 1) else { return };
        let stays = Duration::from_millis((*stays).max(10) as u64).saturating_sub(late);
        self.wait(stays, cx);
    }

    /// The controls below a video.
    fn render_controls(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let video = self.video.as_ref()?;
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_none()
                .w(px(56.))
                .py_1()
                .rounded_sm()
                .text_center()
                .cursor_pointer()
                .hover(|d| d.bg(theme::hover()))
                .child(label)
        };
        let time = |at: u32| {
            let seconds = at / 1000;
            let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
            if hours > 0 {
                format!("{hours}:{minutes:02}:{seconds:02}")
            } else {
                format!("{minutes}:{seconds:02}")
            }
        };
        let part = video.at as f32 / video.about.duration.max(1) as f32;
        let view = cx.entity();
        let bar = div()
            .id("time")
            .flex_1()
            .h(theme::scaled(24.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.drag_time(event.position.x, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(6.))
                    .rounded_sm()
                    .bg(theme::border())
                    .child(div().h_full().rounded_sm().bg(theme::button()).w(relative(part.clamp(0., 1.))))
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                view.update(cx, |view, _| {
                                    view.video.iter_mut().for_each(|video| video.bar = bounds);
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    ),
            );
        let row = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .border_t_1()
            .border_color(theme::border())
            .child(
                button("play", if video.is_on { "Pause" } else { "Play" })
                    .on_click(cx.listener(|this, _, _, cx| this.play_or_pause(cx))),
            )
            .child(bar)
            .child(div().flex_none().child(format!("{} / {}", time(video.at), time(video.about.duration))));
        Some(row.when(video.about.has_sound, |row| {
            row.child(
                button("sound", if video.is_silent { "Unmute" } else { "Mute" })
                    .on_click(cx.listener(|this, _, _, cx| this.sound_on_or_off(cx))),
            )
        }))
    }

    fn render_message(&self, text: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = |label: &'static str| {
            div()
                .id("retry")
                .flex_none()
                .px_3()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .bg(theme::button())
                .text_color(theme::button_text())
                .child(label)
        };
        let help = match &self.state {
            State::Password { .. } => div()
                .key_context("Password")
                .on_action(cx.listener(|_, _: &EnterPassword, _, cx| cx.emit(ViewerEvent::Retry)))
                .flex()
                .gap_2()
                .child(field(&self.password).w(px(240.)))
                .child(button("Open").on_click(cx.listener(|_, _, _, cx| cx.emit(ViewerEvent::Retry)))),
            state => {
                let label = if matches!(state, State::Closed) { "Add the Extension" } else { "Try Again" };
                div().child(button(label).on_click(cx.listener(|_, _, _, cx| cx.emit(ViewerEvent::Retry))))
            }
        };
        div()
            .size_full()
            .p_4()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().max_w(px(560.)).child(text))
            .child(help)
    }
}

fn paint(sheets: Vec<Sheet>, view: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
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

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().overflow_hidden().bg(theme::panel()).text_color(theme::text());
        if let Some(problem) = self.problem() {
            let focused = matches!(self.state, State::Closed | State::Failed(_));
            let root = root.when(focused, |root| root.track_focus(&self.focus));
            return root.child(self.render_message(problem, cx)).into_any_element();
        }
        let view = cx.entity();
        let line = 40. / LARGEST_FIT;
        let controls = self.render_controls(cx);
        let is_video = controls.is_some();
        let sideways = move |this: &mut Self, by: f64, cx: &mut Context<Self>| match is_video {
            true => this.jump(if by < 0. { -JUMP } else { JUMP }, cx),
            false => this.move_by(by, 0., cx),
        };
        root.key_context(if is_video { "Viewer Video" } else { "Viewer" })
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &PlayOrPause, _, cx| this.play_or_pause(cx)))
            .on_action(cx.listener(|this, _: &SoundOnOrOff, _, cx| this.sound_on_or_off(cx)))
            .track_focus(&self.focus)
            .cursor(if self.is_picture { CursorStyle::Arrow } else { CursorStyle::IBeam })
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|this, _: &SingleCursor, _, cx| {
                let at = this.selected.start;
                this.select(at..at, cx);
            }))
            .on_action(cx.listener(move |this, _: &Up, _, cx| this.move_by(0., -line, cx)))
            .on_action(cx.listener(move |this, _: &Down, _, cx| this.move_by(0., line, cx)))
            .on_action(cx.listener(move |this, _: &Left, _, cx| sideways(this, -line, cx)))
            .on_action(cx.listener(move |this, _: &Right, _, cx| sideways(this, line, cx)))
            .on_action(
                cx.listener(|this, _: &PageUp, _, cx| this.move_by(0., -this.visible_height() * 0.9, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PageDown, _, cx| this.move_by(0., this.visible_height() * 0.9, cx)),
            )
            .on_action(cx.listener(|this, _: &DocumentStart, _, cx| this.move_by(0., -this.height, cx)))
            .on_action(cx.listener(|this, _: &DocumentEnd, _, cx| this.move_by(0., this.height, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.emit(ViewerEvent::MenuWanted(event.position));
                }),
            )
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.pan = None;
                    this.video.iter_mut().for_each(|video| video.dragged = None);
                    this.is_due |= this.video.is_some();
                    // While the text is still being read, this remembers what to select in it.
                    if matches!(this.texts, Texts::Ready(_)) {
                        this.drag = None;
                    }
                }),
            )
            .on_scroll(cx.listener(Self::scroll))
            .child(
                canvas(
                    move |bounds, window, cx| view.update(cx, |view, cx| view.lay_out(bounds, window, cx)),
                    move |bounds, sheets, window, cx| paint(sheets, bounds, window, cx),
                )
                .w_full()
                .flex_1(),
            )
            .children(controls)
            .into_any_element()
    }
}
