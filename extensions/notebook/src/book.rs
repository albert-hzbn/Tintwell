//! The file of a notebook, version 4 of the format. What this extension does not know in it stays.

use base64::{Engine, engine::general_purpose::STANDARD};
use extension::notebook::{Block, Kind, Picture, Shown};
use serde_json::{Map, Value, json};

use crate::words;

pub struct Cell {
    /// For the editor. Files need not have any.
    pub id: u64,
    pub content: Map<String, Value>,
    /// Whether the editor has to hear about it.
    pub is_changed: bool,
    pub outputs: Vec<Output>,
}

pub struct Output {
    pub mark: u64,
    /// Whether the editor has it.
    pub is_sent: bool,
    pub content: Value,
    /// A name under which the program may change it later.
    pub name: Option<String>,
}

pub struct Book {
    /// Everything except the cells.
    top: Map<String, Value>,
    indent: String,
    ends_with_line: bool,
    pub cells: Vec<Cell>,
    next: u64,
}

/// What Jupyter writes as one text or as many lines.
pub fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(lines)) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

pub fn lines_of(text: &str) -> Value {
    text.split_inclusive('\n').collect()
}

fn new_id(number: u64) -> String {
    let time =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos() as u64);
    // Only has to differ from the others in the file.
    format!(
        "{:08x}",
        (time ^ number.wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 32
    )
}

impl Cell {
    pub fn kind(&self) -> Kind {
        match self.content.get("cell_type").and_then(Value::as_str) {
            Some("markdown") => Kind::Words,
            Some("raw") => Kind::Raw,
            _ => Kind::Code,
        }
    }

    pub fn text(&self) -> String {
        text_of(self.content.get("source"))
    }

    pub fn set_text(&mut self, text: &str) {
        self.content.insert("source".into(), lines_of(text));
    }

    pub fn count(&self) -> Option<u64> {
        self.content.get("execution_count").and_then(Value::as_u64)
    }
}

impl Book {
    pub fn read(text: &str, before: Option<Book>) -> Result<Book, String> {
        let mut top = match text.trim() {
            "" => new_top(),
            text => match serde_json::from_str(text) {
                Ok(Value::Object(top)) => top,
                Ok(_) => return Err("it is not a notebook".into()),
                Err(error) => return Err(format!("it is not valid JSON: {error}")),
            },
        };
        let version = top.get("nbformat").and_then(Value::as_u64);
        if !top.get("cells").is_some_and(Value::is_array) || version != Some(4) {
            return Err(match version {
                Some(version) if version != 4 => format!("version {version} of the format is not supported"),
                _ => "it is not a notebook".into(),
            });
        }
        // The cells are put back at their place.
        let Some(Value::Array(cells)) = top.insert("cells".into(), Value::Null) else {
            return Err(String::new());
        };
        let indent = text.lines().nth(1).map_or(" ", |line| &line[..line.len() - line.trim_start().len()]);
        let mut book = Book {
            top,
            indent: if indent.is_empty() { " ".into() } else { indent.into() },
            ends_with_line: text.trim().is_empty() || text.ends_with('\n'),
            cells: vec![],
            next: before.as_ref().map_or(1, |book| book.next),
        };
        for cell in cells {
            let Value::Object(mut content) = cell else { return Err("it has a cell that is none".into()) };
            let outputs = match content.get_mut("outputs").map(Value::take) {
                Some(Value::Array(outputs)) => outputs,
                _ => vec![],
            };
            let outputs = outputs.into_iter().map(|output| book.output(output, None)).collect();
            let id = book.number();
            book.cells.push(Cell { id, content, is_changed: true, outputs });
        }
        if let Some(before) = before {
            book.keep(before.cells);
        }
        Ok(book)
    }

