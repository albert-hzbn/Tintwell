//! A notebook that is open: does what the user wants, and talks to the program that runs its code.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use extension::notebook::{self, Act, Kind, Notebook, Picture, Start, State, Work};
use serde_json::{Value, json};

use crate::{
    book::{self, Book, overwritten, text_of},
    words,
};

const KERNEL: &str = include_str!("kernel.py");

/// Of one output. More would only fill the file.
const MOST_PRINTED: usize = 2_000_000;

pub struct Desk {
    /// The folder of the file, if it is on this computer.
    folder: Option<PathBuf>,
    book: Option<Book>,
    /// The text of the file, as the editor has it.
    text: String,
    state: State,
    /// What runs the code.
    program: String,
    /// The cells to run after the current one.
    queue: VecDeque<u64>,
    running: Option<u64>,
    /// The cell that gets cleared by its next output.
    clears: Option<u64>,
}

fn quoted(message: Value) -> String {
    message.to_string()
}

impl Desk {
    pub fn new(folder: Option<PathBuf>) -> Desk {
        Desk {
            folder,
            book: None,
            text: String::new(),
            state: State::Off,
            program: String::new(),
            queue: VecDeque::new(),
            running: None,
            clears: None,
        }
    }

    pub fn work(&mut self, work: Work) -> Result<Notebook, String> {
        if let Some(text) = work.text.filter(|text| self.book.is_none() || *text != self.text) {
            // The old one is only gone if the new one can be read.
            Book::read(&text, None)?;
            self.book = Some(Book::read(&text, self.book.take())?);
            self.text = text;
        }
        let Some(mut book) = self.book.take() else { return Err("its text is missing".into()) };
        let mut answer = Notebook::default();
        let mut has_changed = false;
        for act in work.acts {
            has_changed |= self.act(&mut book, act, &mut answer);
        }
        self.run_next(&mut book, &mut answer);
        if has_changed {
            let text = book.text();
            if text != self.text {
                self.text.clone_from(&text);
                answer.text = Some(text);
            }
        }
        self.describe(&mut book, &mut answer);
        self.book = Some(book);
        Ok(answer)
    }

    /// Returns whether the file has to be written now.
    fn act(&mut self, book: &mut Book, act: Act, answer: &mut Notebook) -> bool {
        match act {
            Act::Write { cell, text } => {
                let Some(cell) = book.cell(cell) else { return false };
                // The editor shows it already, except for how words look.
                cell.is_changed |= cell.kind() == Kind::Words;
                cell.set_text(&text);
            }
            Act::Change { cell, kind } => {
                self.forget(cell);
                book.change(cell, kind);
                answer.chosen = Some(cell);
            }
            Act::Add { after, kind } => {
                let at = after.and_then(|after| book.find(after)).map_or(0, |at| at + 1);
                answer.chosen = Some(book.add(at, kind));
            }
            Act::Remove { cell } => {
                let Some(at) = book.find(cell) else { return false };
                self.forget(cell);
                book.cells.remove(at);
                if book.cells.is_empty() {
                    book.add(0, Kind::Code);
                }
                answer.chosen = Some(book.cells[at.min(book.cells.len() - 1)].id);
            }
            Act::Move { cell, up } => {
                let Some(at) = book.find(cell) else { return false };
                answer.chosen = Some(cell);
                let to =
                    if up { at.checked_sub(1) } else { Some(at + 1).filter(|to| *to < book.cells.len()) };
                let Some(to) = to else { return false };
                book.cells.swap(at, to);
            }
            Act::Run { cells } => {
                for id in cells {
                    let is_waiting = self.running == Some(id) || self.queue.contains(&id);
                    if let Some(cell) = book.cell(id).filter(|cell| cell.kind() == Kind::Code && !is_waiting)
                    {
                        cell.is_changed = true;
                        self.queue.push_back(id);
                    }
                }
                return false;
            }
            Act::Interrupt => {
                self.give_up(book);
                match self.state {
                    State::Busy => answer.say.push(quoted(json!({ "kind": "interrupt" }))),
                    State::Starting => {
                        answer.stop = true;
                        self.state = State::Off;
                    }
                    State::Off | State::Ready => {}
                }
                return false;
            }
            Act::Restart => {
                self.give_up(book);
                self.finish(book);
                answer.stop = true;
                self.state = State::Off;
            }
            Act::Clear => {
                for cell in book.cells.iter_mut().filter(|cell| cell.kind() == Kind::Code) {
                    cell.is_changed |= !cell.outputs.is_empty() || cell.count().is_some();
                    cell.outputs.clear();
                    cell.content.insert("execution_count".into(), Value::Null);
                }
            }
            Act::Heard { lines } => {
                let mut has_changed = false;
                for line in lines {
                    if let Ok(message) = serde_json::from_str::<Value>(&line) {
                        has_changed |= self.hear(book, message);
                    }
                    // So that the questions stay in order.
                    self.run_next(book, answer);
                }
                return has_changed;
            }
            Act::Ended { reason } => {
                let cell = self.running.or(self.queue.front().copied());
                let what = json!({ "output_type": "error", "ename": "Python has ended", "evalue": reason, "traceback": [] });
                let output = book.output(what, None);
                if let Some(cell) = cell.and_then(|id| book.cell(id)) {
                    cell.outputs.push(output);
                    cell.is_changed = true;
                }
                self.give_up(book);
                self.finish(book);
                self.state = State::Off;
            }
        }
        true
    }

