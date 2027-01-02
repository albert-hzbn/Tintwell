//! Building one control of the form, with what is wrong with its value.

use calculation::controls::{options, with_own, written};
use extension::form::{Control, Field};

use super::problems::problem;
use crate::settings::Setup;

pub(super) struct Maker<'a> {
    pub(super) setup: &'a Setup,
}

/// What a field looks like, without its value.
pub(super) struct Look<'a> {
    pub(super) id: &'a str,
    /// The setting in the input, or nothing if it is more than one.
    pub(super) tag: &'a str,
    pub(super) name: &'a str,
    pub(super) hint: &'a str,
}

impl Maker<'_> {
    pub(super) fn field(&self, look: Look, control: Control, value: String) -> Field {
        Field {
            id: look.id.into(),
            name: look.name.into(),
            tag: look.tag.into(),
            hint: look.hint.into(),
            control,
            value,
            is_set: look.tag.is_empty() || self.setup.input.get(look.tag).is_some(),
            problem: problem(self.setup, look.id).unwrap_or_default(),
            suggested: None,
        }
    }

    pub(super) fn number(
        &self,
        key: &str,
        name: &str,
        hint: &str,
        otherwise: f64,
        control: Control,
    ) -> Field {
        let input = &self.setup.input;
        let value = match (input.number(key), input.get(key)) {
            (Some(value), _) => written(value),
            (None, Some(text)) => text.to_owned(),
            (None, None) => written(otherwise),
        };
        self.field(Look { id: key, tag: key, name, hint }, control, value)
    }

    /// One of some values, where `canonical` is how the current one is called among them.
    pub(super) fn choice(
        &self,
        key: &str,
        name: &str,
        hint: &str,
        all: &[(&str, &str)],
        canonical: String,
    ) -> Field {
        let control = with_own(options(all), &canonical);
        self.field(Look { id: key, tag: key, name, hint }, control, canonical)
    }

    pub(super) fn switch(&self, key: &str, name: &str, hint: &str, otherwise: bool) -> Field {
        let on = self.setup.input.is_on(key).unwrap_or(otherwise);
        let look = Look { id: key, tag: key, name, hint };
        self.field(look, Control::Switch, if on { "on" } else { "off" }.into())
    }

    pub(super) fn words(&self, key: &str, name: &str, hint: &str, otherwise: &str) -> Field {
        let value = self.setup.input.get(key).unwrap_or(otherwise).to_owned();
        self.field(Look { id: key, tag: key, name, hint }, Control::Words, value)
    }
}