    /// Cells that are as before stay the same ones for the editor, and so do those between them.
    fn keep(&mut self, mut before: Vec<Cell>) {
        let is_same = |a: &Cell, b: &Cell| {
            a.content == b.content
                && a.outputs.len() == b.outputs.len()
                && a.outputs.iter().zip(&b.outputs).all(|(a, b)| a.content == b.content)
        };
        let same = self.cells.iter().zip(&before).take_while(|(a, b)| is_same(a, b)).count();
        let most = self.cells.len().min(before.len()) - same;
        let end = self.cells.iter().rev().zip(before.iter().rev()).take(most);
        let end = end.take_while(|(a, b)| is_same(a, b)).count();
        let rest = before.split_off(before.len() - end);
        self.cells.truncate(self.cells.len() - end);
        for (index, (new, old)) in self.cells.iter_mut().zip(before).enumerate() {
            if index < same {
                *new = old;
            } else {
                new.id = old.id;
            }
        }
        self.cells.extend(rest);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn output(&mut self, content: Value, name: Option<String>) -> Output {
        Output { mark: self.number(), is_sent: false, content, name }
    }

    pub fn text(&self) -> String {
        let cells = self.cells.iter().map(|cell| {
            let mut content = cell.content.clone();
            if let Some(outputs) = content.get_mut("outputs") {
                *outputs = cell.outputs.iter().map(|output| output.content.clone()).collect();
            }
            Value::Object(content)
        });
        let mut top = self.top.clone();
        top.insert("cells".into(), cells.collect());
        let mut text = vec![];
        let format = serde_json::ser::PrettyFormatter::with_indent(self.indent.as_bytes());
        let mut writer = serde_json::Serializer::with_formatter(&mut text, format);
        let written = serde::Serialize::serialize(&top, &mut writer);
        debug_assert!(written.is_ok());
        if self.ends_with_line {
            text.push(b'\n');
        }
        String::from_utf8(text).unwrap_or_default()
    }

    pub fn find(&mut self, id: u64) -> Option<usize> {
        self.cells.iter().position(|cell| cell.id == id)
    }

    pub fn cell(&mut self, id: u64) -> Option<&mut Cell> {
        self.cells.iter_mut().find(|cell| cell.id == id)
    }

    pub fn add(&mut self, at: usize, kind: Kind) -> u64 {
        let id = self.number();
        let mut content = Map::new();
        set_kind(&mut content, kind);
        // Older files must not have any.
        if self.top.get("nbformat_minor").and_then(Value::as_u64).unwrap_or(0) >= 5 {
            content.insert("id".into(), new_id(id).into());
        }
        content.insert("metadata".into(), json!({}));
        content.insert("source".into(), json!([]));
        self.cells.insert(at.min(self.cells.len()), Cell { id, content, is_changed: true, outputs: vec![] });
        id
    }

    pub fn change(&mut self, id: u64, kind: Kind) {
        if let Some(cell) = self.cell(id).filter(|cell| cell.kind() != kind) {
            set_kind(&mut cell.content, kind);
            cell.outputs.clear();
            cell.is_changed = true;
        }
    }

    fn about(&self, path: &[&str]) -> Option<&str> {
        let mut value = self.top.get("metadata")?;
        for name in path {
            value = value.get(name)?;
        }
        value.as_str()
    }

    pub fn kernel(&self) -> Option<&str> {
        self.about(&["kernelspec", "name"])
    }

    pub fn language(&self) -> String {
        let name = self.about(&["language_info", "name"]).or(self.about(&["kernelspec", "language"]));
        let name = name.unwrap_or("python").to_lowercase();
        // The editor knows all versions as one.
        if name.contains("python") { "python".into() } else { name }
    }
}

fn set_kind(content: &mut Map<String, Value>, kind: Kind) {
    let name = match kind {
        Kind::Code => "code",
        Kind::Words => "markdown",
        Kind::Raw => "raw",
    };
    content.insert("cell_type".into(), name.into());
    if kind == Kind::Code {
        content.insert("execution_count".into(), Value::Null);
        content.insert("outputs".into(), json!([]));
    } else {
        content.shift_remove("execution_count");
        content.shift_remove("outputs");
    }
}

fn new_top() -> Map<String, Value> {
    let top = json!({
        "cells": [{
            "cell_type": "code", "execution_count": null, "id": new_id(1), "metadata": {}, "outputs": [], "source": []
        }],
        "metadata": {
            "kernelspec": { "display_name": "Python 3", "language": "python", "name": "python3" },
            "language_info": { "name": "python" }
        },
        "nbformat": 4,
        "nbformat_minor": 5
    });
    if let Value::Object(top) = top { top } else { Map::new() }
}

/// Without what tells a terminal about colors and the like.
fn without_colors(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            clean.push(letter);
        } else if letters.next_if_eq(&'[').is_some() {
            while letters.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
        } else {
            letters.next();
        }
    }
    clean
}

/// What is left on each line after going back to its start. The last line may still be written over.
pub fn overwritten(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }
    let (done, last) = text.rsplit_once('\n').map_or((None, text), |(done, last)| (Some(done), last));
    let left = |line: &str| {
        let line = line.trim_end_matches('\r');
        line.rsplit('\r').next().unwrap_or(line).to_owned()
    };
    let mut lines: Vec<String> = done.into_iter().flat_map(|done| done.split('\n')).map(left).collect();
    lines.push(left(last) + if last.ends_with('\r') { "\r" } else { "" });
    lines.join("\n")
}

