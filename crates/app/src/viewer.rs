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

use extension::{
    Answer, Ask, Look, Page, Process, Seen, Solid, Text, Video,
    form::Fill,
    notebook::{Start, Work},
};
use futures::channel::oneshot;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Entity, EventEmitter, FocusHandle,
    Focusable, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, RenderImage,
    ScrollEvent, SharedString, Subscription, Task, TextRun, Window, actions, canvas, div, fill, point,
    prelude::*, px, relative, rgb, rgba, size,
};

use crate::{
    editor_view::{
        Copy, DocumentEnd, DocumentStart, Down, EditorView, Left, PageDown, PageUp, Redo, Right, SelectAll,
        SingleCursor, Undo, Up,
    },
    form::{FormEvent, FormView},
    form_files::difference,
    notebook::{NotebookEvent, NotebookView},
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
/// Things in space have even less time while they move.
const MOST_MOVING_PIXELS: f64 = 1_000_000.;
/// How long each step stays at least while they follow each other.
const STEP_STAYS: Duration = Duration::from_millis(100);
/// How far the arrow keys turn a thing in space, in radians.
const TURN: f32 = std::f32::consts::PI / 12.;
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
    /// Something was done in a form. The texts are not there yet.
    Fill(Fill),
    /// A notebook needs a program that runs its code.
    Start(Start),
    /// The user wants another program for that.
    ChoosePython(String),
    /// A form changed the texts of these files.
    Filled(Vec<(String, String)>),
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

/// A thing in space, and how the user looks at it.
struct Space {
    about: Solid,
    /// What is on screen, or was asked for last.
    drawn: Option<Look>,
    /// Whether it has moved since it was drawn well.
    is_moving: bool,
    /// What the extension said about the picture.
    seen: Seen,
    /// The choice whose options are shown.
    unfolded: Option<usize>,
    /// Whether one step follows the other by itself.
    is_running: bool,
    /// Where the bar of the slider is, and whether the mouse holds it.
    bar: Bounds<Pixels>,
    is_sliding: bool,
}

/// From where the user looks at a thing in space. This stays when the file is read again.
struct Turned {
    /// A quaternion: x, y, z and w.
    turn: [f32; 4],
    /// To the right and down, in parts of the shorter side.
    shift: [f32; 2],
    /// None until the extension said where to begin.
    step: Option<usize>,
    chosen: Vec<usize>,
    slider: f32,
}

const STRAIGHT: [f32; 4] = [0., 0., 0., 1.];

/// Gets a file from where the shown one was copied from, and puts it beside the copy. The name is a path
/// from there. This may take long.
pub type Fetch = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Whether a path leads from a folder to something in it.
fn leads_inside(path: &str) -> bool {
    let mut parts = std::path::Path::new(path).components().peekable();
    parts.peek().is_some()
        && !path.contains(['\\', ':'])
        && parts.all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// The turn `first`, and then one to the right and one down on the screen, in radians.
fn turned(first: [f32; 4], right: f32, down: f32) -> [f32; 4] {
    let angle = right.hypot(down);
    if angle == 0. {
        return first;
    }
    let (sin, cos) = (angle / 2.).sin_cos();
    let (x, y, z, w) = (down / angle * sin, right / angle * sin, 0., cos);
    let [a, b, c, d] = first;
    let all = [
        w * a + x * d + y * c - z * b,
        w * b - x * c + y * d + z * a,
        w * c + x * b - y * a + z * d,
        w * d - x * a - y * b - z * c,
    ];
    // Many small turns would add up to something that is not a turn any more.
    let length = all.iter().map(|v| v * v).sum::<f32>().sqrt();
    all.map(|v| v / length)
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
    space: Option<Space>,
    /// The view of a form, and the names of its files.
    form: Option<(Entity<FormView>, Vec<String>)>,
    was_filled: bool,
    notebook: Option<Entity<NotebookView>>,
    /// The text of the notebook that the extension knows, and its version in the editor.
    known: (Option<String>, u64),
    /// What the notebook is about, in a few words.
    about: String,
    /// Who waits until the text has everything that was typed.
    waiting: Vec<oneshot::Sender<()>>,
    turned: Turned,
    /// For a copy from another computer: what is in the same folder there, and how to get it.
    beside: Option<(Vec<String>, Fetch)>,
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
            if let Some(notebook) = &this.notebook {
                let version = text.read(cx).editor().snapshot().version();
                if std::mem::replace(&mut this.known.1, version) != version {
                    notebook.clone().update(cx, |notebook, cx| notebook.ask_again(cx));
                }
                return;
            }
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
            space: None,
            form: None,
            was_filled: false,
            notebook: None,
            known: (None, 0),
            about: String::new(),
            waiting: vec![],
            turned: Turned { turn: STRAIGHT, shift: [0.; 2], step: None, chosen: vec![], slider: 0.5 },
            beside: None,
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
        let beside = self.beside.as_ref().map(|(names, _)| names.clone());
        let ask = Ask::Open { path: self.path.clone(), password: password.clone(), beside };
        let answer = self.ask_with_files(ask, cx);
        let opening = self.opening;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.opening != opening {
                    return;
                }
                match answer {
                    Some(Answer::Opened { pages, picture, frames, video, solid, form, notebook }) => {
                        this.show(pages, picture, frames, video);
                        this.show_form(form, window, cx);
                        this.show_notebook(notebook, window, cx);
                        this.space = None;
                        solid.into_iter().for_each(|solid| this.show_solid(solid));
                    }
                    Some(Answer::NeedsPassword) => {
                        this.state = State::Password { again: !password.is_empty() };
                        this.process = None;
                        if this.focus.is_focused(window) {
                            window.focus(&this.password.focus_handle(cx), cx);
                        }
                    }
                    Some(Answer::Failed { reason }) => this.fail(reason, cx),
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
        self.waiting.clear();
        self.notebook.iter().for_each(|view| view.clone().update(cx, |view, cx| view.close(cx)));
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

    /// For a copy from another computer: what is in the same folder there, and how to get it.
    pub fn set_beside(&mut self, names: Vec<String>, fetch: Fetch) {
        self.beside = Some((names, fetch));
    }

    /// Asks again when the extension got the files that it needs.
    fn ask_with_files(&self, ask: Ask, cx: &mut Context<Self>) -> Task<Option<Answer>> {
        let Some((process, document)) = self.process.clone() else { return Task::ready(None) };
        let fetch = self.beside.as_ref().map(|(_, fetch)| fetch.clone());
        cx.background_spawn(async move {
            let mut before = None;
            loop {
                let (sender, answer) = oneshot::channel();
                process.ask(document, ask.clone(), move |answer| drop(sender.send(answer)));
                let name = match answer.await {
                    Ok(Answer::Needs { name }) => name,
                    answer => return answer.ok(),
                };
                let Some(fetch) = fetch.as_ref().filter(|_| leads_inside(&name)) else {
                    return Some(Answer::failed(format!("the file {name} is missing")));
                };
                if let Err(reason) = fetch(&name) {
                    return Some(Answer::failed(format!("{name} cannot be read: {reason}")));
                }
                if before.as_ref() == Some(&name) {
                    return Some(Answer::failed(format!("{name} is of no use")));
                }
                before = Some(name);
            }
        })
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
        if self.notebook.is_some() {
            return self.about.clone();
        }
        if let Some(space) = &self.space {
            return space.seen.about.clone();
        }
        if self.form.is_some() {
            return String::new();
        }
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
        if let Some(notebook) = self.notebook.clone() {
            self.zoom = (self.zoom * factor).clamp(0.4, 5.);
            notebook.update(cx, |view, cx| view.set_zoom(self.zoom as f32, cx));
            return cx.notify();
        }
        let middle = self.view.map(|(bounds, _)| bounds.center());
        self.zoom_at(factor, middle.unwrap_or_default(), cx);
    }

    /// Zooms around a point in the window, so that what is there stays there.
    fn zoom_at(&mut self, factor: f64, point: Point<Pixels>, cx: &mut Context<Self>) {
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
            if self.space.is_some() {
                if event.click_count == 2 {
                    self.turned.turn = STRAIGHT;
                    self.reset_zoom(cx);
                }
                return;
            }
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
        } else if self.space.as_ref().is_some_and(|space| space.is_sliding) {
            return self.slide_to(event.position.x, cx);
        }
        if let (Some(from), Some((_, scale))) = (self.pan, self.view) {
            self.pan = Some(event.position);
            if self.space.is_some() {
                return self.drag_solid(event.position - from, event.modifiers.shift, cx);
            }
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

    /// How many states a thing in space has. 1 for all else.
    pub fn steps(&self) -> usize {
        self.space.as_ref().map_or(1, |space| space.about.steps.max(1))
    }

    /// The state that is on screen, counting from 0.
    pub fn step(&self) -> usize {
        self.turned.step.unwrap_or(0)
    }

    /// What the extension said about what is on screen, if it is a thing in space.
    pub fn seen(&self) -> Option<&Seen> {
        self.space.as_ref().map(|space| &space.seen)
    }

    fn show_form(&mut self, files: Option<Vec<String>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = files else {
            self.form = None;
            return;
        };
        if self.form.is_none() {
            let view = cx.new(|cx| FormView::new(self.focus.clone(), cx));
            cx.subscribe_in(&view, window, |_, _, event: &FormEvent, _, cx| {
                cx.emit(ViewerEvent::Fill(event.0.clone()));
            })
            .detach();
            self.form = Some((view, files));
        }
        if let Some((view, _)) = &self.form {
            view.clone().update(cx, |view, cx| view.start_over(cx));
        }
    }

    fn show_notebook(&mut self, is_there: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !is_there {
            self.notebook = None;
            return;
        }
        if self.notebook.is_none() {
            let view = cx.new(|cx| NotebookView::new(self.focus.clone(), cx));
            cx.subscribe_in(&view, window, |this, _, event: &NotebookEvent, window, cx| match event {
                NotebookEvent::Work => this.work(window, cx),
                NotebookEvent::Start(start) => cx.emit(ViewerEvent::Start(start.clone())),
                NotebookEvent::ChoosePython(path) => cx.emit(ViewerEvent::ChoosePython(path.clone())),
                NotebookEvent::MenuWanted(at) => cx.emit(ViewerEvent::MenuWanted(*at)),
            })
            .detach();
            self.notebook = Some(view);
        }
        self.known = (None, self.text.read(cx).editor().snapshot().version());
        if let Some(view) = &self.notebook {
            view.clone().update(cx, |view, cx| view.start_over(cx));
        }
    }

    pub fn notebook(&self) -> Option<&Entity<NotebookView>> {
        self.notebook.as_ref()
    }

    /// Tells the extension what was done in a notebook, and puts the new text into the editor.
    fn work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.notebook.clone() else { return };
        let acts = view.update(cx, |view, _| view.take_acts());
        let text = Some(self.text.read(cx).text()).filter(|text| Some(text) != self.known.0.as_ref());
        if text.is_some() {
            self.known.0.clone_from(&text);
        }
        let opening = self.opening;
        let answer = self.ask(Ask::Work(Work { text, acts }));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.opening != opening {
                    return;
                }
                match answer {
                    Ok(Answer::Notebook(mut book)) => {
                        this.about.clone_from(&book.about);
                        if let Some(new) = book.text.take() {
                            let old = this.text.read(cx).text();
                            // Something else may have changed it meanwhile, which then counts.
                            if Some(&old) == this.known.0.as_ref() {
                                let (range, part) = difference(&old, &new);
                                this.text.update(cx, |text, cx| text.update(cx, |e| e.replace(range, part)));
                                this.known = (Some(new), this.text.read(cx).editor().snapshot().version());
                            }
                        }
                        view.update(cx, |view, cx| view.show(*book, window, cx));
                        if !view.read(cx).is_ahead() {
                            this.waiting.drain(..).for_each(|waiting| waiting.send(()).unwrap_or(()));
                        }
                    }
                    Ok(Answer::Failed { reason }) => this.fail(reason.trim_end_matches('.').to_owned(), cx),
                    _ => this.fail("the extension gave no answer".into(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ends when the text has everything that was typed in a notebook. None if it does already.
    pub fn settle(&mut self, cx: &App) -> Option<oneshot::Receiver<()>> {
        self.notebook.as_ref().filter(|view| self.is_shown() && view.read(cx).is_ahead())?;
        let (sender, settled) = oneshot::channel();
        self.waiting.push(sender);
        Some(settled)
    }

    /// Whether a form was not filled before. Only true once.
    pub fn is_first_look(&mut self) -> bool {
        !std::mem::replace(&mut self.was_filled, true)
    }

    /// The names of the files that a form writes.
    pub fn form_files(&self) -> &[String] {
        self.form.as_ref().map_or(&[], |(_, files)| files)
    }

    pub fn form(&self) -> Option<&Entity<FormView>> {
        self.form.as_ref().map(|(view, _)| view)
    }

    /// Asks the extension to fill the form.
    pub fn fill(&mut self, fill: Fill, cx: &mut Context<Self>) {
        let opening = self.opening;
        let answer = self.ask_with_files(Ask::Fill(fill), cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                let Some((view, _)) = this.form.clone().filter(|_| this.opening == opening) else { return };
                match answer {
                    Some(Answer::Form(mut form)) => {
                        let files = std::mem::take(&mut form.files);
                        // While the mouse still moves a slider, the texts wait.
                        if view.update(cx, |view, cx| view.show(*form, cx)) && !files.is_empty() {
                            cx.emit(ViewerEvent::Filled(files));
                        }
                        // After the texts have changed.
                        view.update(cx, |view, cx| view.go_on(cx));
                    }
                    Some(Answer::Failed { reason }) => this.fail(reason, cx),
                    _ => this.fail("the extension gave no answer".into(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts to show a thing in space, as the one before if it is the same file.
    fn show_solid(&mut self, solid: Solid) {
        let step = self.turned.step.unwrap_or(solid.first);
        self.turned.step = Some(step.min(solid.steps.max(1) - 1));
        let fits = self.turned.chosen.len() == solid.choices.len()
            && self.turned.chosen.iter().zip(&solid.choices).all(|(o, choice)| *o < choice.options.len());
        if !fits {
            self.turned.chosen = solid.choices.iter().map(|choice| choice.first).collect();
        }
        self.space = Some(Space {
            about: solid,
            drawn: None,
            is_moving: false,
            seen: Seen::default(),
            unfolded: None,
            is_running: false,
            bar: Bounds::default(),
            is_sliding: false,
        });
    }

    pub fn choose(&mut self, choice: usize, option: usize, cx: &mut Context<Self>) {
        if let (Some(space), Some(chosen)) = (&mut self.space, self.turned.chosen.get_mut(choice)) {
            *chosen = option.min(space.about.choices[choice].options.len() - 1);
            space.unfolded = None;
            cx.notify();
        }
    }

    /// Moves the slider to a place from 0 to 1.
    pub fn slide(&mut self, to: f32, cx: &mut Context<Self>) {
        self.turned.slider = to.clamp(0., 1.);
        cx.notify();
    }

    fn slide_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(space) = &mut self.space else { return };
        space.is_moving = true;
        space.is_sliding = true;
        let part = f32::from(x - space.bar.left()) / f32::from(space.bar.size.width).max(1.);
        self.slide(part, cx);
    }

    /// Goes through the steps, from the first one if the last one is on screen.
    fn run_or_stop(&mut self, cx: &mut Context<Self>) {
        let is_last = self.step() + 1 == self.steps();
        let Some(space) = &mut self.space else { return };
        space.is_running = !space.is_running;
        if space.is_running {
            self.turned.step = Some(if is_last { 0 } else { self.step() + 1 });
        }
        cx.notify();
    }

    /// Waits a little, and then shows the step after this one.
    fn wait_for_next_step(&mut self, cx: &mut Context<Self>) {
        let step = self.step();
        let timer = cx.background_executor().timer(STEP_STAYS);
        self.clock = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                let is_last = step + 1 == this.steps();
                let Some(space) = this.space.as_mut().filter(|s| s.is_running) else { return };
                space.is_running = !is_last;
                if !is_last && this.step() == step {
                    this.go_to_step(step + 1, cx);
                }
                cx.notify();
            });
        }));
    }

    /// Whether a thing in space is on screen as it should be, and not as it was before.
    pub fn is_sharp(&self) -> bool {
        !self.drawing && self.space.as_ref().is_some_and(|s| !s.is_moving && s.drawn.is_some())
    }

    fn go_to_step(&mut self, step: usize, cx: &mut Context<Self>) {
        self.turned.step = Some(step.min(self.steps() - 1));
        cx.notify();
    }

    fn turn_by(&mut self, right: f32, down: f32, cx: &mut Context<Self>) {
        self.turned.turn = turned(self.turned.turn, right, down);
        cx.notify();
    }

    /// The mouse turns a thing in space, as if it touched its front, or moves it.
    fn drag_solid(&mut self, by: Point<Pixels>, moves: bool, cx: &mut Context<Self>) {
        let (Some(space), Some((bounds, _))) = (&mut self.space, self.view) else { return };
        space.is_moving = true;
        let side = f32::from(bounds.size.width.min(bounds.size.height)).max(1.);
        let (x, y) = (f32::from(by.x) / side, f32::from(by.y) / side);
        if moves {
            self.turned.shift[0] += x;
            self.turned.shift[1] += y;
            return cx.notify();
        }
        let half = std::f32::consts::PI;
        self.turn_by(x * half, y * half, cx);
    }

    /// A thing in space fills the view, and is drawn anew whenever something about it changes.
    fn lay_out_solid(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Sheet> {
        self.view = Some((bounds, self.zoom));
        let device = window.scale_factor() as f64;
        let Some(space) = &self.space else { return vec![] };
        let width = f32::from(bounds.size.width) as f64 * device;
        let height = f32::from(bounds.size.height) as f64 * device;
        let most = if space.is_moving { MOST_MOVING_PIXELS } else { MOST_PIXELS };
        let shrink = (LONGEST_SIDE / width.max(height)).min((most / (width * height)).sqrt()).min(1.);
        let pixels = |size: f64| (size * shrink).round().max(1.) as u32;
        let look = Look {
            step: self.step(),
            width: pixels(width),
            height: pixels(height),
            turn: self.turned.turn,
            zoom: self.zoom as f32,
            shift: self.turned.shift,
            rough: space.is_moving,
            chosen: self.turned.chosen.clone(),
            slider: self.turned.slider,
        };
        let is_missing = space.drawn.as_ref() != Some(&look) || !self.pictures.contains_key(&0);
        if is_missing && !self.drawing && !self.broken.contains_key(&0) {
            self.look(look, cx);
        }
        let sheet = Sheet {
            bounds,
            image: self.pictures.get(&0).map(|p| p.image.clone()),
            marks: vec![],
            message: self.broken.get(&0).cloned(),
            is_paper: false,
        };
        vec![sheet]
    }

    fn look(&mut self, look: Look, cx: &mut Context<Self>) {
        self.drawing = true;
        self.space.iter_mut().for_each(|space| space.drawn = Some(look.clone()));
        let opening = self.opening;
        let size = (look.width, look.height);
        let answer = self.ask_with_files(Ask::Look(look), cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.opening != opening {
                    return;
                }
                this.drawing = false;
                match answer {
                    Some(Answer::Seen { width, height, seen, pixels }) if width <= 8192 && height <= 8192 => {
                        this.replace_picture(0, (width, height), size, pixels);
                        this.space.iter_mut().for_each(|space| space.seen = seen.clone());
                    }
                    Some(Answer::Failed { reason }) if this.has_lost_process() => this.fail(reason, cx),
                    Some(Answer::Failed { reason }) => drop(this.broken.insert(0, reason)),
                    _ => drop(this.broken.insert(0, "the extension gave no picture".into())),
                }
                // Drawn well once it rests, unless the mouse still holds it.
                if let Some(space) = &mut this.space {
                    space.is_moving = this.pan.is_some() || space.is_sliding;
                    if space.is_running {
                        this.wait_for_next_step(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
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

    /// What is below a thing in space: its steps, how to show it, and what its colors mean.
    fn render_legend(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let space = self.space.as_ref()?;
        let seen = &space.seen;
        let button = |id: SharedString, label: String| {
            let button = div().id(id).flex_none().px_2().py_1().rounded_sm().cursor_pointer();
            button.hover(|d| d.bg(theme::hover())).child(label)
        };
        let steps = (self.steps() > 1).then(|| {
            let is_running = space.is_running;
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(button("back".into(), "Back".into()).on_click(
                    cx.listener(|this, _, _, cx| this.go_to_step(this.step().saturating_sub(1), cx)),
                ))
                .child(
                    button("run".into(), if is_running { "Stop" } else { "Play" }.into())
                        .on_click(cx.listener(|this, _, _, cx| this.run_or_stop(cx))),
                )
                .child(
                    button("next".into(), "Next".into())
                        .on_click(cx.listener(|this, _, _, cx| this.go_to_step(this.step() + 1, cx))),
                )
                .child(format!("{} of {}", self.step() + 1, self.steps()))
        });
        let choices = space.about.choices.iter().zip(&self.turned.chosen).enumerate();
        let choices =
            choices.filter(|(_, (choice, _))| choice.options.len() > 1).map(|(at, (choice, now))| {
                let options = (space.unfolded == Some(at)).then(|| {
                    let options = choice.options.iter().enumerate().map(|(option, label)| {
                        button(format!("option-{at}-{option}").into(), label.clone())
                            .whitespace_nowrap()
                            .when(option == *now, |d| d.bg(theme::selection()))
                            .on_click(cx.listener(move |this, _, _, cx| this.choose(at, option, cx)))
                    });
                    div()
                        .id("options")
                        .occlude()
                        .absolute()
                        .bottom(relative(1.))
                        .left_0()
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .p_1()
                        .rounded_md()
                        .border_1()
                        .border_color(theme::border())
                        .bg(theme::background())
                        .shadow_lg()
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.space.iter_mut().for_each(|space| space.unfolded = None);
                            cx.notify();
                        }))
                        .children(options)
                });
                let label = div().text_color(theme::muted()).child(format!("{}:", choice.name));
                let current = choice.options.get(*now).cloned().unwrap_or_default();
                let current = button(format!("choice-{at}").into(), format!("{current} ▾"));
                let current = current.bg(theme::input()).on_click(cx.listener(move |this, _, _, cx| {
                    this.space.iter_mut().for_each(|space| space.unfolded = Some(at));
                    cx.notify();
                }));
                let current = div().relative().child(current).children(options.map(gpui::deferred));
                div().flex_none().flex().items_center().gap_1().child(label).child(current)
            });
        let slider = seen.slider.clone().map(|label| {
            let view = cx.entity();
            let measure = canvas(
                move |bounds, _, cx| {
                    view.update(cx, |view, _| view.space.iter_mut().for_each(|space| space.bar = bounds));
                },
                |_, _, _, _| {},
            );
            let full = div().h_full().rounded_sm().bg(theme::button()).w(relative(self.turned.slider));
            let line = div().relative().w_full().h(px(6.)).rounded_sm().bg(theme::border());
            let bar = div().id("slider").w(px(160.)).h(theme::scaled(24.)).flex().items_center();
            let bar = bar.cursor_pointer().child(line.child(full).child(measure.absolute().size_full()));
            let bar = bar.on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.slide_to(event.position.x, cx);
                    cx.stop_propagation();
                }),
            );
            div().flex_none().flex().items_center().gap_2().child(bar).child(label)
        });
        let colors = seen.legend.iter().map(|(name, [red, green, blue])| {
            let color = rgb(u32::from_be_bytes([0, *red, *green, *blue]));
            let dot = div().size(px(12.)).rounded_full().bg(color).border_1().border_color(theme::border());
            div().flex_none().flex().items_center().gap_1().child(dot).child(name.clone())
        });
        let scale = seen.scale.as_ref().map(|scale| {
            let part = |[red, green, blue]: &[u8; 3]| {
                div().flex_1().h_full().bg(rgb(u32::from_be_bytes([0, *red, *green, *blue])))
            };
            let bar = div().w(px(160.)).h(px(12.)).flex().children(scale.colors.iter().take(256).map(part));
            let row = div().flex_none().flex().items_center().gap_2();
            row.child(scale.name.clone()).child(short(scale.low)).child(bar).child(short(scale.high))
        });
        let row = || div().flex().flex_wrap().items_center().gap_x_4().gap_y_1();
        let has_controls = self.steps() > 1
            || seen.slider.is_some()
            || space.about.choices.iter().any(|choice| choice.options.len() > 1);
        let note = (!seen.note.is_empty()).then(|| div().text_color(theme::muted()).child(seen.note.clone()));
        let controls = has_controls.then(|| row().children(steps).children(choices).children(slider));
        let bar = div().flex_none().flex().flex_col().gap_1().px_3().py_1().border_t_1();
        let bar = bar.border_color(theme::border()).occlude().cursor_default().children(controls);
        Some(bar.child(row().children(scale).children(colors).children(note)))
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

/// A number that fits below a scale.
fn short(value: f32) -> String {
    match value.abs() {
        size if size != 0. && !(1e-3..1e5).contains(&size) => format!("{value:.3e}"),
        size if size >= 100. => format!("{value:.1}"),
        _ => format!("{value:.4}").trim_end_matches('0').trim_end_matches('.').to_owned(),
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
        if let Some((form, _)) = &self.form {
            return root.child(form.clone()).into_any_element();
        }
        if let Some(notebook) = &self.notebook {
            let view = cx.entity();
            // Before the list scrolls.
            let wheel = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        let is_here = phase == DispatchPhase::Capture && bounds.contains(&event.position);
                        if is_here && event.modifiers.secondary(cx) {
                            let by = f32::from(event.delta.pixel_delta(px(40.)).y) as f64;
                            view.update(cx, |this, cx| this.zoom_by((by / 600.).exp(), cx));
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    });
                },
            );
            let root = root.relative();
            // For cells that came or went. While one is typed in, it undoes that itself.
            let root = root.on_action(cx.listener(|this, _: &Undo, _, cx| {
                this.text.update(cx, |text, cx| text.update(cx, editor::Editor::undo));
            }));
            let root = root.on_action(cx.listener(|this, _: &Redo, _, cx| {
                this.text.update(cx, |text, cx| text.update(cx, editor::Editor::redo));
            }));
            let root = root.child(notebook.clone()).child(wheel.absolute().size_full());
            return root.into_any_element();
        }
        let view = cx.entity();
        let line = 40. / LARGEST_FIT;
        let controls = self.render_controls(cx);
        let is_video = controls.is_some();
        let is_solid = self.space.is_some();
        let legend = self.render_legend(cx);
        let sideways = move |this: &mut Self, by: f64, cx: &mut Context<Self>| match is_video {
            true => this.jump(if by < 0. { -JUMP } else { JUMP }, cx),
            false if is_solid => this.turn_by(TURN.copysign(by as f32), 0., cx),
            false => this.move_by(by, 0., cx),
        };
        let upwards = move |this: &mut Self, by: f64, cx: &mut Context<Self>| match is_solid {
            true => this.turn_by(0., TURN.copysign(by as f32), cx),
            false => this.move_by(0., by, cx),
        };
        let by_page = move |this: &mut Self, by: f64, cx: &mut Context<Self>| match is_solid {
            true if by < 0. => this.go_to_step(this.step().saturating_sub(1), cx),
            true => this.go_to_step(this.step() + 1, cx),
            false => this.move_by(0., by * this.visible_height() * 0.9, cx),
        };
        let to_end = move |this: &mut Self, by: f64, cx: &mut Context<Self>| match is_solid {
            true => this.go_to_step(if by < 0. { 0 } else { usize::MAX }, cx),
            false => this.move_by(0., by * this.height, cx),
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
            .on_action(cx.listener(move |this, _: &Up, _, cx| upwards(this, -line, cx)))
            .on_action(cx.listener(move |this, _: &Down, _, cx| upwards(this, line, cx)))
            .on_action(cx.listener(move |this, _: &Left, _, cx| sideways(this, -line, cx)))
            .on_action(cx.listener(move |this, _: &Right, _, cx| sideways(this, line, cx)))
            .on_action(cx.listener(move |this, _: &PageUp, _, cx| by_page(this, -1., cx)))
            .on_action(cx.listener(move |this, _: &PageDown, _, cx| by_page(this, 1., cx)))
            .on_action(cx.listener(move |this, _: &DocumentStart, _, cx| to_end(this, -1., cx)))
            .on_action(cx.listener(move |this, _: &DocumentEnd, _, cx| to_end(this, 1., cx)))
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
                cx.listener(|this, _, _, cx| {
                    this.pan = None;
                    if let Some(space) = &mut this.space {
                        space.is_moving = false;
                        space.is_sliding = false;
                        cx.notify();
                    }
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
            .children(legend)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_adds_up() {
        let mut turn = STRAIGHT;
        (0..90).for_each(|_| turn = turned(turn, std::f32::consts::PI / 180., 0.));
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!(turn.iter().zip([0., half, 0., half]).all(|(a, b)| (a - b).abs() < 1e-4), "{turn:?}");
        // Then down: what points at the user now is the left side.
        let turn = turned(turn, 0., std::f32::consts::FRAC_PI_2);
        assert!(turn.iter().zip([0.5, 0.5, 0.5, 0.5]).all(|(a, b)| (a - b).abs() < 1e-4), "{turn:?}");
    }

    #[test]
    fn only_files_beside_the_shown_one_can_be_needed() {
        assert!(leads_inside("a.vtu") && leads_inside("a/b c.vtu"));
        for path in ["", "/etc/passwd", "../a", "a/../../b", "C:\\a", "a\\..\\b"] {
            assert!(!leads_inside(path), "{path}");
        }
    }

    #[test]
    fn numbers_below_a_scale_are_short() {
        let texts = [0., 1., -0.25, 1234.56, 2.1e11, 0.0001].map(short);
        assert_eq!(texts, ["0", "1", "-0.25", "1234.6", "2.100e11", "1.000e-4"]);
    }
}
