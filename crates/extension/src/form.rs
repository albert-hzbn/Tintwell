//! Forms, with which an extension helps to write text files. The editor shows the fields with a picture that
//! explains the chosen one, and puts what comes out into the tabs of the files. So the user can also change
//! the texts by hand, undo changes, and save as usual. The texts are all that there is to a form: every
//! question brings them along.

use serde::{Deserialize, Serialize};

/// The user did something in a form, or changed one of its files.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    /// The names and texts of those files that are open in the editor. Others may be on disk.
    pub texts: Vec<(String, String)>,
    /// The field that is explained. Empty at first.
    pub chosen: String,
    /// A field and its new value. An empty one takes the setting out of the file.
    #[serde(default)]
    pub set: Option<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Form {
    /// What the files are for, such as a material.
    #[serde(default)]
    pub title: String,
    /// More about it, in a few words.
    pub about: String,
    /// What happens with these files, in one sentence.
    #[serde(default)]
    pub summary: String,
    /// How good and how expensive the result will be. These are always on screen.
    #[serde(default)]
    pub meters: Vec<Meter>,
    pub groups: Vec<Group>,
    /// The field that is explained.
    pub chosen: String,
    pub details: Details,
    /// What else is worth knowing, and whether it is a problem.
    #[serde(default)]
    pub notes: Vec<Note>,
    /// The names and new texts of the files that change.
    #[serde(default)]
    pub files: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub text: String,
    #[serde(default)]
    pub is_problem: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// Without a name, its fields are just there, which suits the first ones.
    pub name: String,
    pub fields: Vec<Field>,
    /// Whether only its name is there at first, for settings that few people need to change.
    #[serde(default)]
    pub is_folded: bool,
    /// The most important values in it, which are beside the name while it is folded.
    #[serde(default)]
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    /// What people call it.
    pub name: String,
    /// What it is called in the file, if that is something else.
    #[serde(default)]
    pub tag: String,
    /// What it does, in one line.
    #[serde(default)]
    pub hint: String,
    pub control: Control,
    pub value: String,
    /// Whether it is in the file. Otherwise `value` is what counts without it.
    pub is_set: bool,
    /// What is wrong with the value, or nothing.
    #[serde(default)]
    pub problem: String,
    /// A better value, if there is one. The user can take it with a click.
    #[serde(default)]
    pub suggested: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// The values are `on` and `off`.
    Switch,
    /// Values, and what people call them. What is in brackets at the end of a name explains it.
    Choice(Vec<(String, String)>),
    /// Values with pictures, for the few choices that decide about everything else.
    Cards(Vec<Card>),
    Number(Range),
    /// Any text.
    Words,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub value: String,
    pub name: String,
    /// What one gets from it, in a few words.
    #[serde(default)]
    pub hint: String,
    /// It is shown small, so it should be simple.
    #[serde(default)]
    pub picture: Drawing,
}

/// Numbers that make sense, from the left end of a slider to the right one. The left end may be larger.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub from: f64,
    pub to: f64,
    /// The distance of the values on the slider.
    pub step: f64,
    /// Each step multiplies, as for 0.001, 0.01 and 0.1. `step` then counts powers of ten.
    #[serde(default)]
    pub is_power: bool,
    #[serde(default)]
    pub unit: String,
    /// The part that is usually right.
    #[serde(default)]
    pub good: Option<(f64, f64)>,
    /// What the left and the right end mean, such as `faster` and `more exact`.
    #[serde(default)]
    pub ends: Option<(String, String)>,
}

/// Explains a field.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    pub title: String,
    pub paragraphs: Vec<String>,
    /// Pictures that follow each other all the time, or a single one.
    pub pictures: Vec<Drawing>,
    /// How long each picture stays, in milliseconds.
    #[serde(default)]
    pub stays: u32,
    /// What is below the picture.
    #[serde(default)]
    pub caption: String,
}

/// How much of something there is, from 0 to 1.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    pub name: String,
    pub part: f32,
    pub label: String,
    pub color: Ink,
}

/// Colors that suit the theme of the editor, and others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    #[default]
    Text,
    Faint,
    Accent,
    Good,
    Careful,
    Bad,
    Rgb([u8; 3]),
}

