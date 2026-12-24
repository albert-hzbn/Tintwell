//! Choices that are remembered, in a JSON file that may also be edited by hand.

use std::{fs, io, path::Path};

use serde_json::{Map, Value};

use crate::theme::Fonts;

/// VS Code's names, where it has the same setting.
pub const THEME: &str = "workbench.colorTheme";
/// The Python that the user wants for notebooks on each host. That without a name is this computer.
pub const PYTHONS: &str = "notebook.pythons";
const FONT: &str = "editor.fontFamily";
const FONT_SIZE: &str = "editor.fontSize";
const WINDOW_FONT_SIZE: &str = "window.fontSize";
const LINE_NUMBERS: &str = "editor.lineNumbers";
const WORD_WRAP: &str = "editor.wordWrap";
const STATUS_BAR: &str = "workbench.statusBar.visible";
const HIDDEN_FILES: &str = "explorer.showHiddenFiles";
const TAB_SIZE: &str = "editor.tabSize";

/// The settings besides the theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub fonts: Fonts,
    pub line_numbers: bool,
    pub word_wrap: bool,
    pub status_bar: bool,
    /// Files and folders whose names start with a dot are in the file tree.
    pub hidden_files: bool,
    pub tab_size: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            fonts: Fonts::default(),
            line_numbers: true,
            word_wrap: false,
            status_bar: true,
            hidden_files: true,
            tab_size: 4,
        }
    }
}

impl Settings {
    /// Takes what is missing or makes no sense from the defaults.
    pub fn from_json(json: &Map<String, Value>) -> Self {
        let mut settings = Settings::default();
        let number = |name: &str| json.get(name).and_then(Value::as_f64).map(|n| n as f32);
        if let Some(family) = json.get(FONT).and_then(Value::as_str).filter(|name| !name.trim().is_empty()) {
            settings.fonts.family = family.to_owned();
        }
        settings.fonts.size = number(FONT_SIZE).unwrap_or(settings.fonts.size);
        settings.fonts.window_size = number(WINDOW_FONT_SIZE).unwrap_or(settings.fonts.window_size);
        settings.line_numbers = json.get(LINE_NUMBERS).and_then(Value::as_str) != Some("off");
        // VS Code has other ways of wrapping too, which are the same here.
        settings.word_wrap = json.get(WORD_WRAP).and_then(Value::as_str).is_some_and(|how| how != "off");
        settings.status_bar = json.get(STATUS_BAR).and_then(Value::as_bool).unwrap_or(true);
        settings.hidden_files = json.get(HIDDEN_FILES).and_then(Value::as_bool).unwrap_or(true);
        settings.tab_size = number(TAB_SIZE).map_or(settings.tab_size, |n| n as usize);
        settings.keep_in_range();
        settings
    }

    pub fn keep_in_range(&mut self) {
        self.fonts.size = self.fonts.size.clamp(8., 40.);
        self.fonts.window_size = self.fonts.window_size.clamp(10., 24.);
        self.tab_size = self.tab_size.clamp(1, 16);
    }

    /// What has to be written after a change from `before`, so that defaults may still change later.
    pub fn changes(&self, before: &Settings) -> Vec<(&'static str, Value)> {
        let all = |s: &Settings| {
            [
                (FONT, Value::from(s.fonts.family.clone())),
                (FONT_SIZE, s.fonts.size.into()),
                (WINDOW_FONT_SIZE, s.fonts.window_size.into()),
                (LINE_NUMBERS, if s.line_numbers { "on" } else { "off" }.into()),
                (WORD_WRAP, if s.word_wrap { "on" } else { "off" }.into()),
                (STATUS_BAR, s.status_bar.into()),
                (HIDDEN_FILES, s.hidden_files.into()),
                (TAB_SIZE, s.tab_size.into()),
            ]
        };
        let pairs = all(self).into_iter().zip(all(before));
        pairs.filter(|(new, old)| new != old).map(|(new, _)| new).collect()
    }
}

/// A file that does not exist has no settings.
pub fn read(file: &Path) -> io::Result<Map<String, Value>> {
    match fs::read(file) {
        Ok(text) => Ok(serde_json::from_slice(&text)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error),
    }
}

/// Changes some settings and keeps the others. A file with mistakes in it stays as it is.
pub fn write(file: &Path, changes: Vec<(&str, Value)>) -> io::Result<()> {
    let mut settings = read(file)?;
    settings.extend(changes.into_iter().map(|(name, value)| (name.to_owned(), value)));
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    // Moved into place, so that a crash cannot leave half of it.
    let new = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&new, serde_json::to_vec_pretty(&settings)?)?;
    fs::rename(&new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonsense_does_no_harm() {
        let json = r#"{ "editor.fontSize": 1e9, "window.fontSize": "x", "editor.tabSize": 0, "editor.fontFamily": " " }"#;
        let settings = Settings::from_json(&serde_json::from_str(json).unwrap());
        let fonts = Fonts { size: 40., ..Fonts::default() };
        assert_eq!(settings, Settings { fonts, tab_size: 1, ..Settings::default() });
        let changes = settings.changes(&Settings::default());
        assert_eq!(changes, [("editor.fontSize", 40.0.into()), ("editor.tabSize", 1.into())]);
        let json = changes.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        assert_eq!(Settings::from_json(&json), settings);
    }
}