    fn forget(&mut self, cell: u64) {
        self.queue.retain(|id| *id != cell);
    }

    /// Runs nothing after the current cell.
    fn give_up(&mut self, book: &mut Book) {
        for id in self.queue.drain(..) {
            book.cell(id).into_iter().for_each(|cell| cell.is_changed = true);
        }
    }

    fn finish(&mut self, book: &mut Book) {
        if let Some(cell) = self.running.take().and_then(|id| book.cell(id)) {
            cell.is_changed = true;
        }
        self.clears = None;
    }

    fn run_next(&mut self, book: &mut Book, answer: &mut Notebook) {
        if self.queue.is_empty() {
            return;
        }
        if self.state == State::Off {
            self.state = State::Starting;
            answer.start = Some(self.start(book));
        }
        while self.state == State::Ready
            && let Some(id) = self.queue.pop_front()
        {
            let Some(cell) = book.cell(id) else { continue };
            answer.say.push(quoted(json!({ "kind": "run", "cell": id, "code": cell.text() })));
            cell.is_changed = true;
            self.running = Some(id);
            self.state = State::Busy;
        }
    }

    fn start(&self, book: &Book) -> Start {
        let folder = if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" };
        let mut near: Vec<String> = [".venv", "venv"].iter().map(|name| format!("{name}/{folder}")).collect();
        if self.folder.is_some() {
            near.extend(book.kernel().and_then(installed));
        }
        Start {
            name: "python".into(),
            near,
            programs: vec!["python3".into(), "python".into()],
            arguments: vec!["-u".into(), "-c".into(), KERNEL.into()],
        }
    }

    /// Takes in what the program says. Returns whether the file has to be written now.
    fn hear(&mut self, book: &mut Book, message: Value) -> bool {
        let part = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or_default();
        let is_on = |name: &str| message.get(name).and_then(Value::as_bool).unwrap_or(false);
        let id = message.get("cell").and_then(Value::as_u64).or(self.running);
        match part("kind") {
            "ready" => {
                self.program = format!("Python {}", part("version"));
                if !part("path").is_empty() {
                    self.program += &format!(", {}", part("path"));
                }
                self.state = State::Ready;
            }
            "started" => {
                let Some(cell) = id.and_then(|id| book.cell(id)) else { return false };
                cell.outputs.clear();
                cell.content
                    .insert("execution_count".into(), message.get("count").cloned().unwrap_or_default());
                cell.is_changed = true;
            }
            "clear" => match is_on("wait") {
                true => self.clears = id,
                false => {
                    if let Some(cell) = id.and_then(|id| book.cell(id)) {
                        cell.outputs.clear();
                        cell.is_changed = true;
                    }
                }
            },
            "output" => {
                let Some(content) = message.get("output").cloned() else { return false };
                let name = Some(part("display").to_owned()).filter(|name| !name.is_empty());
                self.print(book, id, content, name, is_on("update"));
            }
            "done" => {
                if !is_on("fine") {
                    self.give_up(book);
                }
                self.finish(book);
                self.state = State::Ready;
                return true;
            }
            _ => {}
        }
        false
    }

    fn print(
        &mut self,
        book: &mut Book,
        id: Option<u64>,
        content: Value,
        name: Option<String>,
        is_update: bool,
    ) {
        let mut new = book.output(content, name);
        if is_update {
            for cell in &mut book.cells {
                for old in cell.outputs.iter_mut().filter(|old| old.name.is_some() && old.name == new.name) {
                    for part in ["data", "metadata"] {
                        old.content[part] = new.content[part].clone();
                    }
                    (old.mark, old.is_sent, cell.is_changed) = (new.mark, false, true);
                }
            }
            return;
        }
        let clears = self.clears.take_if(|clears| Some(*clears) == id).is_some();
        let Some(cell) = id.and_then(|id| book.cell(id)) else { return };
        cell.is_changed = true;
        if clears {
            cell.outputs.clear();
        }
        let is_stream = |value: &Value| value["output_type"] == "stream";
        if is_stream(&new.content) {
            let more = text_of(new.content.get("text"));
            let last = cell.outputs.last_mut();
            let last =
                last.filter(|last| is_stream(&last.content) && last.content["name"] == new.content["name"]);
            let mut text = last.as_ref().map(|last| text_of(last.content.get("text"))).unwrap_or_default();
            if text.len() > MOST_PRINTED {
                return;
            }
            text = overwritten(&(text + &more));
            if text.len() > MOST_PRINTED {
                text.push_str("\n… this is too long, so the rest is left out\n");
            }
            new.content["text"] = book::lines_of(&text);
            if let Some(last) = last {
                *last = new;
                return;
            }
        } else if let Some(Value::Object(data)) = new.content.get_mut("data") {
            // As Jupyter writes it.
            for (kind, value) in data {
                if let Value::String(text) = value
                    && (kind.starts_with("text/") || kind == "image/svg+xml")
                {
                    *value = book::lines_of(text);
                }
            }
        }
        cell.outputs.push(new);
    }

