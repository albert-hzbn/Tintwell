//! Fonts, and the colors of the chosen theme.

use std::cell::{Cell, RefCell};

use gpui::{Font, FontFeatures, Pixels, Rgba, font, px, rgba};
use syntax::Kind;

use crate::{problem::Severity, themes::THEMES};

pub const FONT: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(windows) {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

/// The font for text, and the sizes of letters.
#[derive(Clone, Debug, PartialEq)]
pub struct Fonts {
    pub family: String,
    /// For files and terminals.
    pub size: f32,
    /// For everything around them.
    pub window_size: f32,
    /// The height of a line, in sizes of its letters.
    pub line_height: f32,
    /// Letters such as `->` may be drawn as one, if the font can do that.
    pub ligatures: bool,
}

const WINDOW_FONT_SIZE: f32 = 14.;
pub const LINE_HEIGHT: f32 = 22. / 15.;

impl Default for Fonts {
    fn default() -> Self {
        Fonts {
            family: FONT.into(),
            size: 15.,
            window_size: WINDOW_FONT_SIZE,
            line_height: LINE_HEIGHT,
            ligatures: true,
        }
    }
}

pub fn set_fonts(fonts: Fonts) {
    FONTS.set(Some(fonts));
}

fn fonts<T>(read: impl FnOnce(&Fonts) -> T) -> T {
    FONTS.with_borrow_mut(|fonts| read(fonts.get_or_insert_default()))
}

/// The font for code.
pub fn code_font() -> Font {
    let (family, ligatures) = fonts(|f| (f.family.clone(), f.ligatures));
    let mut font = font(family);
    if !ligatures {
        font.features = FontFeatures::disable_ligatures();
    }
    font
}

pub fn line_height() -> f32 {
    fonts(|f| f.line_height)
}

pub fn font_size() -> f32 {
    fonts(|f| f.size)
}

pub fn window_font_size() -> f32 {
    fonts(|f| f.window_size)
}

/// A length that suits the standard size of letters around the text, for the size that is used.
pub fn scaled(length: f32) -> Pixels {
    px((length * window_font_size() / WINDOW_FONT_SIZE).round())
}

/// Colors are red, green, blue and opacity, in two hexadecimal digits each.
#[derive(Debug)]
pub struct Theme {
    /// VS Code's name for it in settings.
    pub id: &'static str,
    pub label: &'static str,
    pub light: bool,
    /// Made for high contrast.
    pub high: bool,
    pub background: u32,
    pub panel: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub selection: u32,
    pub current_line: u32,
    pub cursor: u32,
    pub line_number: u32,
    pub button: u32,
    pub button_text: u32,
    pub button_hover: u32,
    pub search_match: u32,
    pub hover: u32,
    pub hover_strong: u32,
    pub input: u32,
    pub accent: u32,
    pub error: u32,
    pub warning: u32,
    pub info: u32,
    pub hint: u32,
    /// In the order of `Kind`.
    pub syntax: [Style; 20],
    /// The first eight colors of a terminal, and then their bright versions.
    pub terminal: [u32; 16],
    pub terminal_background: u32,
    pub terminal_text: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
}

/// This editor's own theme, for as long as no other is chosen.
static OWN: Theme = Theme {
    id: "Tintwell Dark",
    label: "Tintwell Dark",
    light: false,
    high: false,
    background: 0x161922ff,
    panel: 0x1c202bff,
    border: 0x2b303eff,
    text: 0xd5dae6ff,
    muted: 0x8a93a8ff,
    selection: 0x4a6bf066,
    current_line: 0xffffff09,
    cursor: 0xa9c1ffff,
    line_number: 0x697288ff,
    button: 0x4460d8ff,
    button_text: 0xffffffff,
    button_hover: 0x5672ebff,
    search_match: 0xd0983866,
    hover: 0x282d3bff,
    hover_strong: 0x363d4fff,
    input: 0x12151dff,
    accent: 0x86a5ffff,
    error: 0xf26d6dff,
    warning: 0xe5b454ff,
    info: 0x5fa8f5ff,
    hint: 0x8a919cff,
    terminal_background: 0x12151dff,
    terminal_text: 0xd5dae6ff,
    syntax: [
        Style { color: 0xd5dae6ff, bold: false, italic: false },
        Style { color: 0x76809aff, bold: false, italic: false },
        Style { color: 0xa5d6a0ff, bold: false, italic: false },
        Style { color: 0xe0b878ff, bold: false, italic: false },
        Style { color: 0xef9a9aff, bold: false, italic: false },
        Style { color: 0xf0b27aff, bold: false, italic: false },
        Style { color: 0xf0b27aff, bold: false, italic: false },
        Style { color: 0xc4a0f5ff, bold: false, italic: false },
        Style { color: 0x86a5ffff, bold: false, italic: false },
        Style { color: 0x7cc7f0ff, bold: false, italic: false },
        Style { color: 0x74d3c4ff, bold: false, italic: false },
        Style { color: 0xd5dae6ff, bold: false, italic: false },
        Style { color: 0x86a5ffff, bold: false, italic: false },
        Style { color: 0xa9c1ffff, bold: false, italic: false },
        Style { color: 0x86a5ffff, bold: true, italic: false },
        Style { color: 0xe6eaf4ff, bold: true, italic: false },
        Style { color: 0xd5dae6ff, bold: false, italic: true },
        Style { color: 0x86a5ffff, bold: false, italic: false },
        Style { color: 0xa5d6a0ff, bold: false, italic: false },
        Style { color: 0xef8a8aff, bold: false, italic: false },
    ],
    terminal: [
        0x2b303eff, 0xf26d6dff, 0x7fc77fff, 0xe5b454ff, 0x5fa8f5ff, 0xc58af0ff, 0x56c2c9ff, 0xc9ccd1ff,
        0x6b7079ff, 0xff8a8aff, 0x9be09bff, 0xf5cd78ff, 0x86c1ffff, 0xd9a8ffff, 0x7bdde3ff, 0xf2f3f5ff,
    ],
};

thread_local! {
    /// Windows are only drawn on one thread.
    static CURRENT: Cell<&'static Theme> = const { Cell::new(&OWN) };
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
}

pub fn current() -> &'static Theme {
    CURRENT.get()
}

