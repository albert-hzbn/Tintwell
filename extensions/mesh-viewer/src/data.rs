//! Numbers as VTK writes them: as text, as bytes, in base64, and compressed. They stay in the file until
//! they are needed.

use std::{ops::Range, sync::Arc};

pub type Result<T> = std::result::Result<T, String>;

/// Larger ones are damaged files, not simulations.
pub const MOST: usize = 1 << 31;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Eight in each byte.
    Bit,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
}

impl Kind {
    pub fn size(self) -> usize {
        match self {
            Kind::Bit | Kind::I8 | Kind::U8 => 1,
            Kind::I16 | Kind::U16 => 2,
            Kind::I32 | Kind::U32 | Kind::F32 => 4,
            Kind::I64 | Kind::U64 | Kind::F64 => 8,
        }
    }

    /// How many bytes so many numbers need.
    pub fn bytes(self, count: usize) -> usize {
        if self == Kind::Bit { count.div_ceil(8) } else { count * self.size() }
    }

    pub fn from_legacy(name: &str) -> Option<Kind> {
        Some(match name.to_ascii_lowercase().as_str() {
            "bit" => Kind::Bit,
            "char" | "signed_char" => Kind::I8,
            "unsigned_char" => Kind::U8,
            "short" => Kind::I16,
            "unsigned_short" => Kind::U16,
            "int" | "vtkidtype" => Kind::I32,
            "unsigned_int" => Kind::U32,
            "long" | "vtktypeint64" => Kind::I64,
            "unsigned_long" | "vtktypeuint64" => Kind::U64,
            "float" => Kind::F32,
            "double" => Kind::F64,
            _ => return None,
        })
    }

    pub fn from_xml(name: &str) -> Option<Kind> {
        Some(match name {
            "Bit" => Kind::Bit,
            "Int8" => Kind::I8,
            "UInt8" => Kind::U8,
            "Int16" => Kind::I16,
            "UInt16" => Kind::U16,
            "Int32" => Kind::I32,
            "UInt32" => Kind::U32,
            "Int64" => Kind::I64,
            "UInt64" => Kind::U64,
            "Float32" => Kind::F32,
            "Float64" => Kind::F64,
            _ => return None,
        })
    }

