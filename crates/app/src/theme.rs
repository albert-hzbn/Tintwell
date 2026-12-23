use exthost::Severity;
use gpui::{Rgba, rgb, rgba};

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
pub fn input() -> Rgba {
    rgb(0x18191b)
}
pub fn accent() -> Rgba {
    rgb(0x5b9bf0)
}
