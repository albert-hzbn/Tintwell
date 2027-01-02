//! Building one control of the form, with what is wrong with its value and what would be better.

use calculation::controls::{options, with_own, written};
use extension::form::{Control, Field};

use super::problems::problem;
use crate::settings::Setup;

pub(super) struct Maker<'a> {
    pub(super) setup: &'a Setup,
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
        let is_tag = |id: &str| id.chars().all(|c| c.is_ascii_uppercase() || c == '_');
        let tag = match id {
            _ if id.starts_with("U-") => "LDAUU",
            "charge" => "NELECT",
            "dipole" => "LDIPOL",
            _ if is_tag(id) => id,
            _ => "",
        };
        Field {
            id: id.into(),
            name: name.into(),
            tag: tag.into(),
            hint: hint.into(),
            control,
            value,
            is_set,
            problem: problem(self.setup, id).unwrap_or_default(),
            suggested: None,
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
