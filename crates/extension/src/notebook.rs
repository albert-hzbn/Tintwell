//! Notebooks: texts and code with what the code has printed and drawn. The file stays a text in the editor,
//! so saving, undoing and comparing it work as for any other text. The extension takes it apart into cells,
//! and puts it together again after each change. The editor runs the program for the code, here or on a
//! host, and only passes on what both say to each other.

use serde::{Deserialize, Serialize};

/// What the user and the running program did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Work {
    /// The text of the file, if it is not the one that the extension knows.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub acts: Vec<Act>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// What is in a cell now.
    Write {
        cell: u64,
        text: String,
    },
    Change {
        cell: u64,
        kind: Kind,
    },
    /// Adds an empty cell after another one, or at the start.
    Add {
        after: Option<u64>,
        kind: Kind,
    },
    Remove {
        cell: u64,
    },
    Move {
        cell: u64,
        up: bool,
    },
    Run {
        cells: Vec<u64>,
    },
    /// Stops the cell that runs, but keeps what is known.
    Interrupt,
    /// Forgets what was run.
    Restart,
    /// Takes away what all cells have printed.
    Clear,
    /// Lines that the program wrote.
    Heard {
        lines: Vec<String>,
    },
    /// The program is gone, or did not start.
    Ended {
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Code,
    /// Text with headings, formulas and so on.
    Words,
    /// Text that is shown as it is.
    Raw,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Notebook {
    /// What it is about, in a few words.
    pub about: String,
    /// The language of the code, as the editor calls it, such as `python`.
    pub language: String,
    /// The program that runs the code, or why there is none.
    pub program: String,
    pub can_run: bool,
    pub state: State,
    /// All cells from the top.
    pub order: Vec<u64>,
    /// Those that are new or look different.
    pub changed: Vec<Cell>,
    /// The cell to go to.
    #[serde(default)]
    pub chosen: Option<u64>,
    /// The new text of the file, if that has changed.
    #[serde(default)]
    pub text: Option<String>,
    /// Ends the program that runs.
    #[serde(default)]
    pub stop: bool,
    /// Starts a program.
    #[serde(default)]
    pub start: Option<Start>,
    /// Lines for the program.
    #[serde(default)]
    pub say: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Off,
    Starting,
    Ready,
    Busy,
}

/// How to start a program that runs code. The first that exists is taken.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Start {
    /// The name under which the editor remembers another program that the user wants.
    pub name: String,
    /// Paths in the folder of the file or one above it.
    pub near: Vec<String>,
    /// Commands.
    pub programs: Vec<String>,
    pub arguments: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub id: u64,
    pub kind: Kind,
    pub text: String,
    /// What is beside it, such as how many cells were run before.
    pub label: String,
    /// Whether it runs, or will after others.
    pub is_running: bool,
    /// For words: how they look.
    #[serde(default)]
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub outputs: Vec<Output>,
}

/// Something that a cell has printed or drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    /// Changes with the content.
    pub mark: u64,
    /// None if the editor has got the one with this mark already.
    pub shown: Option<Shown>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    Text { text: String, is_problem: bool },
    Blocks(Vec<Block>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    Text {
        style: Style,
        /// How far to the right it starts, in steps.
        #[serde(default)]
        depth: u8,
        /// What is before it, such as a number or a dot.
        #[serde(default)]
        mark: String,
        runs: Vec<Run>,
    },
    Code {
        text: String,
    },
    /// Rows of cells. The first one has the names.
    Table(Vec<Vec<Vec<Run>>>),
    Picture(Picture),
    Rule,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Plain,
    /// From 1, the largest, to 6.
    Heading(u8),
    Quote,
}

/// A part of a text that looks the same.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub text: String,
    #[serde(skip_serializing_if = "is_off")]
    pub bold: bool,
    #[serde(skip_serializing_if = "is_off")]
    pub italic: bool,
    #[serde(skip_serializing_if = "is_off")]
    pub code: bool,
    #[serde(skip_serializing_if = "is_off")]
    pub strike: bool,
    /// Where it leads, if it is a link.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link: String,
}

fn is_off(value: &bool) -> bool {
    !value
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// Such as `png` or `svg`.
    pub format: String,
    /// The file in base64.
    pub data: String,
    /// The size on the screen, if it is known.
    pub width: f32,
    pub height: f32,
}

impl Notebook {
    /// Whether it makes sense, since it comes from another program.
    pub(crate) fn is_valid(&self) -> bool {
        let picture = |p: &Picture| (0. ..1e5).contains(&p.width) && (0. ..1e5).contains(&p.height);
        let blocks = |blocks: &[Block]| {
            blocks.iter().all(|block| match block {
                Block::Picture(all) => picture(all),
                Block::Text { style: Style::Heading(size), .. } => (1..=6).contains(size),
                _ => true,
            })
        };
        let output = |output: &Output| match &output.shown {
            Some(Shown::Blocks(all)) => blocks(all),
            _ => true,
        };
        self.changed.iter().all(|cell| blocks(&cell.blocks) && cell.outputs.iter().all(output))
    }
}
