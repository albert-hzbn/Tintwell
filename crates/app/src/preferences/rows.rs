//! The settings that the dialog offers, with their words.

use gpui::SharedString;

use super::{Control, Place};
use crate::{
    editor_view::CursorShape,
    settings::{AutoSave, Settings},
    theme::{Fonts, LINE_HEIGHT},
};

/// A setting that is on or off.
pub(super) struct Switch {
    pub name: &'static str,
    pub about: &'static str,
    pub of: fn(&mut Settings) -> &mut bool,
}

/// What is around the text.
pub(super) static WINDOW: [Switch; 5] = [
    Switch { name: "Status bar", about: "", of: |s| &mut s.status_bar },
    Switch {
        name: "Path above the text",
        about: "folders of the file, and what the cursor is in",
        of: |s| &mut s.path_bar,
    },
    Switch {
        name: "Hidden files",
        about: "in the file tree, with names like .env",
        of: |s| &mut s.hidden_files,
    },
    Switch { name: "File tree on the right", about: "", of: |s| &mut s.tree_right },
    Switch {
        name: "Open the last files",
        about: "and their folder at the next start",
        of: |s| &mut s.reopen,
    },
];

/// How texts look.
pub(super) static LOOKS: [Switch; 14] = [
    Switch { name: "Line numbers", about: "", of: |s| &mut s.line_numbers },
    Switch { name: "Word wrap", about: "long lines go on in the next row", of: |s| &mut s.word_wrap },
    Switch {
        name: "Relative line numbers",
        about: "count from the line with the cursor",
        of: |s| &mut s.looks.relative_numbers,
    },
    Switch { name: "Current line", about: "on another ground", of: |s| &mut s.looks.current_line },
    Switch { name: "Indent guides", about: "show how far lines are indented", of: |s| &mut s.looks.guides },
    Switch { name: "Whitespace", about: "dots for spaces, lines for tabs", of: |s| &mut s.looks.whitespace },
    Switch {
        name: "Matching brackets",
        about: "mark the one at the cursor and its partner",
        of: |s| &mut s.looks.brackets,
    },
    Switch {
        name: "Same text",
        about: "mark other places with what is selected",
        of: |s| &mut s.looks.same_text,
    },
    Switch { name: "Minimap", about: "a small picture of long texts", of: |s| &mut s.looks.minimap },
    Switch {
        name: "Block headers",
        about: "first lines of blocks stay at the top",
        of: |s| &mut s.looks.headers,
    },
    Switch { name: "Color marks", about: "below colors like #86a5ff", of: |s| &mut s.looks.color_marks },
    Switch { name: "Blinking cursor", about: "", of: |s| &mut s.looks.blinking },
    Switch {
        name: "Scroll past the end",
        about: "until only the last line is left",
        of: |s| &mut s.looks.past_end,
    },
    Switch { name: "Ligatures", about: "draw signs like -> as one", of: |s| &mut s.fonts.ligatures },
];

/// What typing and saving do by themselves.
pub(super) static HELP: [Switch; 6] = [
    Switch { name: "Indent with tabs", about: "instead of spaces", of: |s| &mut s.use_tabs },
    Switch {
        name: "Detect indentation",
        about: "files that are indented already keep their way",
        of: |s| &mut s.detect_indentation,
    },
    Switch {
        name: "Close brackets and quotes",
        about: "and put them around what is selected",
        of: |s| &mut s.close_pairs,
    },
    Switch {
        name: "Indent after brackets",
        about: "when a new line starts there",
        of: |s| &mut s.indent_more,
    },
    Switch {
        name: "Trim spaces when saving",
        about: "at the ends of lines, but not in Markdown",
        of: |s| &mut s.trim_on_save,
    },
    Switch { name: "End files with a line break", about: "added when saving", of: |s| &mut s.break_at_end },
];

/// A setting with a number, which has buttons for less and more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Number {
    TextSize,
    WindowSize,
    LineHeight,
    TabSize,
    Margin,
    Ruler,
}

