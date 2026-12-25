//! Programs with controls of their own. The editor only shows their picture, and passes on the keys and the mouse.
//!
//! An extension may start such a program for each file, and talk to it over a socket in the same way.

use serde::{Deserialize, Serialize};

pub use crate::message::{read, write};

/// The variable with a private folder for the program, which has the files below. The program removes them at its end.
pub const FOLDER: &str = "TINTWELL_STAGE";
/// Where the program connects to. It then reads a `Drive` for each frame, and writes a `Driven` with its pixels.
pub const SOCKET: &str = "socket";
/// Each line that is added to this is a file or a web page that the program wants to show.
pub const SHOWN: &str = "shown";
/// What the program starts to show something, which only adds such a line. The folder comes first in its `PATH`.
pub const OPENER: &str = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };

/// The variable with the folder that stands for a host, if the program works on a file from there.
pub const HOST: &str = "TINTWELL_HOST";

/// Asks a program for its next frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drive {
    /// The size of the picture in pixels.
    pub width: u32,
    pub height: u32,
    /// How many pixels a point has, which says how large texts should be.
    pub scale: f32,
    /// Whether to send the pixels even if they are the same as before, as the editor has them no more.
    #[serde(default)]
    pub again: bool,
    /// Whether the editor is dark, for programs that can look like what is around them.
    #[serde(default)]
    pub dark: Option<bool>,
    /// What the user did since the last frame, in this order.
    #[serde(default)]
    pub events: Vec<Input>,
    /// Answers `Driven::needs`, and nothing else: empty if it is there now, or why not.
    #[serde(default)]
    pub got: Option<String>,
}

/// Something that the user did. Places are in pixels from the top left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Move {
        x: f32,
        y: f32,
    },
    /// The mouse has left the picture.
    Leave,
    /// 0 is the left button, 1 the right one and 2 the one in the middle.
    Button {
        button: u8,
        down: bool,
    },
    /// In lines.
    Wheel {
        x: f32,
        y: f32,
    },
    /// A key by its name, such as `a`, `enter` or `f1`. One that is held comes several times.
    Key {
        key: String,
        down: bool,
    },
    /// Which of these are held from now on.
    Holding {
        control: bool,
        shift: bool,
        alt: bool,
        command: bool,
    },
    /// What the keys have typed.
    Text(String),
    /// Whether the keys go to the program.
    Focus(bool),
    /// What is in the clipboard, before a key that may paste it.
    Clipboard(String),
    /// Files that were dropped where the mouse is.
    Drop(Vec<String>),
}

/// How a program looks after that.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Driven {
    /// The size of the picture in pixels, or 0 if it is the same as before.
    pub width: u32,
    pub height: u32,
    /// How the mouse looks: `arrow`, `text`, `hand`, `cross`, `sideways` or `upwards`.
    #[serde(default)]
    pub cursor: String,
    /// What goes into the clipboard.
    #[serde(default)]
    pub copied: Option<String>,
    /// Files and web pages that the program wants to show.
    #[serde(default)]
    pub shown: Vec<String>,
    /// Whether something would be lost if it ended now.
    #[serde(default)]
    pub unsaved: bool,
    /// Whether the user has quit it.
    #[serde(default)]
    pub ended: bool,
    /// A file or folder of the host that the program needs now. It waits for the answer, and the frame comes after that.
    #[serde(default)]
    pub needs: Option<String>,
    /// In how many milliseconds to ask again if the user does nothing.
    pub wait: u32,
    /// Blue, green, red and opacity, from the top left.
    #[serde(skip)]
    pub pixels: Vec<u8>,
}
