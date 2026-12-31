//! Fonts, and the colors of the chosen theme.

mod own;

use std::cell::{Cell, RefCell};

use gpui::{App, Font, FontFeatures, Pixels, Rgba, TextRun, WindowTextSystem, font, px, rgba};
use syntax::Kind;

use self::own::OWN;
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
    /// For everything around them. Without a name, it is that of the system.
    pub window_family: String,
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
            window_family: String::new(),
            window_size: WINDOW_FONT_SIZE,
            line_height: LINE_HEIGHT,
            ligatures: true,
        }
    }
}

/// Uses these fonts from now on, except for those whose letters cannot be drawn.
pub fn set_fonts(mut fonts: Fonts, cx: &App) {
    let shaping = WindowTextSystem::new(cx.text_system().clone());
    if has_colored_letters(&fonts.family, &shaping) {
        fonts.family = FONT.into();
    }
    if !fonts.window_family.is_empty() && has_colored_letters(&fonts.window_family, &shaping) {
        fonts.window_family.clear();
    }
    FONTS.set(Some(fonts));
}

/// Whether a font has signs in colors, such as emoji. GPUI fails when it draws plain letters of such a font.
pub fn has_colored_letters(family: &str, system: &WindowTextSystem) -> bool {
    let run = TextRun { len: 1, font: font(family.to_owned()), ..TextRun::default() };
    let line = system.layout_line("a", px(14.), &[run], None);
    line.runs.iter().flat_map(|run| run.glyphs.iter()).any(|glyph| glyph.is_emoji)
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

/// The font for everything around the text.
pub fn window_font() -> Font {
    let family = fonts(|f| f.window_family.clone());
    if family.is_empty() { font(SYSTEM_FONT.get()) } else { font(family) }
}

/// Finds a font for menus and lists on systems where GPUI only knows the name of one that few people have.
pub fn use_system_font(cx: &App) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let installed = cx.text_system().all_font_names();
    let usual = [
        "IBM Plex Sans",
        "Adwaita Sans",
        "Inter",
        "Cantarell",
        "Ubuntu",
        "Noto Sans",
        "Open Sans",
        "DejaVu Sans",
        "Liberation Sans",
    ];
    if let Some(name) = usual.into_iter().find(|name| installed.iter().any(|other| other == name)) {
        SYSTEM_FONT.set(name);
    }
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

thread_local! {
    /// Windows are only drawn on one thread.
    static CURRENT: Cell<&'static Theme> = const { Cell::new(&OWN[0]) };
    /// The font of the system, for as long as no other is chosen.
    static SYSTEM_FONT: Cell<&'static str> = const { Cell::new(".SystemUIFont") };
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
}

pub fn current() -> &'static Theme {
    CURRENT.get()
}

pub fn set_current(theme: &'static Theme) {
    CURRENT.set(theme);
}

/// All themes: this editor's own, which come first, and those of VS Code.
pub fn all() -> impl Iterator<Item = &'static Theme> {
    OWN.iter().chain(THEMES)
}

/// Finds a theme by VS Code's name for it.
pub fn find(id: &str) -> Option<&'static Theme> {
    // The editor's own had another name once.
    let id = if id == "Text Editor Dark" { OWN[0].id } else { id };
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

/// The colors of a terminal suit the theme, and people know them from there.
pub fn added() -> Rgba {
    rgba(current().terminal[2])
}
pub fn changed() -> Rgba {
    rgba(current().terminal[4])
}
pub fn removed() -> Rgba {
    rgba(current().terminal[1])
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
        assert_eq!(ids.len(), 22);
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
