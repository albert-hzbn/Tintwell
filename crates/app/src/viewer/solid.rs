//! Things in space: turning, choosing, steps, and the legend.

use std::time::Duration;

use extension::{Answer, Ask, Look, Seen, Solid};
use gpui::{
    Bounds, Context, IntoElement, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Window, canvas,
    div, prelude::*, px, relative, rgb,
};

use super::{
    Viewer,
    pages::{LONGEST_SIDE, MOST_PIXELS, Sheet},
};
use crate::theme;

/// Things in space have even less time while they move.
const MOST_MOVING_PIXELS: f64 = 1_000_000.;

/// How long each step stays at least while they follow each other.
const STEP_STAYS: Duration = Duration::from_millis(100);

/// How far the arrow keys turn a thing in space, in radians.
pub(super) const TURN: f32 = std::f32::consts::PI / 12.;

/// A thing in space, and how the user looks at it.
pub(super) struct Space {
    about: Solid,
    /// What is on screen, or was asked for last.
    drawn: Option<Look>,
    /// Whether it has moved since it was drawn well.
    pub(super) is_moving: bool,
    /// What the extension said about the picture.
    pub(super) seen: Seen,
    /// The choice whose options are shown.
    unfolded: Option<usize>,
    /// Whether one step follows the other by itself.
    is_running: bool,
    /// Where the bar of the slider is, and whether the mouse holds it.
    bar: Bounds<Pixels>,
    pub(super) is_sliding: bool,
}

/// From where the user looks at a thing in space. This stays when the file is read again.
pub(super) struct Turned {
    /// A quaternion: x, y, z and w.
    pub(super) turn: [f32; 4],
    /// To the right and down, in parts of the shorter side.
    pub(super) shift: [f32; 2],
    /// None until the extension said where to begin.
    pub(super) step: Option<usize>,
    pub(super) chosen: Vec<usize>,
    pub(super) slider: f32,
}

pub(super) const STRAIGHT: [f32; 4] = [0., 0., 0., 1.];

/// The turn `first`, and then one to the right and one down on the screen, in radians.
pub(super) fn turned(first: [f32; 4], right: f32, down: f32) -> [f32; 4] {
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

impl Viewer {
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

    /// Starts to show a thing in space, as the one before if it is the same file.
    pub(super) fn show_solid(&mut self, solid: Solid) {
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

    pub(super) fn slide_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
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

    pub(super) fn go_to_step(&mut self, step: usize, cx: &mut Context<Self>) {
        self.turned.step = Some(step.min(self.steps() - 1));
        cx.notify();
    }

    pub(super) fn turn_by(&mut self, right: f32, down: f32, cx: &mut Context<Self>) {
        self.turned.turn = turned(self.turned.turn, right, down);
        cx.notify();
    }

    /// The mouse turns a thing in space, as if it touched its front, or moves it.
    pub(super) fn drag_solid(&mut self, by: Point<Pixels>, moves: bool, cx: &mut Context<Self>) {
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
    pub(super) fn lay_out_solid(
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

    pub(super) fn look(&mut self, look: Look, cx: &mut Context<Self>) {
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

    /// What is below a thing in space: its steps, how to show it, and what its colors mean.
    pub(super) fn render_legend(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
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
}

/// A number that fits below a scale.
fn short(value: f32) -> String {
    match value.abs() {
        size if size != 0. && !(1e-3..1e5).contains(&size) => format!("{value:.3e}"),
        size if size >= 100. => format!("{value:.1}"),
        _ => format!("{value:.4}").trim_end_matches('0').trim_end_matches('.').to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::leads_inside;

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
