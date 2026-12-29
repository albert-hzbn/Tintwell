//! Applying thousands of edits in one pass, since looking up the place of each takes much longer.

use ropey::{Rope, RopeBuilder, iter::Chunks};

use super::{Change, Edit, EditError, Insertion, OpId, new_fragment, to_u32};
use crate::fragments::{Builder, Fragments};

/// Fewer edits than this are always applied one by one.
const MANY: usize = 64;
/// Bytes of a text that can be copied in the time that one edit takes.
const COPIED: usize = 2_000;
/// Fragments that can be passed in the time that one edit takes.
const PASSED: usize = 64;

/// Goes through a text from its start to its end.
pub(super) struct Walk<'a> {
    chunks: Chunks<'a>,
    rest: &'a str,
    at: usize,
}

impl<'a> Walk<'a> {
    pub(super) fn new(rope: &'a Rope) -> Self {
        Walk { chunks: rope.chunks(), rest: "", at: 0 }
    }

    /// Goes to a place in the text, and says whether a character starts there.
    pub(super) fn to(&mut self, end: usize, mut passed: impl FnMut(&str)) -> bool {
        while self.at < end {
            if self.rest.is_empty() {
                let Some(next) = self.chunks.next() else { return false };
                self.rest = next;
                continue;
            }
            let length = self.rest.len().min(end - self.at);
            let Some((part, rest)) = self.rest.split_at_checked(length) else { return false };
            passed(part);
            self.rest = rest;
            self.at += length;
        }
        true
    }
}

pub(super) fn are_many(edits: &[Edit]) -> bool {
    edits.len() > MANY
}

/// The text after sorted changes, if copying all of it is faster than changing it.
pub(super) fn rebuilt(rope: &Rope, changes: &[Change]) -> Option<Rope> {
    if !are_many(changes) || changes.len().saturating_mul(COPIED) < rope.len_bytes() {
        return None;
    }
    let mut new = RopeBuilder::new();
    let mut walk = Walk::new(rope);
    for change in changes {
        walk.to(change.range.start, |part| new.append(part));
        walk.to(change.range.end, |_| {});
        new.append(&change.text);
    }
    walk.to(rope.len_bytes(), |part| new.append(part));
    Some(new.finish())
}

/// What an operation did: its text, and the places it was put in and took away.
type Done = (String, Vec<Insertion>, Vec<(OpId, std::ops::Range<u32>)>);

/// Applies sorted edits to the fragments, with the same result as one by one from the last to the first. Nothing
/// happens if there are too few for this.
pub(super) fn apply(fragments: &mut Fragments, op: OpId, edits: &[Edit]) -> Option<Result<Done, EditError>> {
    if !are_many(edits) || edits.len().saturating_mul(PASSED) < fragments.len() {
        return None;
    }
    // The last edit comes first in the text of the operation.
    let mut text = String::with_capacity(edits.iter().map(|edit| edit.text.len()).sum());
    edits.iter().rev().for_each(|edit| text.push_str(&edit.text));
    let mut left = match to_u32(text.len()) {
        Ok(length) => length,
        Err(error) => return Some(Err(error)),
    };
    let (mut insertions, mut deletions) = (vec![], vec![]);
    let mut old = std::mem::replace(fragments, Fragments::new(None)).into_fragments();
    // The second half of a fragment that was split.
    let mut half = None;
    let mut new = Builder::default();
    let mut at = 0;
    // The last byte from before this operation.
    let mut before = None;
    for edit in edits {
        while at < edit.range.start {
            let mut fragment = half.take().or_else(|| old.next()).expect("validated range");
            if at + fragment.visible_len() > edit.range.start {
                half = Some(fragment.split_off((edit.range.start - at) as u32));
            }
            at += fragment.visible_len();
            before = Some((fragment.op, fragment.end() - 1));
            new.push(fragment);
        }
        if !edit.text.is_empty() {
            let range = left - edit.text.len() as u32..left;
            left = range.start;
            new.push(new_fragment(op, &range, true));
            insertions.push(Insertion { after: before, range });
        }
        while at < edit.range.end {
            let mut fragment = half.take().or_else(|| old.next()).expect("validated range");
            if fragment.visible {
                if at + fragment.visible_len() > edit.range.end {
                    half = Some(fragment.split_off((edit.range.end - at) as u32));
                }
                at += fragment.visible_len();
                deletions.push((fragment.op, fragment.offset..fragment.end()));
                fragment.deleted_by.push(op);
                fragment.visible = false;
            }
            before = Some((fragment.op, fragment.end() - 1));
            new.push(fragment);
        }
    }
    half.into_iter().chain(old).for_each(|fragment| new.push(fragment));
    *fragments = new.finish();
    // Overlays replay them in the order in which they are found one by one.
    insertions.reverse();
    Some(Ok((text, insertions, deletions)))
}
