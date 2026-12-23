//! The colors of the terminal, from the theme.

use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};
use gpui::{Hsla, rgb};

use crate::theme;

/// Leaves out the opacity.
pub(super) fn from_theme(color: u32) -> Rgb {
    let [r, g, b, _] = color.to_be_bytes();
    Rgb { r, g, b }
}

const BACKGROUND: usize = NamedColor::Background as usize;

/// The color with an index in alacritty's table: 256 colors, then foreground, background and cursor.
pub(super) fn default_color(index: usize) -> Rgb {
    match index {
        0..16 => from_theme(theme::current().terminal[index]),
        16..232 => {
            let level = |n: usize| if n == 0 { 0 } else { (55 + 40 * n) as u8 };
            let index = index - 16;
            Rgb { r: level(index / 36), g: level(index / 6 % 6), b: level(index % 6) }
        }
        232..=255 => {
            let gray = (8 + 10 * (index - 232)) as u8;
            Rgb { r: gray, g: gray, b: gray }
        }
        BACKGROUND => from_theme(theme::current().terminal_background),
        // The dimmed versions of the first eight.
        259..267 => {
            let c = from_theme(theme::current().terminal[index - 259]);
            let dim = |v: u8| (v as u16 * 2 / 3) as u8;
            Rgb { r: dim(c.r), g: dim(c.g), b: dim(c.b) }
        }
        _ => from_theme(theme::current().terminal_text),
    }
}

pub(super) fn resolve(color: Color, bold: bool, table: &Colors) -> Hsla {
    let index = match color {
        Color::Spec(c) => return to_hsla(c),
        Color::Indexed(i) => i as usize,
        Color::Named(name) => name as usize,
    };
    // Programs expect bold to brighten the first eight colors.
    let index = if bold && index < 8 { index + 8 } else { index };
    to_hsla(table[index].unwrap_or_else(|| default_color(index)))
}

pub(super) fn to_hsla(c: Rgb) -> Hsla {
    rgb((c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_color_table_matches_xterm() {
        assert_eq!(default_color(16), from_theme(0x000000ff));
        assert_eq!(default_color(196), from_theme(0xff0000ff));
        assert_eq!(default_color(231), from_theme(0xffffffff));
        assert_eq!(default_color(255), from_theme(0xeeeeeeff));
    }
}
