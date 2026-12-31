//! Which blocks a line is in, known from how far lines are indented, and their first lines at the top of the view.

use gpui::{App, Bounds, Pixels, ShapedLine, TextAlign, Window, fill, point, px, size};
use text::Snapshot;

use super::EditorView;
use crate::theme;

/// Lines above that are looked at, which keeps typing fast in files with very long blocks.
const FAR: usize = 1_000;
/// Headers above the text.
pub(super) const MOST: usize = 5;

/// The columns before the first letter, and that letter. An empty line has none.
pub(super) fn start_of(line: impl Iterator<Item = char>, tab_size: usize) -> Option<(usize, char)> {
    let mut width = 0;
    for c in line {
        match c {
            ' ' => width += 1,
            '\t' => width += tab_size - width % tab_size,
            c if c.is_whitespace() => return None,
            c => return Some((width, c)),
        }
    }
    None
}

/// Comments, attributes and the like are not what a block starts with.
fn is_aside(first: char, line: impl FnOnce() -> String) -> bool {
    match first {
        '#' => !line().trim_end().ends_with('{'),
        first => matches!(first, '/' | '*'),
    }
}

/// The first lines of the blocks around a line, the outermost first.
pub(super) fn around(text: &Snapshot, line: usize, tab_size: usize) -> Vec<usize> {
    let (rope, tab_size) = (text.rope(), tab_size.max(1));
    // An empty line belongs to what comes next.
    let mut next = rope.lines_at(line).take(20).filter_map(|line| start_of(line.chars(), tab_size));
    let Some((mut limit, _)) = next.next() else { return vec![] };
    let mut found = vec![];
    let mut above = rope.lines_at(line).reversed();
    for back in 1..=line.min(FAR) {
        if limit == 0 {
            break;
        }
        let Some(content) = above.next() else { break };
        let Some((width, first)) = start_of(content.chars(), tab_size) else { continue };
        if width >= limit || is_aside(first, || content.to_string()) {
            continue;
        }
        if matches!(first, ')' | ']') {
            // The end of a first line that was too long for one line, which starts in the same column.
            limit = width + 1;
        } else {
            found.push(line - back);
            limit = width;
        }
    }
    found.reverse();
    found
}

/// The first line of a block, as it is drawn above the text.
pub(super) struct Header {
    pub line: usize,
    pub text: ShapedLine,
    pub number: Option<ShapedLine>,
}

impl EditorView {
    fn has_blocks(&self) -> bool {
        !self.single_line && !self.is_cell && self.language != "plaintext"
    }

    /// The first lines of the blocks that the cursor is in.
    pub(super) fn cursor_blocks(&mut self) -> &[usize] {
        let text = self.editor.snapshot();
        let line = text.rope().byte_to_line(self.editor.newest().head);
        let now = (text.version(), line, self.editor.tab_size);
        if self.blocks.0 != Some(now) {
            let found = if self.has_blocks() { around(&text, line, self.editor.tab_size) } else { vec![] };
            self.blocks = (Some(now), found);
        }
        &self.blocks.1
    }

    /// What the cursor is in: the lines, and what they say.
    pub fn path_of_cursor(&mut self) -> Vec<(usize, String)> {
        let text = self.editor.snapshot();
        let words = |line: usize| {
            let content = text.rope().line(line).chars().take(200).collect::<String>();
            content.trim().trim_end_matches(['{', '(', '[', ':', '=', '>', '-', ' ']).to_owned()
        };
        let lines = self.cursor_blocks().iter();
        lines.map(|line| (*line, words(*line))).filter(|(_, words)| !words.is_empty()).collect()
    }

    /// The first lines that are above the view, of the blocks at its top.
    pub(super) fn lines_of_headers(&self) -> Vec<usize> {
        if !self.looks.headers || self.wrap_width.is_some() || !self.has_blocks() {
            return vec![];
        }
        let text = self.editor.snapshot();
        // Headers hide lines too, and what counts is the first line that can be seen.
        let mut shown = vec![];
        for hidden in 0..=MOST {
            let line = self.folds.hidden.line(self.top_row().ceil() as usize + hidden);
            if line >= text.rope().len_lines() {
                break;
            }
            shown = around(&text, line, self.editor.tab_size);
            if shown.len() <= hidden {
                break;
            }
        }
        shown.truncate(MOST);
        shown
    }

    /// Lines at the top and bottom of the view that the cursor stays away from.
    pub(super) fn margins(&mut self, rows: f64) -> (f64, f64) {
        // The mouse can only point at what is shown already.
        if self.drag.is_some() {
            return (0., 0.);
        }
        let headers = if self.looks.headers && self.wrap_width.is_none() {
            self.cursor_blocks().len().min(MOST)
        } else {
            0
        };
        let most = ((rows - 1.) / 2.).max(0.).floor();
        let margin = self.looks.margin as f64;
        (margin.max(headers as f64).min(most), margin.min(most))
    }

    /// The header at this height in the window.
    pub(super) fn header_at(&self, y: Pixels) -> Option<usize> {
        let drawn = self.drawn.as_ref()?;
        let row = (y - drawn.bounds.top()) / self.line_height();
        if row < 0. { None } else { drawn.headers.get(row as usize).copied() }
    }
}

/// Draws headers over the first rows. `origin` is where text starts.
pub(super) fn paint(
    headers: &[Header],
    area: Bounds<Pixels>,
    line_height: Pixels,
    (origin, text_left, numbers_right): (Pixels, Pixels, Pixels),
    window: &mut Window,
    cx: &mut App,
) {
    if headers.is_empty() {
        return;
    }
    let height = line_height * headers.len() as f32;
    let ground = Bounds::new(area.origin, size(area.size.width, height));
    window.paint_quad(fill(ground, theme::background()));
    let edge = Bounds::new(point(area.left(), area.top() + height), size(area.size.width, px(1.)));
    window.paint_quad(fill(edge, theme::border()));
    for (row, header) in headers.iter().enumerate() {
        let y = area.top() + line_height * row as f32;
        if let Some(number) = &header.number {
            let at = point(numbers_right - number.width(), y);
            let _ = number.paint(at, line_height, TextAlign::Left, None, window, cx);
        }
        let words = Bounds::from_corners(point(text_left, y), point(area.right(), y + line_height));
        window.with_content_mask(Some(gpui::ContentMask { bounds: words }), |window| {
            let _ = header.text.paint(point(origin, y), line_height, TextAlign::Left, None, window, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use text::Buffer;

    use super::around;

    fn of(text: &str, line: usize) -> Vec<usize> {
        around(&Buffer::new(text).snapshot(), line, 4)
    }

    #[test]
    fn blocks_are_known_by_their_indentation() {
        let code = "mod a {\n    // Why.\n    fn b(\n        c: u8,\n    ) {\n\n        if c {\n            d();\n        }\n    }\n}\n";
        assert_eq!(of(code, 7), [0, 2, 6], "a long first line counts from its start");
        assert_eq!(of(code, 5), [0, 2], "an empty line is in the block of the next");
        assert_eq!(of(code, 0), [] as [usize; 0]);
        assert_eq!(of(code, 10), [] as [usize; 0]);
        assert_eq!(of("class A:\n\tdef b():\n#if x\n\t\tc\n", 3), [0, 1], "tabs, and no directives");
        assert_eq!(of("", 0), [] as [usize; 0]);
    }
}
