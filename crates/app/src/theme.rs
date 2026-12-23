use exthost::Severity;
use gpui::{Rgba, rgb, rgba};
use syntax::Kind;

pub const FONT: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(windows) {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};
pub const FONT_SIZE: f32 = 14.;
pub const LINE_HEIGHT: f32 = 20.;

pub fn background() -> Rgba {
    rgb(0x1e1f22)
}
pub fn panel() -> Rgba {
    rgb(0x2b2d30)
}
pub fn border() -> Rgba {
    rgb(0x3c3f44)
}
pub fn text() -> Rgba {
    rgb(0xd4d6da)
}
pub fn muted() -> Rgba {
    rgb(0x7d828b)
}
pub fn selection() -> Rgba {
    rgba(0x3d6fb880)
}
pub fn current_line() -> Rgba {
    rgba(0xffffff0a)
}
pub fn cursor() -> Rgba {
    rgb(0xe8eaed)
}
pub fn button() -> Rgba {
    rgb(0x3a5f95)
}

pub fn button_hover() -> Rgba {
    rgb(0x4672b3)
}
pub fn danger() -> Rgba {
    rgb(0x9c3b36)
}

pub fn severity(severity: Severity) -> Rgba {
    match severity {
        Severity::Error => rgb(0xf26d6d),
        Severity::Warning => rgb(0xe5b454),
        Severity::Info => rgb(0x5fa8f5),
        Severity::Hint => rgb(0x8a919c),
    }
}

pub fn search_match() -> Rgba {
    rgba(0xc08a2e66)
}
pub fn hover() -> Rgba {
    rgb(0x3a3d42)
}
pub fn hover_strong() -> Rgba {
    rgb(0x4b4f56)
}
pub fn input() -> Rgba {
    rgb(0x18191b)
}
pub fn accent() -> Rgba {
    rgb(0x5b9bf0)
}

/// Over everything behind a question.
pub fn shade() -> Rgba {
    rgba(0x00000080)
}

/// Close to VS Code's dark theme.
pub fn syntax(kind: Kind) -> Rgba {
    match kind {
        Kind::Plain | Kind::Italic => text(),
        Kind::Comment => rgb(0x6f9f60),
        Kind::String => rgb(0xce9178),
        Kind::Escape => rgb(0xd7ba7d),
        Kind::Regex => rgb(0xd97a7a),
        Kind::Number | Kind::Inserted => rgb(0xb5cea8),
        Kind::Constant => rgb(0x4fc1ff),
        Kind::Keyword => rgb(0xc98ac4),
        Kind::Storage | Kind::Tag | Kind::Heading | Kind::Bold => rgb(0x64a5de),
        Kind::Function => rgb(0xdcdcaa),
        Kind::Type => rgb(0x4ec9b0),
        Kind::Variable | Kind::Attribute => rgb(0x9cdcfe),
        Kind::Link => rgb(0x5b9bf0),
        Kind::Deleted => rgb(0xe08a7a),
    }
}