    fn each(self, bytes: &[u8], is_big: bool, count: usize, mut each: impl FnMut(f64)) {
        macro_rules! read {
            ($kind:ty) => {
                for part in bytes.chunks_exact(size_of::<$kind>()).take(count) {
                    let part = part.try_into().unwrap_or_default();
                    let value =
                        if is_big { <$kind>::from_be_bytes(part) } else { <$kind>::from_le_bytes(part) };
                    each(value as f64);
                }
            };
        }
        match self {
            Kind::Bit => (0..count).for_each(|i| {
                each(bytes.get(i / 8).map_or(0., |byte| (byte >> (7 - i % 8) & 1) as f64));
            }),
            Kind::I8 => read!(i8),
            Kind::U8 => read!(u8),
            Kind::I16 => read!(i16),
            Kind::U16 => read!(u16),
            Kind::I32 => read!(i32),
            Kind::U32 => read!(u32),
            Kind::I64 => read!(i64),
            Kind::U64 => read!(u64),
            Kind::F32 => read!(f32),
            Kind::F64 => read!(f64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pack {
    None,
    Zlib,
    Lz4,
}

/// How the numbers of an XML file are written, besides as text.
#[derive(Clone, Copy, Debug)]
pub struct Coding {
    pub is_big: bool,
    /// Whether sizes have eight bytes and not four.
    pub is_wide: bool,
    pub pack: Pack,
}

#[derive(Clone, Debug)]
pub enum Source {
    Text(Range<usize>),
    /// The bytes themselves, the most important first.
    Plain(Range<usize>),
    /// Sizes and then bytes, from here on.
    Sized {
        from: usize,
        is_base64: bool,
        coding: Coding,
    },
}

/// Numbers that belong together, and where they are in the file.
#[derive(Clone, Debug)]
pub struct Array {
    pub file: Arc<Vec<u8>>,
    pub source: Source,
    pub kind: Kind,
    pub count: usize,
}

impl Array {
    /// Gives all numbers in order. Those that are missing are an error.
    pub fn each(&self, mut each: impl FnMut(f64)) -> Result<()> {
        let mut found = 0;
        let mut count = |value: f64| {
            found += 1;
            each(value);
        };
        match &self.source {
            Source::Text(range) => {
                let words = self.file[range.clone()].split(u8::is_ascii_whitespace);
                for word in words.filter(|word| !word.is_empty()).take(self.count) {
                    count(number(word).ok_or("there is a word where a number should be")?);
                }
            }
            Source::Plain(range) => self.kind.each(&self.file[range.clone()], true, self.count, count),
            Source::Sized { from, is_base64, coding } => {
                let bytes = unpack(self.file.get(*from..).unwrap_or_default(), *is_base64, *coding)?;
                self.kind.each(&bytes, coding.is_big, self.count, count);
            }
        }
        if found < self.count {
            return Err(format!("the file ends too early: {found} of {} numbers are there", self.count));
        }
        Ok(())
    }

    pub fn floats(&self) -> Result<Vec<f32>> {
        let mut all = Vec::with_capacity(self.count.min(1 << 24));
        self.each(|value| all.push(value as f32))?;
        Ok(all)
    }

    pub fn doubles(&self) -> Result<Vec<f64>> {
        let mut all = Vec::with_capacity(self.count.min(1 << 24));
        self.each(|value| all.push(value))?;
        Ok(all)
    }

    /// Places in other lists. Those below zero become very large, so they are never in one.
    pub fn places(&self) -> Result<Vec<u32>> {
        let mut all = Vec::with_capacity(self.count.min(1 << 24));
        self.each(|value| all.push(if value < 0. { u32::MAX } else { value as u32 }))?;
        Ok(all)
    }
}

pub fn number(word: &[u8]) -> Option<f64> {
    let word = std::str::from_utf8(word).ok()?;
    // Some programs write 1.#QNAN and the like.
    word.parse().ok().or_else(|| word.to_ascii_lowercase().contains("nan").then_some(f64::NAN))
}

/// Reads base64 until there are so many bytes. A filled end in the middle is fine, as sizes and content are
/// often written one by one. Also says how far it got.
fn from_base64(text: &[u8], wanted: usize) -> Result<(Vec<u8>, usize)> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut bytes = Vec::with_capacity(wanted.min(1 << 28));
    let (mut bits, mut count, mut fill) = (0u32, 0, 0);
    for (at, c) in text.iter().enumerate() {
        if bytes.len() >= wanted && count == 0 {
            return Ok((bytes, at));
        }
        match value(*c) {
            Some(v) => bits = bits << 6 | v as u32,
            None if *c == b'=' => {
                bits <<= 6;
                fill += 1;
            }
            None if c.is_ascii_whitespace() => continue,
            None => break,
        }
        count += 1;
        if count == 4 {
            let three = bits.to_be_bytes();
            bytes.extend_from_slice(&three[1..4 - fill.min(2)]);
            (bits, count, fill) = (0, 0, 0);
        }
    }
    if bytes.len() < wanted {
        return Err("the file ends too early".into());
    }
    Ok((bytes, text.len()))
}

/// Takes the sizes off, and unpacks what is after them.
fn unpack(from: &[u8], is_base64: bool, coding: Coding) -> Result<Vec<u8>> {
    let early = || "the file ends too early".to_owned();
    let width = if coding.is_wide { 8 } else { 4 };
    let size = |bytes: &[u8], index: usize| -> Result<usize> {
        let part = bytes.get(index * width..(index + 1) * width).ok_or_else(early)?;
        let mut all = [0; 8];
        if coding.is_big {
            all[8 - width..].copy_from_slice(part);
            all.reverse();
        } else {
            all[..width].copy_from_slice(part);
        }
        let size = u64::from_le_bytes(all) as usize;
        if size > MOST * 8 { Err("a size in the file makes no sense".into()) } else { Ok(size) }
    };
    let take = |from: &[u8], count: usize| -> Result<(Vec<u8>, usize)> {
        match is_base64 {
            true => from_base64(from, count),
            false => Ok((from.get(..count).ok_or_else(early)?.to_vec(), count)),
        }
    };
    if coding.pack == Pack::None {
        let count = size(&take(from, width)?.0, 0)?;
        let (mut bytes, _) = take(from, width + count)?;
        bytes.drain(..width);
        bytes.truncate(count);
        return Ok(bytes);
    }
    // The number of blocks, the size of each, the size of the last if it is another, and the packed sizes.
    let blocks = size(&take(from, width)?.0, 0)?;
    if blocks > MOST / 1024 {
        return Err("a size in the file makes no sense".into());
    }
    let (sizes, end) = take(from, (3 + blocks) * width)?;
    let (whole, last) = (size(&sizes, 1)?, size(&sizes, 2)?);
    let packed = (0..blocks).map(|i| size(&sizes, 3 + i)).collect::<Result<Vec<_>>>()?;
    let total = packed.iter().try_fold(0usize, |sum, size| sum.checked_add(*size)).ok_or_else(early)?;
    let (content, _) = take(&from[end..], total)?;
    let mut all = Vec::new();
    let mut rest = &content[..];
    for (index, packed) in packed.into_iter().enumerate() {
        let (block, after) = rest.split_at_checked(packed).ok_or_else(early)?;
        rest = after;
        let size = if index + 1 == blocks && last > 0 { last } else { whole };
        match coding.pack {
            Pack::Lz4 => {
                let block = lz4_flex::block::decompress(block, size);
                all.extend(block.map_err(|error| format!("a packed part is damaged: {error}"))?);
            }
            _ => {
                use std::io::Read;
                let mut block = flate2::read::ZlibDecoder::new(block).take(size as u64);
                block.read_to_end(&mut all).map_err(|error| format!("a packed part is damaged: {error}"))?;
            }
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_with_ends_in_the_middle() {
        assert_eq!(from_base64(b"QQ==QkM=", 3).unwrap(), (b"ABC".to_vec(), 8));
        assert_eq!(from_base64(b" QU\nJD", 2).unwrap().0, b"ABC");
        assert!(from_base64(b"QUJD", 4).is_err());
    }
}
