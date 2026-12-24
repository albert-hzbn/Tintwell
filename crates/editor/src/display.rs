//! How a line looks compared with its text, such as tabs that take the space of several letters.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// Longer lines are cut on screen, since shaping them would stall every frame. Editing them works.
const MAX_BYTES: usize = 20_000;

/// One line as drawn: tabs become spaces, and control characters become visible.
/// All offsets are bytes, within the line or within the displayed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayLine {
    pub text: String,
    /// `(line offset, display offset)` after each character that is drawn differently.
    shifts: Vec<(usize, usize)>,
    len: usize,
}

impl DisplayLine {
    /// `line` must not contain its line break.
    pub fn new(line: &str, tab_size: usize) -> Self {
        let mut end = line.len().min(MAX_BYTES);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        let line = &line[..end];
        let mut text = String::with_capacity(line.len());
        let mut shifts = vec![];
        let mut column = 0;
        for (at, c) in line.char_indices() {
            match c {
                '\t' => {
                    let width = tab_size - column % tab_size;
                    text.extend(std::iter::repeat_n(' ', width));
                    column += width;
                    shifts.push((at + 1, text.len()));
                }
                // The Unicode pictures for control characters, so that they are not invisible.
                '\0'..='\x1f' => {
                    text.push(char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}'));
                    column += 1;
                    shifts.push((at + 1, text.len()));
                }
                _ => {
                    text.push(c);
                    column += 1;
                }
            }
        }
        DisplayLine { text, shifts, len: line.len() }
    }

    /// Hides what the line says, for passwords.
    pub fn masked(line: &str) -> Self {
        let mut shifts = vec![];
        let mut text = String::new();
        for (at, c) in line.char_indices() {
            text.push('•');
            shifts.push((at + c.len_utf8(), text.len()));
        }
        DisplayLine { text, shifts, len: line.len() }
    }

    pub fn to_display(&self, offset: usize) -> usize {
        let offset = offset.min(self.len);
        let index = self.shifts.partition_point(|(line, _)| *line <= offset);
        let (line, display) = index.checked_sub(1).map_or((0, 0), |i| self.shifts[i]);
        display + (offset - line)
    }

    /// Positions inside a tab go to its nearer end.
    pub fn from_display(&self, display: usize) -> usize {
        let index = self.shifts.partition_point(|(_, d)| *d <= display);
        let (line, start) = index.checked_sub(1).map_or((0, 0), |i| self.shifts[i]);
        let offset = line + (display - start);
        match self.shifts.get(index) {
            Some(&(next, end)) if offset >= next => {
                // The shifted character is one byte long and drawn from `begin` to `end`.
                let begin = start + (next - 1 - line);
                if display - begin < (end - begin).div_ceil(2) { next - 1 } else { next }
            }
            _ => offset.min(self.len),
        }
    }

    /// The start of the letter before a place in the displayed text.
    pub fn before(&self, display: usize) -> usize {
        self.text[..display].grapheme_indices(true).next_back().map_or(0, |(at, _)| at)
    }

    pub fn range_to_display(&self, range: Range<usize>) -> Range<usize> {
        self.to_display(range.start)..self.to_display(range.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_align_and_map_both_ways() {
        let line = DisplayLine::new("a\tb\té\x07!", 4);
        assert_eq!(line.text, "a   b   é␇!");
        for (offset, display) in [(0, 0), (1, 1), (2, 4), (3, 5), (4, 8), (6, 10), (7, 13), (8, 14)] {
            assert_eq!(line.to_display(offset), display, "offset {offset}");
            assert_eq!(line.from_display(display), offset, "display {display}");
        }
        assert_eq!(line.from_display(2), 1, "nearer the start of the tab");
        assert_eq!(line.from_display(3), 2, "nearer its end");
    }

    #[test]
    fn passwords_are_hidden() {
        let line = DisplayLine::masked("aé!");
        assert_eq!(line.text, "•••");
        for (offset, display) in [(0, 0), (1, 3), (3, 6), (4, 9)] {
            assert_eq!((line.to_display(offset), line.from_display(display)), (display, offset));
        }
    }

    #[test]
    fn long_lines_are_cut_between_characters() {
        let line = DisplayLine::new(&"é".repeat(20_001), 4);
        assert_eq!(line.text.len(), MAX_BYTES);
        assert_eq!(line.to_display(usize::MAX), MAX_BYTES);
    }
}
