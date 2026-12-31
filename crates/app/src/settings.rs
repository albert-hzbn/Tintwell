//! Choices that are remembered, in a JSON file that may also be edited by hand.

use std::{fs, io, path::Path};

use serde_json::{Map, Value};

use crate::{
    editor_view::{CursorShape, Looks},
    theme::{Fonts, LINE_HEIGHT},
};

/// VS Code's names, where it has the same setting.
pub const THEME: &str = "workbench.colorTheme";
/// The Python that the user wants for notebooks on each host. That without a name is this computer.
pub const PYTHONS: &str = "notebook.pythons";
const FONT: &str = "editor.fontFamily";
const FONT_SIZE: &str = "editor.fontSize";
const LIGATURES: &str = "editor.fontLigatures";
const LINE_HEIGHTS: &str = "editor.lineHeight";
const WINDOW_FONT_SIZE: &str = "window.fontSize";
const WINDOW_FONT: &str = "window.fontFamily";
const LINE_NUMBERS: &str = "editor.lineNumbers";
const WORD_WRAP: &str = "editor.wordWrap";
const WHITESPACE: &str = "editor.renderWhitespace";
const GUIDES: &str = "editor.guides.indentation";
const RULERS: &str = "editor.rulers";
const CURSOR: &str = "editor.cursorStyle";
const CURRENT_LINE: &str = "editor.renderLineHighlight";
const BRACKETS: &str = "editor.matchBrackets";
const SAME_TEXT: &str = "editor.selectionHighlight";
const MINIMAP: &str = "editor.minimap.enabled";
const HEADERS: &str = "editor.stickyScroll.enabled";
const COLOR_MARKS: &str = "editor.colorDecorators";
const BLINKING: &str = "editor.cursorBlinking";
const MARGIN: &str = "editor.cursorSurroundingLines";
const PAST_END: &str = "editor.scrollBeyondLastLine";
const PATH_BAR: &str = "breadcrumbs.enabled";
const TREE_SIDE: &str = "workbench.sideBar.location";
const REOPEN: &str = "window.restoreWindows";
const STATUS_BAR: &str = "workbench.statusBar.visible";
const HIDDEN_FILES: &str = "explorer.showHiddenFiles";
const TAB_SIZE: &str = "editor.tabSize";
const INSERT_SPACES: &str = "editor.insertSpaces";
const DETECT: &str = "editor.detectIndentation";
const CLOSE_PAIRS: &str = "editor.autoClosingBrackets";
const INDENT_MORE: &str = "editor.autoIndent";
const AUTO_SAVE: &str = "files.autoSave";
const TRIM: &str = "files.trimTrailingWhitespace";
const FINAL_BREAK: &str = "files.insertFinalNewline";

/// When changes are saved without being asked to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutoSave {
    #[default]
    Off,
    /// Soon after the last change.
    AfterDelay,
    /// When another window gets the keyboard.
    WhenLeaving,
}

/// The settings besides the theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub fonts: Fonts,
    pub line_numbers: bool,
    pub word_wrap: bool,
    pub looks: Looks,
    pub status_bar: bool,
    /// Above the text, where its file is and what the cursor is in.
    pub path_bar: bool,
    /// The file tree is on the right.
    pub tree_right: bool,
    /// Starts with what was open last time.
    pub reopen: bool,
    /// Files and folders whose names start with a dot are in the file tree.
    pub hidden_files: bool,
    pub tab_size: usize,
    /// The Tab key makes a tab and not spaces.
    pub use_tabs: bool,
    /// Files that are indented already keep their own way.
    pub detect_indentation: bool,
    pub close_pairs: bool,
    pub indent_more: bool,
    pub auto_save: AutoSave,
    pub trim_on_save: bool,
    pub break_at_end: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            fonts: Fonts::default(),
            line_numbers: true,
            word_wrap: false,
            looks: Looks::default(),
            status_bar: true,
            path_bar: true,
            tree_right: false,
            reopen: true,
            hidden_files: true,
            tab_size: 4,
            use_tabs: false,
            detect_indentation: true,
            close_pairs: true,
            indent_more: true,
            auto_save: AutoSave::Off,
            trim_on_save: false,
            break_at_end: false,
        }
    }
}

