//! A text with its log of edits, each by an author.

mod anchors;
mod many;
mod overlay;
mod undo;

pub use anchors::{Anchor, Bias, ProvenanceSpan};

use std::{fmt, ops::Range, sync::Arc};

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
    /// Shared, so that a copy of a buffer costs little.
    ops: Vec<Arc<Operation>>,
    /// Typing may extend the last operation instead of adding one.
    open: bool,
    /// Operations the user can redo, most recent last.
    redo: Vec<OpId>,
    /// For overlays: which operations existed at the fork, and whether each was undone.
    forked_from: Option<Vec<bool>>,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self::try_new(text).expect("a &str this large is not supported")
    }

    /// Fails for texts of more than 4 GB.
    pub fn try_new(text: &str) -> Result<Self, EditError> {
        to_u32(text.len())?;
        Self::from_rope(Rope::from_str(text))
    }

    pub fn from_rope(rope: Rope) -> Result<Self, EditError> {
        let len = u32::try_from(rope.len_bytes()).map_err(|_| EditError::TooLarge)?;
        let root = Fragment { op: OpId(0), offset: 0, len, deleted_by: vec![], visible: true };
        Ok(Buffer {
            family: NEXT_BUFFER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            snapshot: Snapshot { rope: rope.clone(), version: 0 },
            fragments: Fragments::new((len > 0).then_some(root)),
            ops: vec![Arc::new(Operation {
                author: Author::Original,
                text: InsertedText::Original(rope),
                insertions: vec![],
                deletions: vec![],
                undone: false,
            })],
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
        if let Some(done) = many::apply(&mut self.fragments, op, &edits) {
            let (text, insertions, deletions) = done?;
            self.open = false;
            let text = InsertedText::Typed(text);
            self.ops.push(Arc::new(Operation { author, text, insertions, deletions, undone: false }));
            self.commit(&edits);
            return Ok(edits);
        }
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
        let text = InsertedText::Typed(text);
        self.ops.push(Arc::new(Operation { author, text, insertions, deletions, undone: false }));
        self.commit(&edits);
        Ok(edits)
    }

    fn validate(&self, edits: &[Edit]) -> Result<(), EditError> {
        let rope = &self.snapshot.rope;
        let mut walk = many::are_many(edits).then(|| many::Walk::new(rope));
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
                let is_boundary = match &mut walk {
                    Some(walk) => walk.to(byte, |_| {}),
                    None => rope.char_to_byte(rope.byte_to_char(byte)) == byte,
                };
                if !is_boundary {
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
        let last = Arc::make_mut(last);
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
        self.snapshot.version += 1;
        let rope = &mut self.snapshot.rope;
        if let Some(new) = many::rebuilt(rope, changes) {
            *rope = new;
            return;
        }
        for change in changes.iter().rev() {
            let start = rope.byte_to_char(change.range.start);
            if !change.range.is_empty() {
                rope.remove(start..rope.byte_to_char(change.range.end));
            }
            if !change.text.is_empty() {
                rope.insert(start, &change.text);
            }
        }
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

fn is_visible(ops: &[Arc<Operation>], f: &Fragment) -> bool {
    let undone = |op: &OpId| ops[op.0 as usize].undone;
    !undone(&f.op) && f.deleted_by.iter().all(undone)
}

fn new_fragment(op: OpId, range: &Range<u32>, visible: bool) -> Fragment {
    Fragment { op, offset: range.start, len: range.end - range.start, deleted_by: vec![], visible }
}

fn to_u32(n: usize) -> Result<u32, EditError> {
    u32::try_from(n).map_err(|_| EditError::TooLarge)
}
