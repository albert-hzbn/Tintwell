//! Moving pictures and videos.

use std::time::Duration;

use extension::{Answer, Ask, Video};
use gpui::{
    Bounds, Context, IntoElement, MouseButton, MouseDownEvent, Pixels, canvas, div, prelude::*, px, relative,
};

use super::Viewer;
use crate::theme;

/// Videos have less time for each picture.
pub(super) const MOST_VIDEO_PIXELS: f64 = 3_700_000.;

/// How far the arrow keys go in a video, in milliseconds.
pub(super) const JUMP: i64 = 5_000;

/// A video as it plays.
pub(super) struct Playing {
    pub(super) about: Video,
    /// The time in it, in milliseconds.
    pub(super) at: u32,
    pub(super) is_on: bool,
    pub(super) is_silent: bool,
    /// The place on the bar that the mouse holds, and the last one that the extension was told.
    pub(super) dragged: Option<(u32, u32)>,
    /// Where the bar for the time is.
    pub(super) bar: Bounds<Pixels>,
}

impl Viewer {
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

    pub(super) fn play_or_pause(&mut self, cx: &mut Context<Self>) {
        self.play(!self.is_playing(), cx);
    }

    pub(super) fn sound_on_or_off(&mut self, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        video.is_silent = !video.is_silent;
        let percent = if video.is_silent { 0 } else { 100 };
        self.tell(Ask::Volume { percent }, cx);
    }

    /// Goes on or back in a video.
    pub(super) fn jump(&mut self, by: i64, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        let to = (video.at as i64 + by).clamp(0, video.about.duration as i64) as u32;
        video.at = to;
        self.tell(Ask::Seek { to }, cx);
    }

    /// Goes to where the mouse is on the bar for the time.
    pub(super) fn drag_time(&mut self, x: Pixels, cx: &mut Context<Self>) {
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
    pub(super) fn watch(&mut self, size: (u32, u32), cx: &mut Context<Self>) {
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

    /// The next frame comes only if this one gets drawn, so a picture that nobody sees costs nothing.
    pub(super) fn wait_for_next_frame(&mut self, late: Duration, cx: &mut Context<Self>) {
        self.is_due = false;
        let Some(stays) = self.frames.get(self.frame).filter(|_| self.frames.len() > 1) else { return };
        let stays = Duration::from_millis((*stays).max(10) as u64).saturating_sub(late);
        self.wait(stays, cx);
    }

    /// The controls below a video.
    pub(super) fn render_controls(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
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
}
