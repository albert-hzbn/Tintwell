//! Copies that somebody else edits, and taking their changes over.

use std::sync::Arc;

use super::{
    Buffer, Change, Conflict, ConflictKind, InsertedText, MergeError, OpId, Operation, new_fragment,
};

impl Buffer {
    /// Creates an overlay that can be edited freely without affecting this buffer.
    pub fn fork(&mut self) -> Buffer {
        self.open = false;
        let mut overlay = self.clone();
        overlay.redo.clear();
        overlay.forked_from = Some(self.ops.iter().map(|o| o.undone).collect());
        overlay
    }

    /// Replays an overlay's operations here, keeping their authors, so that each can still be
    /// undone separately. Nothing changes on error. To accept despite conflicts, pass `force`.
    pub fn merge(&mut self, overlay: &Buffer, force: bool) -> Result<Vec<Change>, MergeError> {
        let fork = match &overlay.forked_from {
            Some(fork) if overlay.family == self.family && fork.len() <= self.ops.len() => fork,
            _ => return Err(MergeError::Unrelated),
        };
        let unchanged = |ops: &[Arc<Operation>]| ops.iter().zip(fork).all(|(op, was)| op.undone == *was);
        if !unchanged(&self.ops) || !unchanged(&overlay.ops) {
            return Err(MergeError::HistoryDiverged);
        }
        let base = fork.len() as u32;
        let shift = self.ops.len() as u32 - base;
        let map = |op: OpId| if op.0 < base { op } else { OpId(op.0 + shift) };

        let mut merged = self.clone();
        for op in &overlay.ops[base as usize..] {
            merged.replay(op, &map);
        }
        if !force {
            let conflicts = merged.merge_conflicts(base, base + shift);
            if !conflicts.is_empty() {
                return Err(MergeError::Conflicts(conflicts));
            }
        }
        // Replayed text is hidden until visibility is recomputed.
        let changes = merged.set_undone(&[], false);
        *self = merged;
        Ok(changes)
    }

    /// Adds another buffer's operation, leaving visibility stale for the caller to recompute.
    fn replay(&mut self, source: &Operation, map: &impl Fn(OpId) -> OpId) {
        let id = self.next_op();
        let mut op = source.clone();
        for insertion in &mut op.insertions {
            insertion.after = insertion.after.map(|(op, offset)| (map(op), offset));
            let at = match insertion.after {
                Some((op, offset)) => {
                    self.fragments.split_after(op, offset).expect("replayed in causal order").0
                }
                None => self.fragments.start(),
            };
            self.fragments.insert(at, new_fragment(id, &insertion.range, false));
        }
        for (target, range) in &mut op.deletions {
            *target = map(*target);
            if range.end < self.op_len(*target) {
                self.fragments.split_before(*target, range.end);
            }
            let mut offset = range.start;
            while offset < range.end {
                let (at, _) = self.fragments.split_before(*target, offset).expect("replayed in causal order");
                self.fragments.update(at, |f| {
                    f.deleted_by.push(id);
                    offset = f.end();
                });
            }
        }
        self.ops.push(Arc::new(op));
    }

    fn op_len(&self, op: OpId) -> u32 {
        match &self.ops[op.0 as usize].text {
            InsertedText::Original(rope) => rope.len_bytes() as u32,
            InsertedText::Typed(text) => text.len() as u32,
        }
    }

    /// Compares operations made here since the fork (`base..theirs`) with replayed ones
    /// (`theirs..`). Visibility still shows the state before the merge.
    fn merge_conflicts(&self, base: u32, theirs: u32) -> Vec<Conflict> {
        let live = |op: &OpId| !self.ops[op.0 as usize].undone;
        let ours = |op: &OpId| (base..theirs).contains(&op.0) && live(op);
        let replayed = |op: &OpId| op.0 >= theirs && live(op);
        let mut conflicts = vec![];
        // Text inserted by one side between two fragments that the other side deleted together.
        let mut pending: Vec<(bool, Conflict)> = vec![];
        let mut before: (Option<OpId>, Option<OpId>) = (None, None);
        let mut at = 0;
        for f in self.fragments.iter() {
            let by_ours = f.deleted_by.iter().copied().find(ours);
            let by_theirs = f.deleted_by.iter().copied().find(replayed);
            let conflict = |kind, with| Conflict { kind, with, at };
            if let (Some(with), Some(_)) = (by_ours, by_theirs) {
                conflicts.push(conflict(ConflictKind::DeletedTwice, with));
            }
            let mine = ours(&f.op) && by_ours.is_none();
            let other = replayed(&f.op) && by_theirs.is_none();
            if mine || other {
                pending.push((mine, conflict(ConflictKind::EditedInside, f.op)));
            } else if f.op.0 < base {
                for (mine, conflict) in pending.drain(..) {
                    let (left, right) = if mine { (before.1, by_theirs) } else { (before.0, by_ours) };
                    if left.is_some() && left == right {
                        conflicts.push(conflict);
                    }
                }
                before = (by_ours, by_theirs);
            }
            at += f.visible_len();
        }
        conflicts
    }
}
