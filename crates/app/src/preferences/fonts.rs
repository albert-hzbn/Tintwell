//! Which installed fonts suit code, and which suit the rest of the window.

use std::sync::Arc;

use gpui::{SharedString, TextSystem, WindowTextSystem, font, px};

use crate::theme;

/// The names of fonts, in the order of the alphabet.
#[derive(Default)]
pub(super) struct Installed {
    /// Those in which all letters have the same width.
    pub(super) for_code: Vec<SharedString>,
    /// Those with letters, and not only signs.
    pub(super) with_letters: Vec<SharedString>,
}

/// Looks at all fonts. They are read from the disk for this, so it takes a while.
pub(super) fn find(system: &Arc<TextSystem>) -> Installed {
    let mut names = system.all_font_names();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    let shaping = WindowTextSystem::new(system.clone());
    let replacement = system.resolve_font(&font("no such font"));
    let mut found = Installed::default();
    // Names that start with a dot are the system's own.
    for name in names.into_iter().filter(|name| !name.starts_with('.')) {
        let id = system.resolve_font(&font(name.clone()));
        // One that cannot be loaded is replaced by another.
        if id == replacement && name != theme::FONT {
            continue;
        }
        let width = |letter| system.advance(id, px(100.), letter).map_or(0., |size| f32::from(size.width));
        let (narrow, wide) = (width('i'), width('W'));
        if narrow <= 0. || wide <= 0. || theme::has_colored_letters(&name, &shaping) {
            continue;
        }
        let name = SharedString::from(name);
        if (narrow - wide).abs() < 0.5 {
            found.for_code.push(name.clone());
        }
        found.with_letters.push(name);
    }
    found
}
