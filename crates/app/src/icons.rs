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
pub const RIGHT: &[u8] = include_bytes!("../icons/right.svg");
pub const DOWN: &[u8] = include_bytes!("../icons/down.svg");
/// The editor's own sign, a drop of ink.
pub const MARK: &[u8] = include_bytes!("../icons/mark.svg");

const CODE: &[u8] = include_bytes!("../icons/code.svg");
const DATA: &[u8] = include_bytes!("../icons/data.svg");
const WORDS: &[u8] = include_bytes!("../icons/words.svg");
const IMAGE: &[u8] = include_bytes!("../icons/image.svg");
const VIDEO: &[u8] = include_bytes!("../icons/video.svg");
const SHELL: &[u8] = include_bytes!("../icons/shell.svg");
const TABLE: &[u8] = include_bytes!("../icons/table.svg");
const BOOK: &[u8] = include_bytes!("../icons/book.svg");
const LOCK: &[u8] = include_bytes!("../icons/lock.svg");
pub const BRANCH: &[u8] = include_bytes!("../icons/branch.svg");
const ATOM: &[u8] = include_bytes!("../icons/atom.svg");

pub fn icon(drawing: &[u8], size: Pixels, color: Rgba) -> Svg {
    svg().data(drawing).flex_none().size(size).text_color(color)
}

/// The drawing for a file, and a color that tells kinds of files apart, from those of the theme.
pub fn of_file(path: &Path) -> (&'static [u8], Rgba) {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
    let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
    match extension {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "jxl" | "bmp" | "ico" | "tiff"
        | "svg" => return (IMAGE, theme::syntax(Kind::Keyword)),
        "mp4" | "m4v" | "mkv" | "mov" | "webm" | "3gp" => return (VIDEO, theme::syntax(Kind::Keyword)),
        "pdf" => return (BOOK, theme::severity(crate::problem::Severity::Error)),
        "ipynb" => return (BOOK, theme::syntax(Kind::Constant)),
        "csv" | "tsv" => return (TABLE, theme::syntax(Kind::String)),
        "lock" | "pem" | "key" | "crt" => return (LOCK, theme::muted()),
        "cif" | "xyz" | "pdb" | "vasp" | "cube" | "xsf" | "afproject" | "vtk" | "vtu" | "vtp" | "vti"
        | "vtr" | "vts" | "vtm" | "pvd" => return (ATOM, theme::syntax(Kind::Type)),
        _ => {}
    }
    if matches!(stem, "poscar" | "contcar" | "xdatcar" | "incar" | "kpoints" | "chgcar" | "outcar") {
        return (ATOM, theme::syntax(Kind::Type));
    }
    if name.starts_with(".git") {
        return (BRANCH, theme::muted());
    }
    match file::language(path) {
        "plaintext" if extension == "txt" => (WORDS, theme::muted()),
        "plaintext" => (FILE, theme::muted()),
        "ignore" | "log" => (WORDS, theme::muted()),
        "markdown" | "restructuredtext" | "latex" | "typst" => (WORDS, theme::accent()),
        "json" | "jsonc" | "toml" | "yaml" | "ini" | "dotenv" | "xml" => (DATA, theme::syntax(Kind::Number)),
        "shellscript" | "powershell" | "bat" => (SHELL, theme::syntax(Kind::String)),
        "html" | "css" | "scss" | "less" => (CODE, theme::syntax(Kind::String)),
        _ => (CODE, theme::syntax(Kind::Type)),
    }
}

/// The same for something that was open before. Whether it is a folder is guessed from its name, since asking a
/// slow disk would take time.
pub fn of_recent(path: &Path) -> (&'static [u8], Rgba) {
    match of_file(path) {
        (FILE, _) if path.extension().is_none() => (FOLDER, theme::accent()),
        known => known,
    }
}

/// What buttons that close something show.
pub fn close_icon() -> Svg {
    icon(CLOSE, theme::scaled(14.), theme::muted())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_told_apart() {
        let drawing = |name: &str| of_file(Path::new(name)).0;
        let expected = [
            ("a.rs", CODE),
            ("A.PNG", IMAGE),
            ("b.json", DATA),
            ("README.md", WORDS),
            ("Cargo.lock", LOCK),
            ("run.sh", SHELL),
            ("POSCAR", ATOM),
            (".gitignore", BRANCH),
            ("strange", FILE),
        ];
        for (name, wanted) in expected {
            assert!(drawing(name) == wanted, "{name}");
        }
    }
}