impl Number {
    pub fn describe(self, settings: &Settings) -> (SharedString, SharedString, Control) {
        let fonts = &settings.fonts;
        let (name, about, value) = match self {
            Number::TextSize => ("Text size", "for files and terminals", fonts.size.to_string()),
            Number::WindowSize => {
                ("Interface size", "for menus, tabs and lists", fonts.window_size.to_string())
            }
            Number::LineHeight => {
                ("Line height", "of texts, in sizes of a letter", format!("{:.1}", fonts.line_height))
            }
            Number::TabSize => ("Tab size", "in spaces, also for indenting", settings.tab_size.to_string()),
            Number::Margin => {
                ("Lines around the cursor", "that stay in view", settings.looks.margin.to_string())
            }
            Number::Ruler => {
                let column = settings.looks.ruler;
                let value = if column == 0 { "off".into() } else { column.to_string() };
                ("Ruler", "a line at this column", value)
            }
        };
        (name.into(), about.into(), Control::Number(value))
    }

    pub fn adjust(self, by: f32, settings: &mut Settings) {
        match self {
            Number::TextSize => settings.fonts.size += by,
            Number::WindowSize => settings.fonts.window_size += by,
            Number::LineHeight => {
                let tenths = (settings.fonts.line_height * 10.).round();
                let new = (tenths + by) / 10.;
                // The standard is between two tenths.
                let is_standard = new == (LINE_HEIGHT * 10.).round() / 10.;
                settings.fonts.line_height = if is_standard { LINE_HEIGHT } else { new };
            }
            Number::TabSize => settings.tab_size = settings.tab_size.saturating_add_signed(by as isize),
            Number::Margin => {
                settings.looks.margin = settings.looks.margin.saturating_add_signed(by as isize)
            }
            Number::Ruler => {
                // From off to where most people want it.
                settings.looks.ruler = match (settings.looks.ruler, by > 0.) {
                    (0, true) => 80,
                    (0, false) => 0,
                    (column, more) => (column / 5 + more as usize).saturating_sub(!more as usize) * 5,
                };
            }
        }
    }
}

/// A setting with a few words to choose from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Cursor,
    AutoSave,
}

const CURSORS: [(CursorShape, &str); 3] =
    [(CursorShape::Line, "Line"), (CursorShape::Block, "Block"), (CursorShape::Underline, "Underline")];

const SAVING: [(AutoSave, &str); 3] = [
    (AutoSave::Off, "Off"),
    (AutoSave::AfterDelay, "After a pause"),
    (AutoSave::WhenLeaving, "When leaving the window"),
];

/// The word for a value, and the value `by` places further.
fn step<T: Copy + PartialEq>(all: &[(T, &'static str)], value: T, by: isize) -> (&'static str, T) {
    let at = all.iter().position(|(other, _)| *other == value).unwrap_or(0);
    let next = (at as isize + by).rem_euclid(all.len() as isize) as usize;
    (all[at].1, all[next].0)
}

impl Choice {
    pub fn describe(self, settings: &Settings) -> (SharedString, SharedString, Control) {
        let (name, about, value) = match self {
            Choice::Cursor => ("Cursor", "", step(&CURSORS, settings.looks.cursor, 0).0),
            Choice::AutoSave => {
                ("Save by itself", "files on this computer", step(&SAVING, settings.auto_save, 0).0)
            }
        };
        (name.into(), about.into(), Control::Button(value))
    }

    pub fn adjust(self, by: isize, settings: &mut Settings) {
        match self {
            Choice::Cursor => settings.looks.cursor = step(&CURSORS, settings.looks.cursor, by).1,
            Choice::AutoSave => settings.auto_save = step(&SAVING, settings.auto_save, by).1,
        }
    }
}

/// Fonts go back to how they were in the beginning.
pub(super) fn use_standard_fonts(settings: &mut Settings) {
    settings.fonts = Fonts { ligatures: settings.fonts.ligatures, ..Fonts::default() };
}

pub(super) fn describe_place(place: Place) -> (SharedString, SharedString, Control) {
    let (name, about) = match place {
        Place::Hosts => ("SSH hosts", "all connections, in ssh.json"),
        Place::Ai => ("AI models", "servers and models, in ai.json"),
        Place::Shortcuts => ("Keyboard shortcuts", "choose other keys, kept in keys.json"),
        Place::SettingsFile => ("These settings as a file", "settings.json"),
    };
    (name.into(), about.into(), Control::Button("Open"))
}
