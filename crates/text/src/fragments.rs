//! Which edit each piece of the text came from, also of what was deleted.

use std::sync::Arc;

use crate::buffer::OpId;

/// Splitting a chunk above this size keeps local edits cheap without needing a tree.
const MAX_CHUNK: usize = 512;

/// A run of bytes from one insertion. `offset` indexes the inserting operation's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fragment {
    pub op: OpId,
    pub offset: u32,
    pub len: u32,
    pub deleted_by: Vec<OpId>,
    pub visible: bool,
}

impl Fragment {
    pub fn end(&self) -> u32 {
        self.offset + self.len
    }

    pub fn visible_len(&self) -> usize {
        if self.visible { self.len as usize } else { 0 }
    }

    pub fn split_off(&mut self, at: u32) -> Fragment {
        debug_assert!(at > 0 && at < self.len);
        let right = Fragment { offset: self.offset + at, len: self.len - at, ..self.clone() };
        self.len = at;
        right
    }
}

#[derive(Clone, Debug, Default)]
struct Chunk {
    fragments: Vec<Fragment>,
    visible_len: usize,
}

impl Chunk {
    fn new(fragments: Vec<Fragment>) -> Self {
        let visible_len = fragments.iter().map(Fragment::visible_len).sum();
        Chunk { fragments, visible_len }
    }
}

/// Position of a gap before fragment `index` of chunk `chunk`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cursor {
    chunk: usize,
    index: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Fragments {
    /// Never empty, so that there is always a chunk to insert into. Shared with copies until one of them changes.
    chunks: Vec<Arc<Chunk>>,
}

