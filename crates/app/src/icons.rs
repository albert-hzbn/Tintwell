//! Small drawings in one color, and which one a file gets.

use std::path::Path;

use gpui::{Pixels, Rgba, Styled, Svg, svg};
use syntax::Kind;

use crate::{file, theme};

pub const FOLDER: &[u8] = include_bytes!("../icons/folder.svg");
pub const OPEN_FOLDER: &[u8] = include_bytes!("../icons/folder-open.svg");
pub const FILE: &[u8] = include_bytes!("../icons/file.svg");
pub const CLOSE: &[u8] = include_bytes!("../icons/close.svg");
pub const PLUS: &[u8] = include_bytes!("../icons/plus.svg");
pub const REFRESH: &[u8] = include_bytes!("../icons/refresh.svg");
pub const EYE: &[u8] = include_bytes!("../icons/eye.svg");
pub const EYE_OFF: &[u8] = include_bytes!("../icons/eye-off.svg");
/// The editor's own sign, a drop of ink.
pub const MARK: &[u8] = include_bytes!("../icons/mark.svg");

pub fn icon(drawing: &[u8], size: Pixels, color: Rgba) -> Svg {
    svg().data(drawing).flex_none().size(size).text_color(color)
}

/// A color that tells kinds of files apart, from those of the theme.
pub fn file_color(path: &Path) -> Rgba {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "jxl" | "bmp" | "ico" | "tiff"
        | "svg" | "mp4" | "mkv" | "mov" | "webm" => return theme::syntax(Kind::Keyword),
        "pdf" => return theme::danger(),
        _ => {}
    }
    match file::language(path) {
        "plaintext" | "ignore" | "log" => theme::muted(),
        "markdown" | "restructuredtext" | "latex" => theme::accent(),
        "json" | "jsonc" | "toml" | "yaml" | "ini" | "dotenv" | "xml" | "csv" => theme::syntax(Kind::Number),
        "html" | "css" | "scss" | "less" => theme::syntax(Kind::String),
        _ => theme::syntax(Kind::Type),
    }
}

/// What buttons that close something show.
pub fn close_icon() -> Svg {
    icon(CLOSE, theme::scaled(14.), theme::muted())
}
