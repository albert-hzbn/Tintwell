//! Undo and redo, also of single steps while later ones stay.

use std::sync::Arc;

use super::{Author, Buffer, Change, Conflict, ConflictKind, Edit, OpId, Operation, StepId, is_visible};

impl Buffer {
    pub fn can_undo(&self) -> bool {
        self.ops.iter().rev().any(|o| o.author.in_undo_history() && !o.undone)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// About how many bytes undoing has to look at.
    pub fn undo_size(&self) -> usize {
        self.ops.iter().rev().find(|o| o.author.in_undo_history() && !o.undone).map_or(0, |op| self.size(op))
    }

    pub fn redo_size(&self) -> usize {
        self.redo.last().map_or(0, |op| self.size(&self.ops[op.0 as usize]))
    }

    fn size(&self, op: &Operation) -> usize {
        let inserted: usize = op.insertions.iter().map(|insertion| insertion.range.len()).sum();
        let deleted: usize = op.deletions.iter().map(|(_, range)| range.len()).sum();
        // Every piece of the text is looked at, in about the time that this many bytes take.
        inserted + deleted + self.fragments.len() * 10
    }

    /// Undoes the most recent operation by the user, an extension or a formatter. Agent edits stay.
    pub fn undo(&mut self) -> Option<Vec<Change>> {
        let op = self.ops.iter().rposition(|o| o.author.in_undo_history() && !o.undone)?;
        let op = OpId(op as u32);
        let changes = self.set_undone(&[op], true);
        self.redo.push(op);
        Some(changes)
    }

    pub fn redo(&mut self) -> Option<Vec<Change>> {
        let op = self.redo.pop()?;
        Some(self.set_undone(&[op], false))
    }

    /// Reverts one agent step and keeps everything done since. If later edits are entangled with
    /// it, nothing changes and the conflicts are returned.
    pub fn undo_step(&mut self, step: StepId) -> Result<Vec<Change>, Vec<Conflict>> {
        let ops = self.step_ops(step);
        let conflicts = self.undo_conflicts(&ops);
        if conflicts.is_empty() { Ok(self.set_undone(&ops, true)) } else { Err(conflicts) }
    }

    /// Reverts one agent step even if later edits were made inside it. Those edits remain.
    pub fn undo_step_anyway(&mut self, step: StepId) -> Vec<Change> {
        let ops = self.step_ops(step);
        self.set_undone(&ops, true)
    }

    pub fn redo_step(&mut self, step: StepId) -> Vec<Change> {
        let ops = self.step_ops(step);
        self.set_undone(&ops, false)
    }

    fn step_ops(&self, wanted: StepId) -> Vec<OpId> {
        let is_step = |o: &Operation| matches!(o.author, Author::Agent { step, .. } if step == wanted);
        (0..self.ops.len()).filter(|&i| is_step(&self.ops[i])).map(|i| OpId(i as u32)).collect()
    }

    /// Finds live text by other authors enclosed on both sides by text that `ops` touched.
    fn undo_conflicts(&self, ops: &[OpId]) -> Vec<Conflict> {
        let Some(first) = ops.iter().min() else { return vec![] };
        let mut conflicts = vec![];
        let mut enclosed: Vec<Conflict> = vec![];
        let mut previous: Option<OpId> = None;
        let mut at = 0;
        for f in self.fragments.iter() {
            let touched = std::iter::once(&f.op)
                .chain(&f.deleted_by)
                .find(|op| ops.contains(op) && !self.ops[op.0 as usize].undone);
            if let Some(&op) = touched {
                if previous == Some(op) {
                    conflicts.append(&mut enclosed);
                }
                enclosed.clear();
                previous = Some(op);
            } else if f.visible && f.op > *first {
                enclosed.push(Conflict { kind: ConflictKind::EditedInside, with: f.op, at });
            } else if f.visible {
                previous = None;
                enclosed.clear();
            }
            at += f.visible_len();
        }
        conflicts
    }

    pub(super) fn set_undone(&mut self, ops: &[OpId], undone: bool) -> Vec<Change> {
        for op in ops {
            Arc::make_mut(&mut self.ops[op.0 as usize]).undone = undone;
        }
        self.open = false;
        let all = &self.ops;
        let mut changes: Vec<Change> = vec![];
        self.fragments.update_all(|at, f| {
            let visible = is_visible(all, f);
            if visible == f.visible {
                return;
            }
            let change = if visible {
                Edit::insert(at, all[f.op.0 as usize].text.slice(f.offset..f.end()))
            } else {
                Edit::delete(at..at + f.len as usize)
            };
            f.visible = visible;
            match changes.last_mut() {
                Some(last) if last.range.end == change.range.start => {
                    last.range.end = change.range.end;
                    last.text.push_str(&change.text);
                }
                _ => changes.push(change),
            }
        });
        if !changes.is_empty() {
            self.commit(&changes);
        }
        changes
    }
}
