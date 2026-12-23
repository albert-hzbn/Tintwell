//! Editing behaviour: cursors, movement and commands. It knows nothing about the screen, so all of
//! it can be tested directly.

mod display;
mod editor;
mod lines;
mod motion;
mod search;

pub use display::DisplayLine;
pub use editor::{Editor, Selection};
pub use lines::{Comments, Side};
pub use motion::Motion;
pub use search::{Query, SearchOptions};