impl Settings {
    /// Takes what is missing or makes no sense from the defaults.
    pub fn from_json(json: &Map<String, Value>) -> Self {
        let mut settings = Settings::default();
        let number = |name: &str| json.get(name).and_then(Value::as_f64).map(|n| n as f32);
        let word = |name: &str| json.get(name).and_then(Value::as_str);
        let switch = |name: &str, on: &mut bool| *on = json.get(name).and_then(Value::as_bool).unwrap_or(*on);
        // VS Code has more ways of doing some things, which count as on here.
        let unless = |name: &str, off: &[&str], on: &mut bool| {
            *on = word(name).map_or(*on, |how| !off.contains(&how));
        };

        let fonts = &mut settings.fonts;
        if let Some(family) = word(FONT).filter(|name| !name.trim().is_empty()) {
            fonts.family = family.to_owned();
        }
        if let Some(family) = word(WINDOW_FONT) {
            fonts.window_family = family.trim().to_owned();
        }
        fonts.size = number(FONT_SIZE).unwrap_or(fonts.size);
        fonts.window_size = number(WINDOW_FONT_SIZE).unwrap_or(fonts.window_size);
        // As in VS Code, large numbers are pixels, and 0 leaves it to the editor.
        fonts.line_height = match number(LINE_HEIGHTS) {
            Some(height) if height >= 8. => height / fonts.size.max(1.),
            Some(height) if height > 0. => height,
            _ => LINE_HEIGHT,
        };
        switch(LIGATURES, &mut fonts.ligatures);

        let looks = &mut settings.looks;
        looks.relative_numbers = word(LINE_NUMBERS) == Some("relative");
        unless(WHITESPACE, &["none", "selection"], &mut looks.whitespace);
        switch(GUIDES, &mut looks.guides);
        let ruler = json.get(RULERS).and_then(|all| all.get(0)).and_then(Value::as_u64);
        looks.ruler = ruler.map_or(looks.ruler, |column| column.min(MAX_RULER as u64) as usize);
        looks.cursor = match word(CURSOR) {
            Some(style) if style.starts_with("block") => CursorShape::Block,
            Some(style) if style.starts_with("underline") => CursorShape::Underline,
            _ => CursorShape::Line,
        };
        unless(CURRENT_LINE, &["none", "gutter"], &mut looks.current_line);
        unless(BRACKETS, &["never"], &mut looks.brackets);
        switch(SAME_TEXT, &mut looks.same_text);
        switch(MINIMAP, &mut looks.minimap);
        switch(HEADERS, &mut looks.headers);
        switch(COLOR_MARKS, &mut looks.color_marks);
        unless(BLINKING, &["solid"], &mut looks.blinking);
        looks.margin = number(MARGIN).map_or(looks.margin, |lines| lines as usize);
        switch(PAST_END, &mut looks.past_end);

        unless(LINE_NUMBERS, &["off"], &mut settings.line_numbers);
        unless(WORD_WRAP, &["off"], &mut settings.word_wrap);
        switch(STATUS_BAR, &mut settings.status_bar);
        switch(PATH_BAR, &mut settings.path_bar);
        settings.tree_right = word(TREE_SIDE) == Some("right");
        unless(REOPEN, &["none"], &mut settings.reopen);
        switch(HIDDEN_FILES, &mut settings.hidden_files);
        settings.tab_size = number(TAB_SIZE).map_or(settings.tab_size, |n| n as usize);
        let mut spaces = !settings.use_tabs;
        switch(INSERT_SPACES, &mut spaces);
        settings.use_tabs = !spaces;
        switch(DETECT, &mut settings.detect_indentation);
        unless(CLOSE_PAIRS, &["never"], &mut settings.close_pairs);
        unless(INDENT_MORE, &["none", "keep"], &mut settings.indent_more);
        settings.auto_save = match word(AUTO_SAVE) {
            Some("afterDelay") => AutoSave::AfterDelay,
            Some("onWindowChange" | "onFocusChange") => AutoSave::WhenLeaving,
            _ => AutoSave::Off,
        };
        switch(TRIM, &mut settings.trim_on_save);
        switch(FINAL_BREAK, &mut settings.break_at_end);
        settings.keep_in_range();
        settings
    }

    pub fn keep_in_range(&mut self) {
        self.fonts.size = self.fonts.size.clamp(8., 40.);
        self.fonts.window_size = self.fonts.window_size.clamp(10., 24.);
        self.fonts.line_height = self.fonts.line_height.clamp(1., 3.);
        self.tab_size = self.tab_size.clamp(1, 16);
        self.looks.ruler = self.looks.ruler.min(MAX_RULER);
        self.looks.margin = self.looks.margin.min(MAX_MARGIN);
    }

