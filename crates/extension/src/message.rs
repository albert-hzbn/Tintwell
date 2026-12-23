//! Messages in both directions are a frame: the length of a JSON text and that of the bytes after it, as
//! little-endian 32-bit numbers, then both. The bytes are the pixels of a picture, or nothing.

use std::{
    io::{self, Read, Write},
    path::PathBuf,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Enough for any picture that the editor asks for.
const LARGEST: usize = 256 << 20;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Request {
    pub id: u64,
    /// Chosen by the editor for each file that it opens.
    pub document: u64,
    pub ask: Ask,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Reply {
    pub id: u64,
    pub answer: Answer,
}

/// What the editor wants. Pages count from 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Read a file. It may be gone after the answer.
    Open {
        path: PathBuf,
        password: String,
    },
    /// Draw a page with this size in pixels.
    Draw {
        page: usize,
        width: u32,
        height: u32,
    },
    Text {
        page: usize,
    },
    /// Show what a video shows now, with this size in pixels.
    Watch {
        width: u32,
        height: u32,
        /// Whether to send the pixels even if they are the same as before, as the editor has them no more.
        #[serde(default)]
        again: bool,
    },
    /// Let a video go on, or stop it where it is.
    Play {
        on: bool,
    },
    /// Go to a time in a video, in milliseconds.
    Seek {
        to: u32,
    },
    /// How loud a video is, from 0 to 100.
    Volume {
        percent: u32,
    },
    /// Forget the file. This has no answer.
    Close,
}

/// The size of a page in points, which are 1/72 inch, or of a picture in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Video {
    /// In milliseconds.
    pub duration: u32,
    pub has_sound: bool,
}

/// The text of a page in reading order, for finding and copying it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
    /// Where each piece of the text ends, in bytes.
    pub ends: Vec<u32>,
    /// Where each piece is on the page: left, top, right and bottom in points. Spaces and line breaks
    /// that are not on the page have an empty box.
    pub boxes: Vec<[f32; 4]>,
}

impl Text {
    pub fn push(&mut self, piece: &str, place: [f32; 4]) {
        self.text.push_str(piece);
        self.ends.push(self.text.len() as u32);
        self.boxes.push(place);
    }

    /// Whether everything fits together, since it comes from another program.
    pub(crate) fn is_valid(&self) -> bool {
        self.ends.len() == self.boxes.len()
            && self.ends.is_sorted()
            && self.ends.last().map_or(0, |end| *end as usize) == self.text.len()
            && self.ends.iter().all(|end| self.text.is_char_boundary(*end as usize))
            && self.boxes.iter().flatten().all(|edge| edge.is_finite())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Opened {
        pages: Vec<Page>,
        /// The only page is a picture, and its size is in pixels.
        #[serde(default)]
        picture: bool,
        /// For a picture that moves, how long each of its frames stays, in milliseconds. The editor asks
        /// for the frames as if they were pages.
        #[serde(default)]
        frames: Vec<u32>,
        /// For a video. The editor then asks to watch it instead of asking for pages.
        #[serde(default)]
        video: Option<Video>,
    },
    /// The file needs a password, or another one.
    NeedsPassword,
    /// The pixels follow, from the top left, as blue, green, red and opacity.
    Drawn {
        width: u32,
        height: u32,
        #[serde(skip)]
        pixels: Vec<u8>,
    },
    Text(Text),
    /// What a video shows. The pixels follow as for `Drawn`. There are none, and no size, if the picture is
    /// the same as in the answer before.
    Shown {
        width: u32,
        height: u32,
        /// The time in the video, in milliseconds.
        at: u32,
        playing: bool,
        /// In how many milliseconds to ask again. None if nothing changes by itself.
        again: Option<u32>,
        #[serde(skip)]
        pixels: Vec<u8>,
    },
    /// The video does what it was told.
    Done,
    Failed {
        reason: String,
    },
}

impl Answer {
    pub fn failed(reason: impl ToString) -> Answer {
        Answer::Failed { reason: reason.to_string() }
    }
}

pub(crate) fn write(out: &mut impl Write, message: &impl Serialize, bytes: &[u8]) -> io::Result<()> {
    let json = serde_json::to_vec(message)?;
    out.write_all(&(json.len() as u32).to_le_bytes())?;
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&json)?;
    out.write_all(bytes)?;
    out.flush()
}

pub(crate) fn read<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<(T, Vec<u8>)> {
    let mut length = || -> io::Result<usize> {
        let mut bytes = [0; 4];
        from.read_exact(&mut bytes)?;
        let length = u32::from_le_bytes(bytes) as usize;
        if length > LARGEST { Err(io::ErrorKind::InvalidData.into()) } else { Ok(length) }
    };
    let (json, bytes) = (length()?, length()?);
    let mut read = |length: usize| -> io::Result<Vec<u8>> {
        // Grows with what arrives, so that a wrong length does not take the memory at once.
        let mut data = vec![];
        from.take(length as u64).read_to_end(&mut data)?;
        if data.len() == length { Ok(data) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
    };
    let json = read(json)?;
    let bytes = read(bytes)?;
    Ok((serde_json::from_slice(&json)?, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_broken_ones_are_refused() {
        let ask = Request { id: 7, document: 2, ask: Ask::Draw { page: 1, width: 10, height: 20 } };
        let mut sent = vec![];
        write(&mut sent, &ask, b"pixels").unwrap();
        let (got, bytes) = read::<Request>(&mut sent.as_slice()).unwrap();
        assert_eq!((got.id, got.document, got.ask, bytes.as_slice()), (7, 2, ask.ask, &b"pixels"[..]));
        assert!(read::<Request>(&mut &sent[..sent.len() - 1]).is_err());
        assert!(read::<Request>(&mut &[0xff; 64][..]).is_err());
    }

    #[test]
    fn texts_are_checked() {
        let mut text = Text::default();
        text.push("é", [0.; 4]);
        text.push("fi", [1.; 4]);
        assert!(text.is_valid());
        assert!(!Text { ends: vec![1, 4], ..text.clone() }.is_valid(), "in the middle of a character");
        assert!(!Text { ends: vec![4], ..text.clone() }.is_valid());
        assert!(!Text { boxes: vec![[f32::NAN; 4]; 2], ..text }.is_valid());
    }
}
