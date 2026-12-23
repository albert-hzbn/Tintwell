//! Text storage with an authored edit log.
//!
//! The visible text lives in a rope. Beside it is a sequence of *fragments* covering all text ever
//! inserted, including deleted text. Each fragment names the operation that inserted it and those
//! that deleted it, so visibility is a pure function of which operations are undone. This gives:
//!
//! - undo of any operation or agent step, regardless of what happened later
//! - provenance for every visible byte
//! - overlays: fork a buffer, edit it, then replay its operations onto the original

mod buffer;
mod fragments;
mod position;

pub use buffer::{
    Anchor, Author, Bias, Buffer, Change, Conflict, ConflictKind, Edit, EditError, MergeError, OpId,
    ProvenanceSpan, Snapshot, StepId,
};
pub use position::Utf16Position;
