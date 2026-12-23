//! Places as lines and columns, in letters and in UTF-16 units.

use crate::Snapshot;

/// Zero-based line and UTF-16 column, as used by LSP and (one-based) by VS Code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Utf16Position {
    pub line: usize,
    pub column: usize,
}

impl Snapshot {
    /// Converts a byte offset. The offset must be on a character boundary within the text.
    pub fn byte_to_utf16(&self, byte: usize) -> Utf16Position {
        let rope = &self.rope;
        let char = rope.byte_to_char(byte);
        let line = rope.char_to_line(char);
        let start = rope.line_to_char(line);
        Utf16Position { line, column: rope.char_to_utf16_cu(char) - rope.char_to_utf16_cu(start) }
    }

    /// Converts to a byte offset, clamping lines and columns that are past the end.
    /// A column inside a surrogate pair moves to the start of that character.
    pub fn utf16_to_byte(&self, position: Utf16Position) -> usize {
        let rope = &self.rope;
        if position.line >= rope.len_lines() {
            return rope.len_bytes();
        }
        let start = rope.line_to_char(position.line);
        let line = rope.line(position.line);
        let mut content = line.len_chars();
        while content > 0 && matches!(line.char(content - 1), '\n' | '\r') {
            content -= 1;
        }
        let column = position.column.min(line.char_to_utf16_cu(content));
        rope.char_to_byte(start + line.utf16_cu_to_char(column))
    }
}