/// A picture of lines and areas, 100 wide and 56 high, from the top left.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drawing(pub Vec<Shape>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Line {
        points: Vec<[f32; 2]>,
        color: Ink,
        width: f32,
        #[serde(default)]
        dashed: bool,
    },
    Area {
        points: Vec<[f32; 2]>,
        color: Ink,
        /// From 0 to 1.
        opacity: f32,
    },
    Dot {
        at: [f32; 2],
        radius: f32,
        color: Ink,
    },
    Words {
        at: [f32; 2],
        text: String,
        color: Ink,
        /// How high the letters are.
        size: f32,
        #[serde(default)]
        align: Align,
    },
}

/// Which part of a text is at its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Middle,
    Right,
}

impl Drawing {
    pub fn line(&mut self, points: Vec<[f32; 2]>, color: Ink, width: f32) -> &mut Self {
        self.0.push(Shape::Line { points, color, width, dashed: false });
        self
    }

    pub fn dashes(&mut self, from: [f32; 2], to: [f32; 2], color: Ink) -> &mut Self {
        self.0.push(Shape::Line { points: vec![from, to], color, width: 0.4, dashed: true });
        self
    }

    pub fn area(&mut self, points: Vec<[f32; 2]>, color: Ink, opacity: f32) -> &mut Self {
        self.0.push(Shape::Area { points, color, opacity });
        self
    }

    pub fn dot(&mut self, at: [f32; 2], radius: f32, color: Ink) -> &mut Self {
        self.0.push(Shape::Dot { at, radius, color });
        self
    }

    pub fn words(&mut self, at: [f32; 2], text: impl Into<String>, color: Ink, align: Align) -> &mut Self {
        self.0.push(Shape::Words { at, text: text.into(), color, size: 3., align });
        self
    }

    /// A line with a point at its end.
    pub fn arrow(&mut self, from: [f32; 2], to: [f32; 2], color: Ink, width: f32) -> &mut Self {
        let (x, y) = (to[0] - from[0], to[1] - from[1]);
        let length = x.hypot(y);
        if length < 0.3 {
            return self;
        }
        let (x, y) = (x / length, y / length);
        let head = (width * 3.5).min(length);
        let neck = [to[0] - x * head, to[1] - y * head];
        self.line(vec![from, neck], color, width);
        let half = head * 0.55;
        let sides = [[neck[0] - y * half, neck[1] + x * half], [neck[0] + y * half, neck[1] - x * half]];
        self.area(vec![to, sides[0], sides[1]], color, 1.)
    }

    /// Whether every number in it can be drawn.
    fn is_valid(&self) -> bool {
        let fine = |numbers: &[f32]| numbers.iter().all(|v| v.is_finite() && v.abs() < 1e5);
        let points = |points: &[[f32; 2]]| points.iter().all(|p| fine(p));
        self.0.iter().all(|shape| match shape {
            Shape::Line { points: all, width, .. } => points(all) && fine(&[*width]),
            Shape::Area { points: all, opacity, .. } => points(all) && fine(&[*opacity]),
            Shape::Dot { at, radius, .. } => fine(at) && fine(&[*radius]),
            Shape::Words { at, size, text, .. } => fine(at) && fine(&[*size]) && !text.contains('\n'),
        })
    }
}

impl Form {
    /// Whether it makes sense, since it comes from another program.
    pub(crate) fn is_valid(&self) -> bool {
        let is_range = |range: &Range| {
            let good = range.good.is_none_or(|(low, high)| low.is_finite() && high.is_finite());
            let ends = range.from.is_finite() && range.to.is_finite() && range.from != range.to;
            let power = !range.is_power || (range.from > 0. && range.to > 0.);
            good && ends && power && range.step > 0. && range.step.is_finite()
        };
        self.details.pictures.iter().all(Drawing::is_valid)
            && self.groups.iter().flat_map(|group| &group.fields).all(|field| match &field.control {
                Control::Number(range) => is_range(range),
                Control::Choice(options) => !options.is_empty(),
                Control::Cards(cards) => {
                    !cards.is_empty() && cards.iter().all(|card| card.picture.is_valid())
                }
                Control::Switch | Control::Words => true,
            })
    }
}
