//! Shows colors that are written in the text, such as `#86a5ff`, below their letters.

use std::ops::Range;

use gpui::{Bounds, PaintQuad, Rgba, fill, point, px, rgba, size};

use super::{
    EditorView,
    element::DrawnLine,
    guides::{Area, whole_lines},
};

/// Longer lines were not written by hand.
const LONGEST: usize = 5_000;

/// The colors in a line, and where they are written. Numbers of issues look like short ones.
fn colors_in(line: &str, with_short: bool) -> Vec<(Range<usize>, Rgba)> {
    let mut found = vec![];
    for (at, _) in line.match_indices('#') {
        let digits = line[at + 1..].bytes().take_while(u8::is_ascii_hexdigit).count();
        let end = at + 1 + digits;
        let goes_on = line[end..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
        let is_part = line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '&');
        if goes_on || is_part {
            continue;
        }
        let Ok(value) = u32::from_str_radix(&line[at + 1..end], 16) else { continue };
        // Each digit counts twice in the short way.
        let long = |value: u32, digits: u32| {
            (0..digits).rev().fold(0, |all, digit| (all << 8) | (((value >> (4 * digit)) & 0xf) * 0x11))
        };
        let color = match digits {
            6 => value << 8 | 0xff,
            8 => value,
            3 if with_short => long(value, 3) << 8 | 0xff,
            4 if with_short => long(value, 4),
            _ => continue,
        };
        found.push((at..end, rgba(color)));
    }
    found
}

impl EditorView {
    pub(super) fn color_marks(&self, lines: &[DrawnLine], area: &Area) -> Vec<PaintQuad> {
        let mut quads = vec![];
        if !self.looks.color_marks {
            return quads;
        }
        let with_short = matches!(self.language, "css" | "scss" | "less" | "html" | "svelte" | "vue");
        for (start, content) in whole_lines(&self.editor.snapshot(), lines) {
            if content.len() > LONGEST {
                continue;
            }
            for (range, color) in colors_in(&content, with_short) {
                let (from, to) = (start + range.start, start + range.end);
                // Of a wrapped line, the row where it starts.
                let row = lines.partition_point(|line| line.start() <= from).saturating_sub(1);
                let (left, right) = (lines[row].x(from), lines[row].x(to));
                let place = point(area.origin + left, area.y(row) + area.line_height - px(3.));
                quads.push(fill(Bounds::new(place, size(right - left, px(3.))), color).corner_radii(px(1.)));
            }
        }
        quads
    }
}

#[cfg(test)]
mod tests {
    use gpui::rgba;

    use super::colors_in;

    #[test]
    fn colors_are_told_from_other_numbers() {
        assert_eq!(colors_in("a: #86a5ff;", false), [(3..10, rgba(0x86a5ffff))]);
        assert_eq!(colors_in("\"#86a5ff80\"", false), [(1..10, rgba(0x86a5ff80))]);
        assert_eq!(colors_in("#1af #12", true), [(0..4, rgba(0x11aaffff))]);
        for other in ["#123 is fixed", "x#86a5ff", "&#123456;", "#86a5fg", "#86a5ff_a", "#", "ä#ö"] {
            assert_eq!(colors_in(other, false), [], "{other}");
        }
    }
}
