//! Runs the program: it draws when the editor asks, and only does its work when nobody looks.

use std::{
    io,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use egui::{
    ColorImage, CursorIcon, FullOutput, OutputCommand, RawInput, ScreenshotCallback, Theme, ViewportCommand,
};
use egui_wgpu::{RenderState, RendererOptions, WgpuSetup, wgpu};
use extension::program::{Drive, Driven};

use crate::{
    App, AppCreator, CreationContext, Error, Frame, NativeOptions, Result,
    audience::{Audience, Call},
    canvas::{self, Canvas},
    input::Hands,
};

/// The bounds of how long the editor waits until it asks again.
const SOONEST: Duration = Duration::from_millis(8);
const LATEST: Duration = Duration::from_millis(400);
/// After this time without a question, nobody looks. The program still gets a frame now and then, because it saves in
/// them what it can recover.
const UNSEEN: Duration = Duration::from_secs(1);
const NOW_AND_THEN: Duration = Duration::from_secs(5);
/// Nobody sees more than this many, so results only need to arrive at some time.
const UNSEEN_FRAME: Duration = Duration::from_millis(100);
/// AtomForge saves for recovery once a minute. With unsaved changes, it goes on that long after the editor left.
const LAST_SAVE: Duration = Duration::from_secs(62);
/// The size while nobody says one.
const ALONE: [u32; 2] = [1600, 1000];

struct Stage<'a> {
    app: Box<dyn 'a + App>,
    frame: Frame,
    ctx: egui::Context,
    canvas: Canvas,
    hands: Hands,
    raw: RawInput,
    size: [u32; 2],
    scale: f32,
    /// That of the editor, which stands for the one of the system.
    theme: Option<Theme>,
    start: Instant,
    /// When the program wants its next frame, which other threads may say too.
    next: Arc<Mutex<Option<Instant>>>,
    title: String,
    has_ended: bool,
    /// What the editor has to know after the next frame.
    news: Driven,
    screenshots: Vec<ScreenshotCallback>,
    /// The last picture that the editor got.
    before: Vec<u8>,
    /// Whether that is older than the last frame.
    is_stale: bool,
}

/// Runs a program until it ends. The name is that of the window.
pub fn run_native(_name: &str, options: NativeOptions, create: AppCreator<'_>) -> Result {
    let (sender, calls) = mpsc::channel();
    let audience = Audience::new(sender.clone()).transpose().map_err(Error::Io)?;
    let instance = match &options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(new) => wgpu::Instance::new(new.clone().instance_descriptor),
        WgpuSetup::Existing(there) => there.instance.clone(),
    };
    let state = RenderState::create(&options.wgpu_options, &instance, None, RendererOptions::default());
    let state = pollster::block_on(state).map_err(Error::Wgpu)?;

    let ctx = egui::Context::default();
    let next = Arc::new(Mutex::new(Some(Instant::now())));
    let wanted = next.clone();
    ctx.set_request_repaint_callback(move |info| {
        want(&wanted, info.delay);
        let _ = sender.send(Call::Again);
    });
    let about = CreationContext {
        egui_ctx: ctx.clone(),
        wgpu_render_state: Some(state.clone()),
        _life: std::marker::PhantomData,
    };
    let app = create(&about).map_err(Error::AppCreation)?;
    let mut stage = Stage {
        app,
        ctx,
        canvas: Canvas::new(&state, ALONE),
        frame: Frame { state },
        hands: Hands::new(audience.is_none()),
        raw: RawInput::default(),
        size: ALONE,
        scale: 1.,
        theme: None,
        start: Instant::now(),
        next,
        title: String::new(),
        has_ended: false,
        news: Driven::default(),
        screenshots: vec![],
        before: vec![],
        is_stale: true,
    };
    match audience {
        Some(audience) => stage.perform(audience, &calls),
        None => stage.rehearse(&calls),
    }
    stage.app.on_exit();
    Ok(())
}

