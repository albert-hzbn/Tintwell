//! Places that survive edits, and who wrote what.

use std::{collections::HashMap, ops::Range};

use super::{Author, Buffer, Edit, EditError, OpId};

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

impl Buffer {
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
        if anchors.is_empty() {
            return vec![];
        }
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
}
