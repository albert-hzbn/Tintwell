use std::{collections::HashMap, fmt, ops::Range, sync::Arc};

use ropey::Rope;

use crate::fragments::{Cursor, Fragment, Fragments};

/// Identifies an operation within one buffer. Operation 0 is the text the buffer was opened with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpId(pub u32);

/// Groups the operations an agent performed for one purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Author {
    /// Text already in the file when it was opened.
    Original,
    User,
    Formatter,
    Extension(Arc<str>),
    Agent {
        name: Arc<str>,
        step: StepId,
    },
}

impl Author {
    /// Whether ordinary undo covers these edits. Agent steps are undone one by one instead.
    fn in_undo_history(&self) -> bool {
        matches!(self, Author::User | Author::Formatter | Author::Extension(_))
    }
}

/// Replaces `range` (bytes) with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Edit { range, text: text.into() }
    }

    pub fn insert(at: usize, text: impl Into<String>) -> Self {
        Edit::new(at..at, text)
    }

    pub fn delete(range: Range<usize>) -> Self {
        Edit::new(range, "")
    }
}

/// An update to the visible text. A batch of changes is sorted, does not overlap, and uses offsets
/// into the text as it was before the batch, which is the form LSP and VS Code expect.
pub type Change = Edit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    OutOfBounds,
    NotCharBoundary,
    Overlapping,
    TooLarge,
    ReadOnly,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            EditError::OutOfBounds => "edit is outside the text",
            EditError::NotCharBoundary => "edit splits a character",
            EditError::Overlapping => "edits overlap",
            EditError::TooLarge => "text is larger than 4 GiB",
            EditError::ReadOnly => "the text cannot be changed",
        })
    }
}

