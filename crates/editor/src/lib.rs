//! Editing behaviour: cursors, movement and commands. It knows nothing about the screen, so all of
//! it can be tested directly.

mod display;
mod editor;
mod lines;
mod motion;
mod pairs;
mod search;
mod tidy;

pub use display::DisplayLine;
pub use editor::{Editor, Selection};
pub use lines::{Comments, Side};
pub use motion::{Motion, apply as go_from, line_range};
pub use pairs::Typing;
pub use search::{Query, SearchOptions};
pub use tidy::{Indentation, title_case};