pub fn set_current(theme: &'static Theme) {
    CURRENT.set(theme);
}

/// All themes: this editor's own and those of VS Code.
pub fn all() -> impl Iterator<Item = &'static Theme> {
    std::iter::once(&OWN).chain(THEMES)
}

/// Finds a theme by VS Code's name for it.
pub fn find(id: &str) -> Option<&'static Theme> {
    // The editor's own had another name once.
    let id = if id == "Text Editor Dark" { OWN.id } else { id };
    all().find(|t| t.id == id)
}

pub fn background() -> Rgba {
    rgba(current().background)
}
/// Behind menus, tabs, lists and the file tree.
pub fn panel() -> Rgba {
    rgba(current().panel)
}
pub fn border() -> Rgba {
    rgba(current().border)
}
pub fn text() -> Rgba {
    rgba(current().text)
}
pub fn muted() -> Rgba {
    rgba(current().muted)
}
pub fn selection() -> Rgba {
    rgba(current().selection)
}
pub fn current_line() -> Rgba {
    rgba(current().current_line)
}
pub fn cursor() -> Rgba {
    rgba(current().cursor)
}
pub fn line_number() -> Rgba {
    rgba(current().line_number)
}
pub fn button() -> Rgba {
    rgba(current().button)
}
/// For text on `button` and `danger`.
pub fn button_text() -> Rgba {
    rgba(current().button_text)
}
pub fn button_hover() -> Rgba {
    rgba(current().button_hover)
}
pub fn search_match() -> Rgba {
    rgba(current().search_match)
}
pub fn hover() -> Rgba {
    rgba(current().hover)
}
pub fn hover_strong() -> Rgba {
    rgba(current().hover_strong)
}
pub fn input() -> Rgba {
    rgba(current().input)
}
pub fn accent() -> Rgba {
    rgba(current().accent)
}
pub fn danger() -> Rgba {
    rgba(0x9c3b36ff)
}
/// Over everything behind a question.
pub fn shade() -> Rgba {
    rgba(0x00000080)
}

pub fn severity(severity: Severity) -> Rgba {
    let theme = current();
    rgba(match severity {
        Severity::Error => theme.error,
        Severity::Warning => theme.warning,
        Severity::Info => theme.info,
        Severity::Hint => theme.hint,
    })
}

pub fn style(kind: Kind) -> Style {
    current().syntax[kind as usize]
}

pub fn syntax(kind: Kind) -> Rgba {
    rgba(style(kind).color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_are_those_of_vs_code() {
        assert_eq!(THEMES.len(), 19);
        let mut ids: Vec<_> = all().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 20);
        // Known colors, which also shows that the generator's order of kinds is right.
        let dark = find("Dark+").unwrap();
        let color = |theme: &Theme, kind: Kind| theme.syntax[kind as usize].color >> 8;
        assert_eq!((dark.background >> 8, dark.text >> 8), (0x1e1e1e, 0xd4d4d4));
        let known = [
            (Kind::Comment, 0x6a9955),
            (Kind::String, 0xce9178),
            (Kind::Number, 0xb5cea8),
            (Kind::Constant, 0x4fc1ff),
            (Kind::Keyword, 0xc586c0),
            (Kind::Storage, 0x569cd6),
            (Kind::Function, 0xdcdcaa),
            (Kind::Type, 0x4ec9b0),
            (Kind::Variable, 0x9cdcfe),
            (Kind::Tag, 0x569cd6),
            (Kind::Deleted, 0xce9178),
        ];
        for (kind, wanted) in known {
            assert_eq!(color(dark, kind), wanted, "{kind:?}");
        }
        let monokai = find("Monokai").unwrap();
        assert_eq!((monokai.background >> 8, color(monokai, Kind::Keyword)), (0x272822, 0xf92672));
        assert!(monokai.syntax[Kind::Storage as usize].italic);
        assert!(find("Solarized Light").unwrap().light && !find("Solarized Dark").unwrap().light);
        assert_eq!(Kind::Deleted as usize + 1, dark.syntax.len(), "one style for each kind");
    }
}
