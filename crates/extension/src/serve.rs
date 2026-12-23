use std::{
    cell::Cell,
    collections::HashMap,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use crate::message::{self, Answer, Ask, Page, Reply, Request, Video};

/// One file that the editor shows. Every one has its own thread.
pub struct Session<'a> {
    pub path: &'a Path,
    /// Empty unless the user typed one.
    pub password: &'a str,
    asked: &'a Receiver<(u64, Ask)>,
    /// The question that is being worked on.
    current: &'a Cell<Option<u64>>,
}

impl Session<'_> {
    fn answer(&self, answer: Answer) {
        if let Some(id) = self.current.take() {
            send(id, answer);
        }
    }

    /// The file cannot be shown.
    pub fn refuse(self, reason: impl ToString) {
        self.answer(Answer::failed(reason));
    }

    /// The file cannot be read without a password, or not with this one.
    pub fn needs_password(self) {
        self.answer(Answer::NeedsPassword);
    }

    /// Says which pages the file has, and then answers what the editor asks about them, until it is
    /// closed. Pages that do not exist are never asked for.
    pub fn show(self, pages: Vec<Page>, handle: impl FnMut(Ask) -> Answer) {
        let count = pages.len();
        self.serve(count, Answer::Opened { pages, picture: false, frames: vec![], video: None }, handle);
    }

    /// The same for a picture. If it moves, `frames` says how long each frame stays, in milliseconds, and
    /// the editor asks for frames instead of pages.
    pub fn show_picture(self, size: Page, frames: Vec<u32>, handle: impl FnMut(Ask) -> Answer) {
        let count = frames.len().max(1);
        self.serve(count, Answer::Opened { pages: vec![size], picture: true, frames, video: None }, handle);
    }

    /// The same for a video, which the editor asks to watch, play and so on. No answer may take long, so
    /// playing has to happen on other threads.
    pub fn show_video(self, size: Page, video: Video, handle: impl FnMut(Ask) -> Answer) {
        let opened = Answer::Opened { pages: vec![size], picture: true, frames: vec![], video: Some(video) };
        self.serve(1, opened, handle);
    }

    fn serve(self, count: usize, opened: Answer, mut handle: impl FnMut(Ask) -> Answer) {
        self.answer(opened);
        for (id, ask) in self.asked {
            self.current.set(Some(id));
            let exists = match ask {
                Ask::Draw { page, .. } | Ask::Text { page } => page < count,
                Ask::Watch { .. } | Ask::Play { .. } | Ask::Seek { .. } | Ask::Volume { .. } => true,
                Ask::Close => return,
                Ask::Open { .. } => false,
            };
            self.answer(if exists { handle(ask) } else { Answer::failed("there is no such page") });
        }
    }
}

fn send(id: u64, mut answer: Answer) {
    let bytes = match &mut answer {
        Answer::Drawn { pixels, .. } | Answer::Shown { pixels, .. } => std::mem::take(pixels),
        _ => vec![],
    };
    // If the editor is gone, the input ends too, and that ends everything.
    let _ = message::write(&mut io::stdout().lock(), &Reply { id, answer }, &bytes);
}

fn session(id: u64, path: PathBuf, password: String, asked: Receiver<(u64, Ask)>, view: impl Fn(Session)) {
    let current = Cell::new(Some(id));
    let session = Session { path: &path, password: &password, asked: &asked, current: &current };
    let result = catch_unwind(AssertUnwindSafe(|| view(session)));
    if result.is_ok() && current.get().is_none() {
        return;
    }
    // Only this file is lost.
    let broken = "the extension cannot handle this file";
    current.take().into_iter().for_each(|id| send(id, Answer::failed(broken)));
    asked
        .iter()
        .take_while(|(_, ask)| *ask != Ask::Close)
        .for_each(|(id, _)| send(id, Answer::failed(broken)));
}

/// The main function of an extension. Calls `view` for each file, on a thread of its own, and returns
/// when the editor does not need the extension any more. Nothing else may write to standard output.
pub fn serve(view: impl Fn(Session) + Send + Sync + 'static) {
    let view = Arc::new(view);
    let mut open: HashMap<u64, Sender<(u64, Ask)>> = HashMap::new();
    let mut input = io::stdin().lock();
    while let Ok((Request { id, document, ask }, _)) = message::read::<Request>(&mut input) {
        match ask {
            Ask::Open { path, password } => {
                let (sender, asked) = mpsc::channel();
                open.insert(document, sender);
                let view = view.clone();
                // Files may be nested deeply.
                let thread = thread::Builder::new().stack_size(32 << 20);
                let started = thread.spawn(move || session(id, path, password, asked, &*view));
                if let Err(error) = started {
                    send(id, Answer::failed(error));
                }
            }
            Ask::Close => drop(open.remove(&document)),
            ask => {
                let sent = open.get(&document).is_some_and(|sender| sender.send((id, ask)).is_ok());
                if !sent {
                    send(id, Answer::failed("the file is not open"));
                }
            }
        }
    }
}
