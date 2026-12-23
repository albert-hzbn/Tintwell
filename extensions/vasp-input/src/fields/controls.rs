//! Building one control of the form.

use extension::form::{Control, Field, Range};

use super::problems::problem;
use crate::settings::{Setup, written};

pub(super) struct Maker<'a> {
    pub(super) setup: &'a Setup,
}

pub(super) fn options(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter().map(|(value, name)| (value.to_string(), name.to_string())).collect()
}

pub(super) fn range(from: f64, to: f64, step: f64, unit: &str, good: (f64, f64)) -> Control {
    Control::Number(Range { from, to, step, is_power: false, unit: unit.into(), good: Some(good) })
}

pub(super) fn powers(from: f64, to: f64, step: f64, unit: &str, good: (f64, f64)) -> Control {
    Control::Number(Range { from, to, step, is_power: true, unit: unit.into(), good: Some(good) })
}

/// Adds the value that is set if it is none of the usual ones, so that the form does not hide it.
pub(super) fn with_own(mut all: Vec<(String, String)>, value: &str) -> Control {
    if !all.iter().any(|(option, _)| option == value) {
        all.push((value.to_owned(), if value == "own" { "Your own".into() } else { value.to_owned() }));
    }
    Control::Choice(all)
}

impl Maker<'_> {
    pub(super) fn field(
        &self,
        id: &str,
        name: &str,
        hint: &str,
        control: Control,
        value: String,
        is_set: bool,
    ) -> Field {
        let tag = if id.chars().all(|c| c.is_ascii_uppercase()) { id } else { "" };
        Field {
            id: id.into(),
            name: name.into(),
            tag: tag.into(),
            hint: hint.into(),
            control,
            value,
            is_set,
            problem: problem(self.setup, id).unwrap_or_default(),
        }
    }

    pub(super) fn number(
        &self,
        tag: &str,
        name: &str,
        hint: &str,
        otherwise: f64,
        control: Control,
    ) -> Field {
        let value = match (self.setup.incar.number(tag), self.setup.incar.get(tag)) {
            (Some(value), _) => written(value),
            (None, Some(text)) => text.to_owned(),
            (None, None) => written(otherwise),
        };
        self.field(tag, name, hint, control, value, self.setup.incar.get(tag).is_some())
    }

    /// One of some values, where `canonical` is how the current one is called among them.
    pub(super) fn choice(
        &self,
        tag: &str,
        name: &str,
        hint: &str,
        all: &[(&str, &str)],
        canonical: String,
    ) -> Field {
        let control = with_own(options(all), &canonical);
        self.field(tag, name, hint, control, canonical, self.setup.incar.get(tag).is_some())
    }

    pub(super) fn switch(&self, tag: &str, name: &str, hint: &str, otherwise: bool) -> Field {
        let on = self.setup.incar.is_on(tag).unwrap_or(otherwise);
        let value = if on { "on" } else { "off" };
        self.field(tag, name, hint, Control::Switch, value.into(), self.setup.incar.get(tag).is_some())
    }
}
