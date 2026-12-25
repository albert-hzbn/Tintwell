//! Shows a file that is not text, page by page, with an extension that can draw it. Only pages on screen
//! and next to it are kept as pictures. A file can also be a single picture, which may move.
//!
//! The text of the pages goes into an `EditorView` that is never shown. So finding, copying and asking
//! a model work on it as on any text, and this view marks the results on the pages.

mod forms;
mod mouse;
mod pages;
mod playing;
mod program;
mod solid;
mod text;

use mouse::Drag;
use pages::{GAP, LARGEST_FIT, paint};
use playing::{JUMP, Playing};
use program::Program;
use solid::{STRAIGHT, Space, TURN, Turned};
use text::Texts;

use std::{collections::HashMap, ops::Range, path::PathBuf, sync::Arc, time::SystemTime};

use extension::{Answer, Ask, Page, Process, Video, form::Fill, notebook::Start};
use futures::channel::oneshot;
use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, MouseButton, MouseDownEvent, Pixels, Point, Render, RenderImage, ScrollEvent, Subscription,
    Task, Window, actions, canvas, div, prelude::*, px,
};

use crate::{
    editor_view::{
        Copy, DocumentEnd, DocumentStart, Down, EditorView, Left, PageDown, PageUp, Redo, Right, SelectAll,
        SingleCursor, Undo, Up,
    },
    form::FormView,
    notebook::NotebookView,
    picker::field,
    theme,
};

actions!(viewer, [EnterPassword, PlayOrPause, SoundOnOrOff]);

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
    /// A program has something that would be lost without saving, or not any more.
    Unsaved(bool),
    /// A program with controls of its own is there now.
    ProgramShown,
    /// The user has quit the program.
    Ended,
    /// A program wants to show this file or web page.
    ShowElsewhere(String),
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

struct Picture {
    image: Arc<RenderImage>,
    /// The size that was asked for.
    size: (u32, u32),
}

/// Gets a file from where the shown one was copied from, and puts it beside the copy. The name is a path
/// from there. This may take long.
pub type Fetch = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Where a copy of a file comes from.
#[derive(Clone)]
pub struct Far {
    /// What is in the same folder there.
    pub names: Vec<String>,
    /// For a program with dialogs of its own, whole paths of the copy get what they stand for.
    pub fetch: Fetch,
    /// The folder here that stands for the whole host.
    pub top: Option<PathBuf>,
}

/// Whether a path leads from a folder to something in it.
fn leads_inside(path: &str) -> bool {
    let mut parts = std::path::Path::new(path).components().peekable();
    parts.peek().is_some()
        && !path.contains(['\\', ':'])
        && parts.all(|part| matches!(part, std::path::Component::Normal(_)))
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
    program: Option<Program>,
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
    far: Option<Far>,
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
            program: None,
            form: None,
            was_filled: false,
            notebook: None,
            known: (None, 0),
            about: String::new(),
            waiting: vec![],
            turned: Turned { turn: STRAIGHT, shift: [0.; 2], step: None, chosen: vec![], slider: 0.5 },
            far: None,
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
        let (beside, top) = self.far.clone().map(|far| (far.names, far.top)).unzip();
        let ask =
            Ask::Open { path: self.path.clone(), password: password.clone(), beside, top: top.flatten() };
        let answer = self.ask_with_files(ask, cx);
        let opening = self.opening;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.opening != opening {
                    return;
                }
                match answer {
                    Some(Answer::Opened {
                        pages,
                        picture,
                        frames,
                        video,
                        solid,
                        form,
                        notebook,
                        program,
                    }) => {
                        this.show(pages, picture, frames, video);
                        this.show_form(form, window, cx);
                        this.show_notebook(notebook, window, cx);
                        this.space = None;
                        solid.into_iter().for_each(|solid| this.show_solid(solid));
                        if program {
                            this.show_program(cx);
                        }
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
        if self.program.take().is_some_and(|program| program.is_unsaved()) {
            cx.emit(ViewerEvent::Unsaved(false));
        }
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
        // A program has its own state, which would be lost, and often writes the file itself.
        !self.is_program() && now.is_some() && now != self.changed
    }

    /// For a copy from another computer.
    pub fn set_far(&mut self, far: Far) {
        self.far = Some(far);
    }

    /// Asks again when the extension got the files that it needs.
    fn ask_with_files(&self, ask: Ask, cx: &mut Context<Self>) -> Task<Option<Answer>> {
        let Some((process, document)) = self.process.clone() else { return Task::ready(None) };
        let fetch = self.far.as_ref().map(|far| far.fetch.clone());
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
        self.rest_program();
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

    /// Whether there are pages with text, which can be searched and copied.
    pub fn has_pages(&self) -> bool {
        self.is_shown() && !self.is_picture && !self.is_program()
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
        if self.form.is_some() || self.is_program() {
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

    /// The pages that are kept as pictures.
    pub fn pictures(&self) -> usize {
        self.pictures.len()
    }

    /// The process that shows the file.
    pub fn process_id(&self) -> Option<u32> {
        self.process.as_ref().and_then(|(p, _)| p.id())
    }

    fn has_lost_process(&self) -> bool {
        self.process.as_ref().is_some_and(|(process, _)| process.has_ended())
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

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().overflow_hidden().bg(theme::panel()).text_color(theme::text());
        if let Some(problem) = self.problem() {
            let focused = matches!(self.state, State::Closed | State::Failed(_));
            let root = root.when(focused, |root| root.track_focus(&self.focus));
            return root.child(self.render_message(problem, cx)).into_any_element();
        }
        if self.is_program() {
            return root.child(self.render_program(cx)).into_any_element();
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