    /// What has to be written after a change from `before`, so that defaults may still change later.
    pub fn changes(&self, before: &Settings) -> Vec<(&'static str, Value)> {
        let choose = |on: bool, yes: &str, no: &str| Value::from(if on { yes } else { no });
        let all = |s: &Settings| {
            let looks = &s.looks;
            let cursor = match looks.cursor {
                CursorShape::Line => "line",
                CursorShape::Block => "block",
                CursorShape::Underline => "underline",
            };
            let auto_save = match s.auto_save {
                AutoSave::Off => "off",
                AutoSave::AfterDelay => "afterDelay",
                AutoSave::WhenLeaving => "onWindowChange",
            };
            let numbers = if looks.relative_numbers { "relative" } else { "on" };
            // Without the many digits that such a number gets when it becomes longer.
            let line_height = (s.fonts.line_height as f64 * 100.).round() / 100.;
            [
                (FONT, Value::from(s.fonts.family.clone())),
                (FONT_SIZE, s.fonts.size.into()),
                (WINDOW_FONT, s.fonts.window_family.clone().into()),
                (WINDOW_FONT_SIZE, s.fonts.window_size.into()),
                (
                    LINE_HEIGHTS,
                    if s.fonts.line_height == LINE_HEIGHT { 0.into() } else { line_height.into() },
                ),
                (LIGATURES, s.fonts.ligatures.into()),
                (LINE_NUMBERS, choose(s.line_numbers, numbers, "off")),
                (WORD_WRAP, choose(s.word_wrap, "on", "off")),
                (WHITESPACE, choose(looks.whitespace, "all", "none")),
                (GUIDES, looks.guides.into()),
                (RULERS, if looks.ruler == 0 { Value::Array(vec![]) } else { vec![looks.ruler].into() }),
                (CURSOR, cursor.into()),
                (CURRENT_LINE, choose(looks.current_line, "line", "none")),
                (BRACKETS, choose(looks.brackets, "always", "never")),
                (SAME_TEXT, looks.same_text.into()),
                (MINIMAP, looks.minimap.into()),
                (HEADERS, looks.headers.into()),
                (COLOR_MARKS, looks.color_marks.into()),
                (BLINKING, choose(looks.blinking, "blink", "solid")),
                (MARGIN, looks.margin.into()),
                (PAST_END, looks.past_end.into()),
                (STATUS_BAR, s.status_bar.into()),
                (PATH_BAR, s.path_bar.into()),
                (TREE_SIDE, choose(s.tree_right, "right", "left")),
                (REOPEN, choose(s.reopen, "all", "none")),
                (HIDDEN_FILES, s.hidden_files.into()),
                (TAB_SIZE, s.tab_size.into()),
                (INSERT_SPACES, (!s.use_tabs).into()),
                (DETECT, s.detect_indentation.into()),
                (CLOSE_PAIRS, choose(s.close_pairs, "always", "never")),
                (INDENT_MORE, choose(s.indent_more, "full", "keep")),
                (AUTO_SAVE, auto_save.into()),
                (TRIM, s.trim_on_save.into()),
                (FINAL_BREAK, s.break_at_end.into()),
            ]
        };
        let pairs = all(self).into_iter().zip(all(before));
        pairs.filter(|(new, old)| new != old).map(|(new, _)| new).collect()
    }
}

/// Farther to the right nobody wants a line.
const MAX_RULER: usize = 400;
/// More lines than this around the cursor would fill the view.
const MAX_MARGIN: usize = 30;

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
    store(file, &settings)
}

pub fn store(file: &Path, settings: &Map<String, Value>) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    // Moved into place, so that a crash cannot leave half of it.
    let new = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&new, serde_json::to_vec_pretty(settings)?)?;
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
    #[test]
    fn every_setting_is_read_as_it_was_written() {
        let changed = Settings {
            fonts: Fonts {
                family: "Some Font".into(),
                size: 11.,
                window_family: "Other Font".into(),
                window_size: 12.,
                line_height: 1.8,
                ligatures: false,
            },
            line_numbers: true,
            word_wrap: true,
            looks: Looks {
                relative_numbers: true,
                whitespace: true,
                guides: false,
                ruler: 80,
                cursor: CursorShape::Block,
                current_line: false,
                brackets: false,
                same_text: false,
                minimap: false,
                headers: false,
                color_marks: false,
                blinking: true,
                margin: 3,
                past_end: false,
            },
            status_bar: false,
            path_bar: false,
            tree_right: true,
            reopen: false,
            hidden_files: false,
            tab_size: 3,
            use_tabs: true,
            detect_indentation: false,
            close_pairs: false,
            indent_more: false,
            auto_save: AutoSave::WhenLeaving,
            trim_on_save: true,
            break_at_end: true,
        };
        let changes = changed.changes(&Settings::default());
        assert_eq!(changes.len(), 34, "all of them differ from the defaults");
        let json = changes.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        assert_eq!(Settings::from_json(&json), changed);
        // And back again, over what is in the file.
        let mut json: Map<String, Value> = json;
        let back = Settings::default().changes(&changed);
        json.extend(back.into_iter().map(|(name, value)| (name.to_owned(), value)));
        assert_eq!(Settings::from_json(&json), Settings::default());
    }

    #[test]
    fn settings_of_vs_code_are_understood() {
        let json = r#"{ "editor.lineHeight": 30, "editor.rulers": [100, 120], "editor.renderWhitespace": "boundary",
            "editor.cursorStyle": "underline-thin", "editor.autoClosingBrackets": "languageDefined",
            "files.autoSave": "onFocusChange", "editor.lineNumbers": "off", "editor.wordWrap": "bounded" }"#;
        let settings = Settings::from_json(&serde_json::from_str(json).unwrap());
        assert_eq!((settings.fonts.line_height, settings.looks.ruler), (2., 100));
        assert!(
            settings.looks.whitespace && settings.close_pairs && settings.word_wrap && !settings.line_numbers
        );
        assert_eq!(settings.looks.cursor, CursorShape::Underline);
        assert_eq!(settings.auto_save, AutoSave::WhenLeaving);
    }
}