impl std::error::Error for EditError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// Later text sits inside text that would disappear or reappear around it.
    EditedInside,
    /// Both sides deleted the same text.
    DeletedTwice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub kind: ConflictKind,
    /// The operation that stands in the way.
    pub with: OpId,
    /// Where it is in the current text, in bytes.
    pub at: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeError {
    /// The overlay was not forked from this buffer.
    Unrelated,
    /// An operation from before the fork was undone or redone on only one side.
    HistoryDiverged,
    Conflicts(Vec<Conflict>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bias {
    /// Stay before text inserted at the anchor.
    Left,
    /// Stay after it.
    Right,
}

/// A position that survives edits. It sticks to a neighbouring byte, even one that gets deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    byte: Option<(OpId, u32)>,
    bias: Bias,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvenanceSpan {
    pub range: Range<usize>,
    pub op: OpId,
    pub author: Author,
}

#[derive(Clone, Debug)]
enum InsertedText {
    Original(Rope),
    Typed(String),
}

impl InsertedText {
    fn slice(&self, range: Range<u32>) -> String {
        let range = range.start as usize..range.end as usize;
        match self {
            InsertedText::Original(rope) => rope.byte_slice(range).to_string(),
            InsertedText::Typed(text) => text[range].to_owned(),
        }
    }
}

/// Text placed right after an existing byte, or at the start when `after` is `None`.
#[derive(Clone, Debug)]
struct Insertion {
    after: Option<(OpId, u32)>,
    range: Range<u32>,
}

#[derive(Clone, Debug)]
struct Operation {
    author: Author,
    text: InsertedText,
    insertions: Vec<Insertion>,
    deletions: Vec<(OpId, Range<u32>)>,
    undone: bool,
}

/// An immutable view that is cheap to create and safe to send to other threads.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub(crate) rope: Rope,
    version: u64,
}

impl Snapshot {
    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

static NEXT_BUFFER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct Buffer {
    /// Shared by a buffer and its overlays, so that unrelated buffers cannot be merged.
    family: u64,
    snapshot: Snapshot,
    fragments: Fragments,
    ops: Vec<Operation>,
    /// Typing may extend the last operation instead of adding one.
    open: bool,
    /// Operations the user can redo, most recent last.
    redo: Vec<OpId>,
    /// For overlays: which operations existed at the fork, and whether each was undone.
    forked_from: Option<Vec<bool>>,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self::from_rope(Rope::from_str(text)).expect("a &str this large is not supported")
    }

    pub fn from_rope(rope: Rope) -> Result<Self, EditError> {
        let len = u32::try_from(rope.len_bytes()).map_err(|_| EditError::TooLarge)?;
        let root = Fragment { op: OpId(0), offset: 0, len, deleted_by: vec![], visible: true };
        Ok(Buffer {
            family: NEXT_BUFFER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            snapshot: Snapshot { rope: rope.clone(), version: 0 },
            fragments: Fragments::new((len > 0).then_some(root)),
            ops: vec![Operation {
                author: Author::Original,
                text: InsertedText::Original(rope),
                insertions: vec![],
                deletions: vec![],
                undone: false,
            }],
            open: false,
            redo: vec![],
            forked_from: None,
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.clone()
    }

    pub fn text(&self) -> String {
        self.snapshot.text()
    }

    pub fn len(&self) -> usize {
        self.snapshot.len()
    }

    pub fn is_empty(&self) -> bool {
        self.snapshot.is_empty()
    }

    pub fn version(&self) -> u64 {
        self.snapshot.version
    }

    /// Ends the current typing group, so the next edit gets its own undo step.
    pub fn seal(&mut self) {
        self.open = false;
    }

    /// Applies edits as one operation. Offsets refer to the text before any of them.
    /// Edits may come in any order. The returned changes are sorted.
    pub fn edit(&mut self, author: Author, mut edits: Vec<Edit>) -> Result<Vec<Change>, EditError> {
        edits.sort_by_key(|e| (e.range.start, e.range.end));
        self.validate(&edits)?;
        edits.retain(|e| !e.range.is_empty() || !e.text.is_empty());
        if edits.is_empty() {
            return Ok(edits);
        }
        if author.in_undo_history() {
            self.redo.clear();
        }
        if self.extend_last(&author, &edits)? {
            self.commit(&edits);
            return Ok(edits);
        }

        let op = self.next_op();
        let mut text = String::new();
        let mut insertions = vec![];
        let mut deletions = vec![];
        // Working backwards keeps earlier offsets valid.
        for edit in edits.iter().rev() {
            let mut at = self.fragments.split_at_visible(edit.range.start);
            let after = self.fragments.byte_before(at);
            if !edit.text.is_empty() {
                let start = text.len();
                text.push_str(&edit.text);
                let range = to_u32(start)?..to_u32(text.len())?;
                at = self.fragments.insert(at, new_fragment(op, &range, true));
                at = self.fragments.next(at);
                insertions.push(Insertion { after, range });
            }
            if !edit.range.is_empty() {
                // Splitting the far end may rebalance chunks, so find the near end again.
                let start = edit.range.start + edit.text.len();
                self.fragments.split_at_visible(start + edit.range.len());
                at = self.fragments.split_at_visible(start);
                self.delete_visible(at, edit.range.len(), op, &mut deletions);
            }
        }
        self.open = edits.len() == 1 && edits[0].range.is_empty();
        self.ops.push(Operation {
            author,
            text: InsertedText::Typed(text),
            insertions,
            deletions,
            undone: false,
        });
        self.commit(&edits);
        Ok(edits)
    }

    fn validate(&self, edits: &[Edit]) -> Result<(), EditError> {
        let rope = &self.snapshot.rope;
        let mut inserted = 0usize;
        let mut end = 0;
        for edit in edits {
            if edit.range.start > edit.range.end || edit.range.end > rope.len_bytes() {
                return Err(EditError::OutOfBounds);
            }
            if edit.range.start < end {
                return Err(EditError::Overlapping);
            }
            for byte in [edit.range.start, edit.range.end] {
                if rope.char_to_byte(rope.byte_to_char(byte)) != byte {
                    return Err(EditError::NotCharBoundary);
                }
            }
            end = edit.range.end;
            inserted += edit.text.len();
        }
        to_u32(rope.len_bytes() + inserted).map(|_| ())
    }

    /// Joins consecutive typing into one operation.
    fn extend_last(&mut self, author: &Author, edits: &[Edit]) -> Result<bool, EditError> {
        let [edit] = edits else { return Ok(false) };
        let op = OpId(self.ops.len() as u32 - 1);
        let last = self.ops.last_mut().expect("operation 0 always exists");
        if !self.open || last.undone || last.author != *author || !edit.range.is_empty() {
            return Ok(false);
        }
        let InsertedText::Typed(text) = &mut last.text else { return Ok(false) };
        let end = to_u32(text.len())?;
        let Some((at, visible)) = self.fragments.locate_near(op, end - 1, edit.range.start) else {
            return Ok(false);
        };
        if visible + self.fragments.get(at).map_or(0, |f| f.len as usize) != edit.range.start {
            return Ok(false);
        }
        let new_end = to_u32(text.len() + edit.text.len())?;
        text.push_str(&edit.text);
        last.insertions[0].range.end = new_end;
        self.fragments.update(at, |f| f.len += new_end - end);
        Ok(true)
    }

    fn delete_visible(
        &mut self,
        mut at: Cursor,
        mut len: usize,
        op: OpId,
        deletions: &mut Vec<(OpId, Range<u32>)>,
    ) {
        while len > 0 {
            let fragment = self.fragments.get(at).expect("validated range");
            if fragment.visible {
                len -= fragment.len as usize;
                deletions.push((fragment.op, fragment.offset..fragment.end()));
                self.fragments.update(at, |f| {
                    f.deleted_by.push(op);
                    f.visible = false;
                });
            }
            at = self.fragments.next(at);
        }
    }

    fn next_op(&self) -> OpId {
        OpId(self.ops.len() as u32)
    }

    fn commit(&mut self, changes: &[Change]) {
        let rope = &mut self.snapshot.rope;
        for change in changes.iter().rev() {
            let start = rope.byte_to_char(change.range.start);
            if !change.range.is_empty() {
                rope.remove(start..rope.byte_to_char(change.range.end));
            }
            if !change.text.is_empty() {
                rope.insert(start, &change.text);
            }
        }
        self.snapshot.version += 1;
    }

    pub fn can_undo(&self) -> bool {
        self.ops.iter().rev().any(|o| o.author.in_undo_history() && !o.undone)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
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

    fn set_undone(&mut self, ops: &[OpId], undone: bool) -> Vec<Change> {
        for op in ops {
            self.ops[op.0 as usize].undone = undone;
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
        let unchanged = |ops: &[Operation]| ops.iter().zip(fork).all(|(op, was)| op.undone == *was);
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
        self.ops.push(op);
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

    /// Creates an anchor at a byte offset.
    pub fn anchor(&mut self, offset: usize, bias: Bias) -> Result<Anchor, EditError> {
        self.validate(&[Edit::insert(offset, "")])?;
        let at = self.fragments.split_at_visible(offset);
        let byte = match bias {
            Bias::Left => self.fragments.byte_before(at),
            Bias::Right => self.fragments.next_visible(at).map(|f| (f.op, f.offset)),
        };
        Ok(Anchor { byte, bias })
    }

    /// Current offsets for anchors made on this buffer. Resolving many at once costs one scan.
    pub fn resolve(&self, anchors: &[Anchor]) -> Vec<usize> {
        let mut result: Vec<usize> =
            anchors.iter().map(|a| if a.bias == Bias::Left { 0 } else { self.len() }).collect();
        // Sorted by offset within each operation, so a fragment finds its anchors quickly.
        let mut wanted: HashMap<OpId, Vec<(u32, usize)>> = HashMap::new();
        for (i, anchor) in anchors.iter().enumerate() {
            if let Some((op, offset)) = anchor.byte {
                wanted.entry(op).or_default().push((offset, i));
            }
        }
        wanted.values_mut().for_each(|w| w.sort_unstable());
        let mut at = 0;
        for f in self.fragments.iter() {
            let wanted = wanted.get(&f.op).map_or(&[][..], |w| w);
            let first = wanted.partition_point(|(offset, _)| *offset < f.offset);
            for &(offset, i) in wanted[first..].iter().take_while(|(offset, _)| *offset < f.end()) {
                let after = (anchors[i].bias == Bias::Left) as u32;
                let inner = if f.visible { offset - f.offset + after } else { 0 };
                result[i] = at + inner as usize;
            }
            at += f.visible_len();
        }
        result
    }

    /// Who wrote each part of the visible text, in order. Neighbouring spans by one operation join.
    pub fn provenance(&self) -> Vec<ProvenanceSpan> {
        let mut spans: Vec<ProvenanceSpan> = vec![];
        let mut at = 0;
        for f in self.fragments.iter().filter(|f| f.visible) {
            let end = at + f.len as usize;
            match spans.last_mut() {
                Some(last) if last.op == f.op => last.range.end = end,
                _ => spans.push(ProvenanceSpan {
                    range: at..end,
                    op: f.op,
                    author: self.ops[f.op.0 as usize].author.clone(),
                }),
            }
            at = end;
        }
        spans
    }

    /// Rebuilds the text from fragments. Tests use it to check the rope against the edit log.
    #[doc(hidden)]
    pub fn text_from_fragments(&self) -> String {
        self.fragments
            .iter()
            .filter(|f| {
                assert_eq!(f.visible, is_visible(&self.ops, f), "stale visibility: {f:?}");
                f.visible
            })
            .map(|f| self.ops[f.op.0 as usize].text.slice(f.offset..f.end()))
            .collect()
    }
}

fn is_visible(ops: &[Operation], f: &Fragment) -> bool {
    let undone = |op: &OpId| ops[op.0 as usize].undone;
    !undone(&f.op) && f.deleted_by.iter().all(undone)
}

fn new_fragment(op: OpId, range: &Range<u32>, visible: bool) -> Fragment {
    Fragment { op, offset: range.start, len: range.end - range.start, deleted_by: vec![], visible }
}

fn to_u32(n: usize) -> Result<u32, EditError> {
    u32::try_from(n).map_err(|_| EditError::TooLarge)
}
