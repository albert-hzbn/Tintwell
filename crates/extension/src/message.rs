//! Messages in both directions are a frame: the length of a JSON text and that of the bytes after it, as
//! little-endian 32-bit numbers, then both. The bytes are the pixels of a picture, or nothing.

use std::{
    io::{self, Read, Write},
    path::PathBuf,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    board::{Board, Press},
    form::{Fill, Form},
    notebook::{Notebook, Work},
    program::{Drive, Driven},
};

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
        /// The names of what is in the same folder, folders ending in a slash, if the file is a copy from
        /// another computer. The extension can then say that it needs one of them too.
        #[serde(default)]
        beside: Option<Vec<String>>,
        /// The folder here that stands for the whole host, for such a copy.
        #[serde(default)]
        top: Option<PathBuf>,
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
    /// Draw a solid thing as it looks from somewhere.
    Look(Look),
    /// Show a form, after a change if there is one.
    Fill(Fill),
    /// Show a page with lists and buttons, after something on it was pressed.
    Press(Press),
    /// Do something in a notebook, or only show it.
    Work(Work),
    /// Tell a program what the user did, and show how it looks then.
    Drive(Drive),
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

/// A thing in space, such as a molecule or the result of a simulation, that the user can turn around.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Solid {
    /// How many states of it there are, such as the steps of a simulation. At least one.
    pub steps: usize,
    /// The one to show first, counting from 0.
    #[serde(default)]
    pub first: usize,
    /// Different ways to show it.
    #[serde(default)]
    pub choices: Vec<Choice>,
}

/// Something that the user can choose about how a thing in space is shown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub name: String,
    /// At least one.
    pub options: Vec<String>,
    /// The option to begin with, counting from 0.
    #[serde(default)]
    pub first: usize,
}

/// How to look at a solid thing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// Counts from 0.
    pub step: usize,
    /// The size of the picture in pixels. What is empty in it should be transparent.
    pub width: u32,
    pub height: u32,
    /// How far it was turned, as a quaternion: x, y, z and w. x points right, y up and z at the user.
    pub turn: [f32; 4],
    /// 1 shows all of it.
    pub zoom: f32,
    /// How far it was moved to the right and down, in parts of the shorter side.
    pub shift: [f32; 2],
    /// Whether it is moving, so that it matters more to be fast than to be beautiful.
    pub rough: bool,
    /// The option of each choice.
    pub chosen: Vec<usize>,
    /// Where the slider is, from 0 to 1.
    pub slider: f32,
}

/// What the user sees of a solid thing, besides the picture.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// What it is, in a few words.
    pub about: String,
    /// What else is good to know, or nothing.
    #[serde(default)]
    pub note: String,
    /// What its colors mean: names with red, green and blue.
    #[serde(default)]
    pub legend: Vec<(String, [u8; 3])>,
    /// The same for numbers.
    #[serde(default)]
    pub scale: Option<Scale>,
    /// What the slider does and where it is, or none if it would do nothing.
    #[serde(default)]
    pub slider: Option<String>,
}

/// Colors for numbers, evenly from the lowest to the highest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub name: String,
    pub low: f32,
    pub high: f32,
    pub colors: Vec<[u8; 3]>,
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
        /// For a thing in space. The editor then asks to look at it instead of asking for pages.
        #[serde(default)]
        solid: Option<Solid>,
        /// For a form: the names of the files that it writes, which are in the same folder. The editor then
        /// asks to fill it.
        #[serde(default)]
        form: Option<Vec<String>>,
        /// For a notebook. The editor then brings its text.
        #[serde(default)]
        notebook: bool,
        /// For a program with controls of its own. The editor then drives it instead of asking for pages.
        #[serde(default)]
        program: bool,
        /// For pages with lists and buttons. The editor then says what was pressed.
        #[serde(default)]
        board: bool,
    },
    /// The file needs a password, or another one.
    NeedsPassword,
    /// Another file is needed first. The name is a path from the folder of the file, with slashes. The
    /// editor then asks the same again. Only for copies from another computer.
    Needs {
        name: String,
    },
    /// The pixels follow, from the top left, as blue, green, red and opacity.
    Drawn {
        width: u32,
        height: u32,
        #[serde(skip)]
        pixels: Vec<u8>,
    },
    Text(Text),
    Form(Box<Form>),
    Notebook(Box<Notebook>),
    Board(Box<Board>),
    /// How a program looks. The pixels follow as for `Drawn`.
    Driven(Driven),
    /// How a thing in space looks. The pixels follow as for `Drawn`.
    Seen {
        width: u32,
        height: u32,
        seen: Seen,
        #[serde(skip)]
        pixels: Vec<u8>,
    },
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
    /// That a file has these pages, and nothing special.
    pub fn opened(pages: Vec<Page>, picture: bool) -> Answer {
        Answer::Opened {
            pages,
            picture,
            frames: vec![],
            video: None,
            solid: None,
            form: None,
            notebook: false,
            program: false,
            board: false,
        }
    }

    pub fn failed(reason: impl ToString) -> Answer {
        Answer::Failed { reason: reason.to_string() }
    }
}

/// Writes a message as JSON and then bytes, each with its length before it.
pub fn write(out: &mut impl Write, message: &impl Serialize, bytes: &[u8]) -> io::Result<()> {
    let json = serde_json::to_vec(message)?;
    out.write_all(&(json.len() as u32).to_le_bytes())?;
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&json)?;
    out.write_all(bytes)?;
    out.flush()
}

/// Reads what `write` has written.
pub fn read<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<(T, Vec<u8>)> {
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
