//! What is wrong with a text, and how serious messages are.

use text::Utf16Position;

/// The most serious comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

/// A problem in a part of a text.
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub start: Utf16Position,
    pub end: Utf16Position,
}
