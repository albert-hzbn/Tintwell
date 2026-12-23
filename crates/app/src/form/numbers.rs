//! Values and their places on sliders.

use extension::form::Range;

/// A number as people write it.
pub(super) fn written(value: f64) -> String {
    let size = value.abs();
    if value == 0. {
        "0".into()
    } else if size < 0.001 {
        // The same as `1E-06` in many inputs.
        let power = size.log10().floor() as i32;
        let first = value / 10f64.powi(power);
        format!("{}E-{:02}", (first * 100.).round() / 100., -power)
    } else {
        format!("{}", (value * 1e6).round() / 1e6)
    }
}

/// Where a value is on the slider, from 0 to 1.
pub(super) fn place(range: &Range, value: f64) -> f32 {
    let at = |v: f64| if range.is_power { v.max(1e-300).log10() } else { v };
    (((at(value) - at(range.from)) / (at(range.to) - at(range.from))) as f32).clamp(0., 1.)
}

/// The value at a place on the slider, at one of its steps.
pub(super) fn value_at(range: &Range, part: f32) -> f64 {
    let part = part.clamp(0., 1.) as f64;
    if range.is_power {
        let (from, to) = (range.from.log10(), range.to.log10());
        let at = from + (to - from) * part;
        10f64.powf((at / range.step).round() * range.step)
    } else {
        let at = range.from + (range.to - range.from) * part;
        let steps = ((at - range.from) / range.step).round();
        let (low, high) = (range.from.min(range.to), range.from.max(range.to));
        (range.from + steps * range.step).clamp(low, high)
    }
}

pub(super) fn next_value(range: &Range, value: f64, by: f64) -> f64 {
    let by = by * (range.to - range.from).signum();
    let (low, high) = (range.from.min(range.to), range.from.max(range.to));
    let next = if range.is_power { value * 10f64.powf(range.step * by) } else { value + range.step * by };
    next.clamp(low, high)
}

pub fn number(text: &str) -> Option<f64> {
    text.trim().replace(['d', 'D'], "e").parse().ok().filter(|v: &f64| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_have_steps() {
        let energy = Range { from: 200., to: 800., step: 10., ..Default::default() };
        assert_eq!(
            (value_at(&energy, 0.5), value_at(&energy, 0.503), value_at(&energy, 2.)),
            (500., 500., 800.)
        );
        assert!((place(&energy, 500.) - 0.5).abs() < 1e-6 && place(&energy, 1e9) == 1.);
        assert_eq!((next_value(&energy, 500., 1.), next_value(&energy, 200., -1.)), (510., 200.));
        // The more careful end is on the right.
        let limit = Range { from: 1e-2, to: 1e-8, step: 1., is_power: true, ..Default::default() };
        assert_eq!(["1E-05", "0.01"], [0.5, 0.].map(|part| written(value_at(&limit, part))));
        assert_eq!(written(next_value(&limit, 1e-5, 1.)), "1E-06");
        assert!((place(&limit, 1e-5) - 0.5).abs() < 1e-6);
        let force = Range { from: -0.1, to: -0.001, step: 0.001, ..Default::default() };
        assert_eq!(written(value_at(&force, 1.)), "-0.001");
        assert_eq!(["0.2", "2.5E-05", "520"], [0.2, 2.5e-5, 520.].map(written));
    }
}
