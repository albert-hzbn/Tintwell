//! Small pictures for the tasks, which are simple enough to be known at a glance.

use std::f32::consts::TAU;

use extension::form::{Drawing, Ink};

use super::SECOND;
use crate::task::Task;

/// How wide the lines are, since little of them is left when the picture is small.
const WIDTH: f32 = 3.;

pub fn icon(task: Task) -> Drawing {
    let mut icon = Drawing::default();
    match task {
        Task::Relax => {
            // Two atoms on their way to the one in the middle.
            for side in [-1., 1.] {
                icon.dot([50. + side * 36., 28.], 9., Ink::Accent);
                icon.arrow([50. + side * 26., 28.], [50. + side * 13., 28.], Ink::Faint, WIDTH);
            }
            icon.dot([50., 28.], 9., SECOND);
        }
        Task::Cell => {
            let (left, right, top, bottom) = (32., 68., 15., 41.);
            let corners = [[left, top], [right, top], [right, bottom], [left, bottom], [left, top]];
            icon.line(corners.to_vec(), Ink::Text, WIDTH);
            for (x, side) in [(left, -1.), (right, 1.)] {
                icon.arrow([x + side * 5., 28.], [x + side * 20., 28.], Ink::Faint, WIDTH);
            }
            icon.dot([43., 28.], 6., Ink::Accent).dot([57., 28.], 6., SECOND);
        }
        Task::Energy => {
            for radius in [12., 18., 25.] {
                let around = (0..32).map(|i| i as f32 / 32. * TAU);
                let circle = around.map(|a| [50. + radius * a.cos(), 28. + radius * a.sin()]);
                icon.area(circle.collect(), Ink::Accent, 0.22);
            }
            icon.dot([50., 28.], 7., SECOND);
        }
        Task::Dos => {
            let height = |x: f32| {
                let peak = |at: f32, width: f32, size: f32| size * (-((x - at) / width).powi(2)).exp();
                48. - peak(28., 9., 34.) - peak(44., 6., 20.) - peak(76., 9., 26.)
            };
            let curve: Vec<_> = (0..=40).map(|i| 10. + 2. * i as f32).map(|x| [x, height(x)]).collect();
            let mut below = curve.clone();
            below.extend([[90., 48.], [10., 48.]]);
            icon.area(below, Ink::Accent, 0.35).line(curve, Ink::Accent, WIDTH);
        }
        Task::Bands => {
            for (middle, size, ink) in [(14., 7., SECOND), (42., -7., Ink::Accent)] {
                let curve = (0..=40).map(|i| i as f32 / 40.);
                let curve = curve.map(|x| [10. + 80. * x, middle + size * (x * TAU).cos()]);
                icon.line(curve.collect(), ink, WIDTH);
            }
        }
        Task::Vibrations => {
            // Two atoms with a spring between them.
            let spring = (0..=8).map(|i| [30. + 5. * i as f32, if i % 2 == 0 { 22. } else { 34. }]);
            let (start, end) = ([[24., 28.]], [[76., 28.]]);
            icon.line(start.into_iter().chain(spring).chain(end).collect(), Ink::Faint, WIDTH);
            icon.dot([18., 28.], 9., Ink::Accent).dot([82., 28.], 9., SECOND);
        }
        Task::Optics => {
            // Light that falls on a crystal.
            let wave = (0..=40).map(|i| i as f32 / 40.);
            let wave = wave.map(|x| [8. + 44. * x, 28. + 8. * (x * TAU * 2.).sin()]);
            icon.line(wave.collect(), SECOND, WIDTH);
            let corners = vec![[62., 12.], [88., 12.], [88., 44.], [62., 44.]];
            icon.area(corners, Ink::Accent, 0.7);
        }
        Task::Heat => {
            for (start, end, ink) in [
                ([12., 44.], [34., 18.], Ink::Accent),
                ([44., 12.], [56., 40.], SECOND),
                ([90., 46.], [78., 16.], Ink::Accent),
            ] {
                icon.line(vec![start, end], Ink::Faint, WIDTH).dot(end, 9., ink);
            }
        }
    }
    icon
}