/// The width and height in the first bytes of a picture.
fn size(format: &str, data: &[u8]) -> Option<(f32, f32)> {
    let number = |at: usize, count: usize| {
        data.get(at..at + count)
            .map(|bytes| bytes.iter().fold(0u32, |all, byte| all << 8 | *byte as u32) as f32)
    };
    match format {
        "png" => Some((number(16, 4)?, number(20, 4)?)),
        "gif" => Some((
            u16::from_le_bytes([*data.get(6)?, *data.get(7)?]) as f32,
            u16::from_le_bytes([*data.get(8)?, *data.get(9)?]) as f32,
        )),
        "jpeg" => {
            let mut at = 2;
            loop {
                let kind = *data.get(at + 1)?;
                if (0xc0..=0xcf).contains(&kind) && ![0xc4, 0xc8, 0xcc].contains(&kind) {
                    return Some((number(at + 7, 2)?, number(at + 5, 2)?));
                }
                at += 2 + number(at + 2, 2)? as usize;
            }
        }
        _ => None,
    }
}

/// `data` is base64. Refuses pictures that would take all of the memory.
pub fn picture(format: &str, data: &str) -> Option<Picture> {
    let data: String = data.split_whitespace().collect();
    // Enough for the size, also behind a long description in a JPEG.
    let start = &data[..data.len().min(256 << 10) / 4 * 4];
    let size = size(format, &STANDARD.decode(start).ok()?)?;
    let is_fine = size.0 >= 1. && size.1 >= 1. && size.0 * size.1 < 1e8;
    is_fine.then(|| Picture { format: format.into(), data, width: size.0, height: size.1 })
}

pub fn svg(text: &str) -> Picture {
    Picture { format: "svg".into(), data: STANDARD.encode(text), width: 0., height: 0. }
}

/// More would only make the editor slow.
const MOST_TEXT: usize = 400_000;

fn shortened(text: String) -> String {
    if text.len() <= MOST_TEXT {
        return text;
    }
    let half = MOST_TEXT / 2;
    let start = (0..=half).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    let end = (text.len() - half..text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
    format!("{}\n\n… {} characters are left out …\n\n{}", &text[..start], end - start, &text[end..])
}

/// How the editor draws something that a cell has given.
pub fn shown(output: &Value) -> Shown {
    let words = |text: String, is_problem| Shown::Text {
        text: shortened(without_colors(&text)).trim_end_matches(['\n', '\r']).to_owned(),
        is_problem,
    };
    let kind = output.get("output_type").and_then(Value::as_str);
    match kind {
        Some("stream") => {
            let is_problem = output.get("name").and_then(Value::as_str) == Some("stderr");
            return words(overwritten(&text_of(output.get("text"))), is_problem);
        }
        Some("error") => {
            let lines = output.get("traceback").and_then(Value::as_array).into_iter().flatten();
            let trace = lines.filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
            let part = |name| output.get(name).and_then(Value::as_str).unwrap_or_default();
            let text = if trace.trim().is_empty() {
                format!("{}: {}", part("ename"), part("evalue"))
            } else {
                trace
            };
            return words(text, true);
        }
        _ => {}
    }
    let data = output.get("data");
    let part = |name: &str| data.and_then(|data| data.get(name)).map(|value| text_of(Some(value)));
    for format in ["png", "jpeg", "gif"] {
        if let Some(picture) = part(&format!("image/{format}")).and_then(|data| picture(format, &data)) {
            return Shown::Blocks(vec![Block::Picture(picture)]);
        }
    }
    if let Some(text) = part("image/svg+xml") {
        return Shown::Blocks(vec![Block::Picture(svg(&text))]);
    }
    if let Some(text) = part("text/markdown") {
        return Shown::Blocks(words::blocks(&text, |_| None));
    }
    if let Some(text) = part("text/latex") {
        let text = text.trim().trim_matches('$');
        return Shown::Blocks(words::blocks(&format!("$${text}$$"), |_| None));
    }
    if let Some(text) = part("text/plain").filter(|text| !text.trim().is_empty()) {
        return words(text, false);
    }
    if let Some(text) = part("text/html").map(|html| words::plain(&html)).filter(|text| !text.is_empty()) {
        return words(text, false);
    }
    words("This can only be seen in a browser.".into(), false)
}