    /// Tells the editor what it does not know yet.
    fn describe(&mut self, book: &mut Book, answer: &mut Notebook) {
        let language = book.language();
        answer.can_run = language == "python";
        answer.state = self.state;
        answer.program = match self.state {
            _ if !answer.can_run => format!("Cells in {language} can be changed, but not run"),
            State::Off => "Python starts with the first cell".into(),
            State::Starting => "Python is starting".into(),
            State::Ready | State::Busy => self.program.clone(),
        };
        answer.language = language;
        let count = book.cells.len();
        answer.about = format!("{count} {}", if count == 1 { "cell" } else { "cells" });
        answer.order = book.cells.iter().map(|cell| cell.id).collect();
        for cell in book.cells.iter_mut().filter(|cell| cell.is_changed) {
            cell.is_changed = false;
            let is_running = self.running == Some(cell.id) || self.queue.contains(&cell.id);
            let (kind, text) = (cell.kind(), cell.text());
            let label = match (kind, is_running, cell.count()) {
                (Kind::Code, true, _) => "[*]".into(),
                (Kind::Code, _, Some(count)) => format!("[{count}]"),
                (Kind::Code, ..) => "[ ]".into(),
                _ => String::new(),
            };
            let blocks = match kind {
                Kind::Words => words::blocks(&text, |from| self.picture(cell, from)),
                _ => vec![],
            };
            let outputs = cell.outputs.iter_mut().map(|output| {
                let is_new = !std::mem::replace(&mut output.is_sent, true);
                notebook::Output { mark: output.mark, shown: is_new.then(|| book::shown(&output.content)) }
            });
            let outputs = outputs.collect();
            answer.changed.push(notebook::Cell {
                id: cell.id,
                kind,
                text,
                label,
                is_running,
                blocks,
                outputs,
            });
        }
    }

    /// A picture in a text, which is in the cell itself or in a file.
    fn picture(&self, cell: &book::Cell, from: &str) -> Option<Picture> {
        let known = |name: &str| match name.rsplit('.').next()?.to_lowercase().as_str() {
            "png" => Some("png"),
            "jpg" | "jpeg" => Some("jpeg"),
            "gif" => Some("gif"),
            "svg" => Some("svg"),
            _ => None,
        };
        if let Some(name) = from.strip_prefix("attachment:") {
            let kinds = cell.content.get("attachments")?.get(name)?.as_object()?;
            let found = |format| Some((format, kinds.get(&format!("image/{format}"))?.as_str()?));
            let (format, data) = ["png", "jpeg", "gif"].into_iter().find_map(found)?;
            return book::picture(format, data);
        }
        let format = known(from)?;
        let inside = Path::new(from).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        let path = self.folder.as_ref().filter(|_| inside)?.join(from);
        if std::fs::metadata(&path).ok()?.len() > 20 << 20 {
            return None;
        }
        let data = std::fs::read(&path).ok()?;
        if format == "svg" {
            Some(book::svg(&String::from_utf8(data).ok()?))
        } else {
            book::picture(format, &STANDARD.encode(data))
        }
    }
}

/// The program of a kernel that Jupyter knows on this computer.
fn installed(name: &str) -> Option<String> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    if name.is_empty() || name.starts_with('.') || !name.chars().all(is_plain) {
        return None;
    }
    let home = PathBuf::from(std::env::var_os("HOME").or(std::env::var_os("USERPROFILE"))?);
    let places = [".local/share/jupyter", "Library/Jupyter", "AppData/Roaming/jupyter"];
    places.iter().find_map(|place| {
        let text = std::fs::read(home.join(place).join("kernels").join(name).join("kernel.json")).ok()?;
        let kernel: Value = serde_json::from_slice(&text).ok()?;
        let program = kernel.get("argv")?.get(0)?.as_str()?;
        Path::new(program).is_absolute().then(|| program.to_owned())
    })
}