fn want(next: &Mutex<Option<Instant>>, delay: Duration) {
    // A very long time means never.
    let Some(at) = Instant::now().checked_add(delay).filter(|_| delay < Duration::from_secs(86_400)) else {
        return;
    };
    let mut next = next.lock().unwrap_or_else(|broken| broken.into_inner());
    *next = Some(next.map_or(at, |before| before.min(at)));
}

impl Stage<'_> {
    /// How long the program can wait for its next frame, if it wants one.
    fn rest(&self) -> Option<Duration> {
        let next = *self.next.lock().unwrap_or_else(|broken| broken.into_inner());
        next.map(|next| next.saturating_duration_since(Instant::now()))
    }

    /// Plays for the editor, until one of the two ends it.
    fn perform(&mut self, mut audience: Audience, calls: &Receiver<Call>) {
        let mut asked = Instant::now();
        let mut left: Option<Instant> = None;
        let mut drawn = Instant::now();
        while !self.has_ended {
            // While the editor asks, it says when to draw.
            let unseen = asked + UNSEEN;
            let wanted = self.rest().map_or(drawn + NOW_AND_THEN, |rest| Instant::now() + rest);
            let at = wanted.max(unseen).max(drawn + UNSEEN_FRAME).min(unseen.max(drawn) + NOW_AND_THEN);
            match calls.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(Call::Drive(drive)) => {
                    asked = Instant::now();
                    if self.answer(drive, &mut audience).is_err() {
                        self.has_ended = !self.is_unsaved();
                    }
                    drawn = Instant::now();
                }
                Ok(Call::Again) => {}
                Ok(Call::Left) => {
                    left = Some(Instant::now());
                    self.has_ended = !self.is_unsaved();
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.play(false);
                    drawn = Instant::now();
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.has_ended |= left.is_some_and(|left| left.elapsed() > LAST_SAVE);
        }
    }

    /// Runs without the editor, as fast as the program wants.
    fn rehearse(&mut self, calls: &Receiver<Call>) {
        while !self.has_ended {
            self.play(true);
            if let Some(rest) =
                self.rest().map(|rest| rest.min(LATEST)).or(Some(LATEST)).filter(|r| !r.is_zero())
            {
                let _ = calls.recv_timeout(rest);
            }
            // They only say that there is something to do.
            calls.try_iter().for_each(drop);
        }
    }

    fn is_unsaved(&self) -> bool {
        self.title.ends_with(" *")
    }

    fn answer(&mut self, drive: Drive, audience: &mut Audience) -> io::Result<()> {
        let Drive { width, height, scale, again, dark, events, .. } = drive;
        let size = [width, height].map(|side| side.clamp(1, 8192));
        let scale = if scale.is_finite() { scale.clamp(0.5, 8.) } else { 1. };
        let is_resized = size != self.size || scale != self.scale;
        if is_resized {
            self.resize(size, scale);
        }
        let theme = dark.map(|dark| if dark { Theme::Dark } else { Theme::Light });
        let is_new = is_resized || std::mem::replace(&mut self.theme, theme) != theme;
        let is_due = self.rest().is_some_and(|rest| rest.is_zero());
        let has_events = !events.is_empty();
        let pixels_per_point = self.scale * self.ctx.zoom_factor();
        for input in events {
            if self.hands.needs_frame(&input, &self.raw) {
                self.play(false);
            }
            self.hands.take(input, pixels_per_point, &mut self.raw);
        }
        let mut pixels = vec![];
        if is_new || is_due || again || has_events || self.is_stale {
            let drawn = self.play(true).unwrap_or_default();
            if again || drawn != self.before {
                pixels.clone_from(&drawn);
                pixels.chunks_exact_mut(4).for_each(|pixel| pixel.swap(0, 2));
            }
            self.before = drawn;
        }
        let wait = self.rest().unwrap_or(LATEST).clamp(SOONEST, LATEST).as_millis() as u32;
        let [width, height] = if pixels.is_empty() { [0; 2] } else { self.size };
        let driven = Driven {
            width,
            height,
            wait,
            unsaved: self.is_unsaved(),
            ended: self.has_ended,
            cursor: self.news.cursor.clone(),
            ..std::mem::take(&mut self.news)
        };
        self.news.cursor.clone_from(&driven.cursor);
        audience.answer(&driven, &pixels)
    }

    fn resize(&mut self, size: [u32; 2], scale: f32) {
        self.canvas = Canvas::new(&self.frame.state, size);
        self.size = size;
        self.scale = scale;
    }

    /// Runs one frame, and draws it if somebody sees it.
    fn play(&mut self, is_seen: bool) -> Option<Vec<u8>> {
        *self.next.lock().unwrap_or_else(|broken| broken.into_inner()) = None;
        let points = self.scale * self.ctx.zoom_factor();
        let [width, height] = self.size.map(|side| side as f32 / points);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
        let raw = &mut self.raw;
        raw.time = Some(self.start.elapsed().as_secs_f64());
        raw.screen_rect = Some(screen);
        raw.max_texture_side = Some(self.frame.state.device.limits().max_texture_dimension_2d as usize);
        raw.focused = self.hands.is_focused;
        raw.system_theme = self.theme;
        let window = raw.viewports.entry(raw.viewport_id).or_default();
        window.native_pixels_per_point = Some(self.scale);
        window.inner_rect = Some(screen);
        window.maximized = Some(true);
        window.focused = Some(self.hands.is_focused);
        let raw = raw.take();

        let (app, frame) = (&mut self.app, &mut self.frame);
        let output = self.ctx.run_ui(raw, |ui| {
            app.logic(&ui.ctx().clone(), frame);
            app.ui(ui, frame);
        });
        let FullOutput { platform_output, textures_delta, shapes, pixels_per_point, viewport_output } =
            output;
        self.news.cursor = cursor(platform_output.cursor_icon).into();
        for command in platform_output.commands {
            match command {
                OutputCommand::CopyText(text) => self.news.copied = Some(text),
                OutputCommand::OpenUrl(open) => self.news.shown.push(open.url),
                _ => {}
            }
        }
        for (_, window) in viewport_output {
            want(&self.next, window.repaint_delay);
            window.commands.into_iter().for_each(|command| self.obey(command));
        }

        let state = &self.frame.state;
        canvas::load(state, &textures_delta);
        let mut pixels = None;
        self.is_stale = !is_seen;
        if is_seen {
            let shapes = self.ctx.tessellate(shapes, pixels_per_point);
            pixels = self.canvas.draw(state, &shapes, pixels_per_point);
        }
        canvas::free(state, &textures_delta);
        if let Some(pixels) = pixels.as_ref().filter(|_| !self.screenshots.is_empty()) {
            let size = self.canvas_size();
            let image = Arc::new(ColorImage::from_rgba_premultiplied(size, pixels));
            self.screenshots.drain(..).for_each(|wanted| wanted.complete(image.clone()));
        }
        pixels
    }

    fn canvas_size(&self) -> [usize; 2] {
        self.size.map(|side| side as usize)
    }

    fn obey(&mut self, command: ViewportCommand) {
        match command {
            ViewportCommand::Title(title) => self.title = title,
            ViewportCommand::Close => self.has_ended = true,
            ViewportCommand::Screenshot(callback) => {
                self.screenshots.push(callback);
                want(&self.next, Duration::ZERO);
            }
            // The rest is about a window.
            _ => {}
        }
    }
}

fn cursor(icon: CursorIcon) -> &'static str {
    use CursorIcon::*;
    match icon {
        Text | VerticalText => "text",
        PointingHand | Grab | Grabbing => "hand",
        Crosshair | Cell => "cross",
        ResizeHorizontal | ResizeEast | ResizeWest | ResizeColumn => "sideways",
        ResizeVertical | ResizeNorth | ResizeSouth | ResizeRow => "upwards",
        _ => "arrow",
    }
}
