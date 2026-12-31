//! Pages with lists, texts, fields and buttons, for what is not in a file, such as the pull requests of a
//! repository. The extension says what is on the page and what a press leads to, and the editor draws it. What
//! is typed into the fields stays in the editor until a button brings it along.

use serde::{Deserialize, Serialize};

use crate::{
    form::{Ink, Note},
    notebook::{Block, Style},
};

/// The user pressed something.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Press {
    /// Which row or button. Empty at first.
    pub id: String,
    /// What is in the fields of the page, by their ids.
    #[serde(default)]
    pub texts: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    /// The same as long as it is the same page, which then stays where it was scrolled to.
    pub page: String,
    pub title: String,
    /// Where the user can go from every page.
    #[serde(default)]
    pub tabs: Vec<Button>,
    /// The tab that the page belongs to.
    #[serde(default)]
    pub tab: String,
    /// What to press to go back, if there is a way back.
    #[serde(default)]
    pub back: String,
    pub parts: Vec<Part>,
    /// How the last press went, if that has to be said.
    #[serde(default)]
    pub note: Option<Note>,
    /// Fields whose text was used and can go.
    #[serde(default)]
    pub clear: Vec<String>,
    /// A web page to show in the browser.
    #[serde(default)]
    pub show: String,
    /// Whether files of the folder may have changed.
    #[serde(default)]
    pub has_changed_files: bool,
    /// What to press by itself after a while, if the page is still on screen, and after how many milliseconds.
    #[serde(default)]
    pub again: Option<(String, u32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Heading(String),
    Row(Row),
    /// What somebody wrote, with who and when above it.
    Words {
        #[serde(default)]
        about: String,
        blocks: Vec<Block>,
    },
    /// Lines in the font for code, such as a comparison or a log.
    Lines(Vec<(Ink, String)>),
    Field(Field),
    Buttons(Vec<Button>),
}

/// Something in a list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// Empty if it cannot be pressed.
    #[serde(default)]
    pub id: String,
    /// The color of the dot before it.
    #[serde(default)]
    pub mark: Ink,
    pub name: String,
    /// What is below the name, in small letters.
    #[serde(default)]
    pub about: String,
    /// What is at the right.
    #[serde(default)]
    pub label: String,
}

/// Something to type in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Field {
    /// Fields of different pages need different ids, since what is typed is kept.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub hint: String,
    /// What is in it at first.
    #[serde(default)]
    pub value: String,
    /// Whether it may have several lines.
    #[serde(default)]
    pub is_long: bool,
    /// Whether closing the tab should ask before the text is lost.
    #[serde(default)]
    pub is_draft: bool,
    /// What Enter presses, or Ctrl+Enter if it has several lines.
    #[serde(default)]
    pub enter: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Button {
    pub id: String,
    pub name: String,
    /// What to ask before, for what others will see or what is hard to undo.
    #[serde(default)]
    pub question: String,
}

impl Button {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Button {
        Button { id: id.into(), name: name.into(), question: String::new() }
    }

    pub fn asking(self, question: impl Into<String>) -> Button {
        Button { question: question.into(), ..self }
    }
}

impl Board {
    /// Whether it makes sense, since it comes from another program.
    pub(crate) fn is_valid(&self) -> bool {
        let is_fine = |block: &Block| match block {
            Block::Text { style: Style::Heading(size), .. } => (1..=6).contains(size),
            // Nobody has asked for pictures, whose data could be anything.
            Block::Picture(_) => false,
            _ => true,
        };
        self.parts.iter().all(|part| match part {
            Part::Words { blocks, .. } => blocks.iter().all(is_fine),
            Part::Field(field) => !field.id.is_empty(),
            _ => true,
        })
    }
}