impl Fragments {
    pub fn new(initial: Option<Fragment>) -> Self {
        Fragments { chunks: vec![Arc::new(Chunk::new(initial.into_iter().collect()))] }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Fragment> {
        self.chunks.iter().flat_map(|c| &c.fragments)
    }

    pub fn len(&self) -> usize {
        self.chunks.iter().map(|chunk| chunk.fragments.len()).sum()
    }

    pub fn into_fragments(self) -> impl Iterator<Item = Fragment> {
        self.chunks.into_iter().flat_map(|chunk| Arc::unwrap_or_clone(chunk).fragments)
    }

    pub fn get(&self, at: Cursor) -> Option<&Fragment> {
        self.chunks[at.chunk].fragments.get(at.index)
    }

    /// Moves past the ends of chunks so that `get` returns the next fragment, if any.
    pub fn normalize(&self, mut at: Cursor) -> Cursor {
        while at.index >= self.chunks[at.chunk].fragments.len() && at.chunk + 1 < self.chunks.len() {
            at = Cursor { chunk: at.chunk + 1, index: 0 };
        }
        at
    }

    pub fn next(&self, at: Cursor) -> Cursor {
        self.normalize(Cursor { index: at.index + 1, ..at })
    }

    /// The gap at a visible byte offset, splitting a fragment when the offset falls inside one.
    /// Returns the leftmost such gap, so hidden fragments at the same offset come after it.
    pub fn split_at_visible(&mut self, offset: usize) -> Cursor {
        let mut remaining = offset;
        let mut chunk = 0;
        while remaining > self.chunks[chunk].visible_len {
            remaining -= self.chunks[chunk].visible_len;
            chunk += 1;
        }
        let mut index = 0;
        while remaining > 0 {
            let len = self.chunks[chunk].fragments[index].visible_len();
            if remaining < len {
                return self.split(Cursor { chunk, index }, remaining as u32);
            }
            remaining -= len;
            index += 1;
        }
        self.normalize(Cursor { chunk, index })
    }

    /// Splits the fragment at `at` and returns the gap between the two halves.
    fn split(&mut self, at: Cursor, bytes: u32) -> Cursor {
        let chunk = Arc::make_mut(&mut self.chunks[at.chunk]);
        let right = chunk.fragments[at.index].split_off(bytes);
        chunk.fragments.insert(at.index + 1, right);
        self.balance(Cursor { index: at.index + 1, ..at })
    }

    pub fn insert(&mut self, at: Cursor, fragment: Fragment) -> Cursor {
        let chunk = Arc::make_mut(&mut self.chunks[at.chunk]);
        chunk.visible_len += fragment.visible_len();
        chunk.fragments.insert(at.index, fragment);
        self.balance(at)
    }

    fn balance(&mut self, at: Cursor) -> Cursor {
        if self.chunks[at.chunk].fragments.len() <= MAX_CHUNK {
            return at;
        }
        let half = MAX_CHUNK / 2;
        let chunk = Arc::make_mut(&mut self.chunks[at.chunk]);
        let right = Chunk::new(chunk.fragments.split_off(half));
        chunk.visible_len -= right.visible_len;
        self.chunks.insert(at.chunk + 1, Arc::new(right));
        if at.index >= half { Cursor { chunk: at.chunk + 1, index: at.index - half } } else { at }
    }

    pub fn update(&mut self, at: Cursor, f: impl FnOnce(&mut Fragment)) {
        let chunk = Arc::make_mut(&mut self.chunks[at.chunk]);
        let fragment = &mut chunk.fragments[at.index];
        chunk.visible_len -= fragment.visible_len();
        f(fragment);
        chunk.visible_len += fragment.visible_len();
    }

    /// Visits every fragment with its visible offset, before any changes made by this pass.
    pub fn update_all(&mut self, mut f: impl FnMut(usize, &mut Fragment)) {
        let mut offset = 0;
        for chunk in &mut self.chunks {
            let chunk = Arc::make_mut(chunk);
            for fragment in &mut chunk.fragments {
                let len = fragment.visible_len();
                f(offset, fragment);
                offset += len;
            }
            chunk.visible_len = chunk.fragments.iter().map(Fragment::visible_len).sum();
        }
    }

    /// Finds the fragment holding byte `offset` of operation `op`, with its visible offset.
    pub fn locate(&self, op: OpId, offset: u32) -> Option<(Cursor, usize)> {
        let mut visible = 0;
        for (chunk_index, chunk) in self.chunks.iter().enumerate() {
            let mut inner = visible;
            for (index, f) in chunk.fragments.iter().enumerate() {
                if f.op == op && f.offset <= offset && offset < f.end() {
                    return Some((Cursor { chunk: chunk_index, index }, inner));
                }
                inner += f.visible_len();
            }
            visible += chunk.visible_len;
        }
        None
    }

    /// The gap just before byte `offset` of operation `op`, splitting if needed.
    pub fn split_before(&mut self, op: OpId, offset: u32) -> Option<(Cursor, usize)> {
        let (at, visible) = self.locate(op, offset)?;
        let fragment = self.get(at)?;
        let inner = offset - fragment.offset;
        if inner == 0 {
            return Some((at, visible));
        }
        let visible = visible + if fragment.visible { inner as usize } else { 0 };
        Some((self.split(at, inner), visible))
    }

    /// The gap just after byte `offset` of operation `op`, splitting if needed.
    pub fn split_after(&mut self, op: OpId, offset: u32) -> Option<(Cursor, usize)> {
        let (at, visible) = self.locate(op, offset)?;
        let fragment = self.get(at)?;
        let inner = offset + 1 - fragment.offset;
        let is_visible = fragment.visible;
        let gap =
            if inner == fragment.len { Cursor { index: at.index + 1, ..at } } else { self.split(at, inner) };
        Some((gap, visible + if is_visible { inner as usize } else { 0 }))
    }

    /// The last byte before a gap, hidden or not, as `(operation, offset)`.
    pub fn byte_before(&self, at: Cursor) -> Option<(OpId, u32)> {
        let mut chunk = at.chunk;
        let mut index = at.index;
        while index == 0 {
            if chunk == 0 {
                return None;
            }
            chunk -= 1;
            index = self.chunks[chunk].fragments.len();
        }
        let f = &self.chunks[chunk].fragments[index - 1];
        Some((f.op, f.end() - 1))
    }

    /// Like `locate`, but only looks at the fragment ending at a visible offset, so it is fast.
    pub fn locate_near(&self, op: OpId, offset: u32, visible_end: usize) -> Option<(Cursor, usize)> {
        let mut visible = 0;
        for (chunk_index, chunk) in self.chunks.iter().enumerate() {
            if visible + chunk.visible_len < visible_end {
                visible += chunk.visible_len;
                continue;
            }
            for (index, f) in chunk.fragments.iter().enumerate() {
                let end = visible + f.visible_len();
                if f.visible && end == visible_end {
                    let found = f.op == op && f.end() == offset + 1;
                    return found.then_some((Cursor { chunk: chunk_index, index }, visible));
                }
                visible = end;
            }
            return None;
        }
        None
    }

    pub fn next_visible(&self, at: Cursor) -> Option<&Fragment> {
        let first = self.chunks[at.chunk].fragments[at.index..].iter();
        let rest = self.chunks[at.chunk + 1..].iter().flat_map(|c| &c.fragments);
        first.chain(rest).find(|f| f.visible)
    }

    pub fn start(&self) -> Cursor {
        Cursor { chunk: 0, index: 0 }
    }
}

/// Puts fragments together that come in their order.
#[derive(Default)]
pub(crate) struct Builder {
    chunks: Vec<Arc<Chunk>>,
    last: Vec<Fragment>,
}

impl Builder {
    pub fn push(&mut self, fragment: Fragment) {
        self.last.push(fragment);
        // With some room for later ones.
        if self.last.len() == MAX_CHUNK / 2 {
            let full = std::mem::replace(&mut self.last, Vec::with_capacity(MAX_CHUNK / 2));
            self.chunks.push(Arc::new(Chunk::new(full)));
        }
    }

    pub fn finish(mut self) -> Fragments {
        if !self.last.is_empty() || self.chunks.is_empty() {
            self.chunks.push(Arc::new(Chunk::new(self.last)));
        }
        Fragments { chunks: self.chunks }
    }
}
