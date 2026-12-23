//! Problems and matches that are marked in the text.

use std::ops::Range;

use editor::Selection;
use gpui::Context;
use text::{Anchor, Bias};

use super::EditorView;
use crate::problem::{Diagnostic, Severity};

pub(super) struct Mark {
    owner: String,
    start: Anchor,
    end: Anchor,
    pub(super) severity: Severity,
    message: String,
}

impl EditorView {
    /// Marks search matches, which must be valid in the current text.
    pub fn set_matches(&mut self, matches: Vec<Range<usize>>, cx: &mut Context<Self>) {
        self.matches = matches;
        cx.notify();
    }

    pub fn matches(&self) -> &[Range<usize>] {
        &self.matches
    }

    /// Selects a range and scrolls to it.
    pub fn show(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.update(cx, |e| {
            e.select(vec![Selection::new(range.start, range.end)]);
            vec![]
        });
    }

    /// The nearest diagnostic after the cursor, or before it, starting over at the end.
    pub fn next_problem(&mut self, forward: bool) -> Option<Range<usize>> {
        self.resolve_marks();
        let here = self.editor.newest().range().start;
        let mut ranges = self.mark_ranges.1.clone();
        ranges.sort_by_key(|r| (r.start, r.end));
        let found = if forward {
            ranges.iter().find(|r| r.start > here).or(ranges.first())
        } else {
            ranges.iter().rfind(|r| r.start < here).or(ranges.last())
        };
        found.cloned()
    }

    pub fn has_problems(&self) -> bool {
        !self.marks.is_empty()
    }

    /// Replaces the diagnostics that one source reported.
    pub fn set_diagnostics(&mut self, owner: &str, diagnostics: &[Diagnostic], cx: &mut Context<Self>) {
        self.marks.retain(|m| m.owner != owner);
        let text = self.editor.snapshot();
        for d in diagnostics {
            let start = text.utf16_to_byte(d.start);
            let end = text.utf16_to_byte(d.end).max(start);
            let anchors = self
                .editor
                .anchor(start, Bias::Right)
                .and_then(|s| Ok((s, self.editor.anchor(end, Bias::Left)?)));
            if let Ok((start, end)) = anchors {
                let message = d.message.clone();
                self.marks.push(Mark { owner: owner.into(), start, end, severity: d.severity, message });
            }
        }
        self.mark_ranges.0 = u64::MAX;
        cx.notify();
    }

    pub fn clear_diagnostics(&mut self, cx: &mut Context<Self>) {
        self.marks.clear();
        self.mark_ranges.0 = u64::MAX;
        cx.notify();
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.marks.iter().filter(|m| m.severity == severity).count()
    }

    /// The most serious diagnostic at the cursor.
    pub fn message_at_cursor(&mut self) -> Option<(Severity, String)> {
        let head = self.editor.newest().head;
        self.resolve_marks();
        let here =
            self.marks.iter().zip(&self.mark_ranges.1).filter(|(_, r)| r.start <= head && head <= r.end);
        let worst = here.min_by_key(|(m, _)| m.severity as u8)?.0;
        Some((worst.severity, worst.message.clone()))
    }

    pub(super) fn resolve_marks(&mut self) {
        let version = self.editor.buffer().version();
        if self.mark_ranges.0 != version {
            let anchors: Vec<_> = self.marks.iter().flat_map(|m| [m.start, m.end]).collect();
            let offsets = self.editor.buffer().resolve(&anchors);
            self.mark_ranges = (version, offsets.chunks(2).map(|o| o[0]..o[1].max(o[0])).collect());
        }
    }
}
