//! Extensions add features to the editor. One is a folder with a program and an `extension.json` that
//! says what it is for. The editor starts the program when it is needed, talks to it over its standard
//! input and output, and ends it when nothing uses it any more. So an extension costs nothing while it
//! is not used, may be written in any language, and cannot take the editor down with it.
//!
//! The editor uses `Store` and `Process`. Extensions written in Rust use `serve`.

pub mod board;
pub mod form;
mod manifest;
mod message;
pub mod notebook;
mod process;
pub mod program;
mod serve;
mod store;

pub use manifest::{Creates, Manifest, PROTOCOL};
pub use message::{Answer, Ask, Choice, Look, Page, Scale, Seen, Solid, Text, Video};
pub use process::Process;
pub use serve::{Session, serve};
pub use store::{Known, Store};
