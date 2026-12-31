//! The editor's side: starts the program of an extension, asks it, and ends it.

use std::{
    collections::HashMap,
    io::{self, BufReader, BufWriter},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::Duration,
};

use crate::{
    message::{self, Answer, Ask, Reply, Request},
    program::Driven,
};

type Then = Box<dyn FnOnce(Answer) + Send>;

/// Questions without an answer yet. None when the program has ended.
type Waiting = Arc<Mutex<Option<HashMap<u64, Then>>>>;

const ENDED: &str = "the extension stopped unexpectedly";

/// A running extension. It ends when this is dropped, and also when the editor ends in any way, because
/// its input ends then.
pub struct Process {
    child: Option<Child>,
    questions: Sender<Request>,
    waiting: Waiting,
    next: AtomicU64,
}

impl Process {
    pub fn start(program: &Path) -> io::Result<Process> {
        let mut command = Command::new(program);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // The environment may hold keys and passwords, which are none of its business.
        command.env_clear();
        // The last one is where sound goes on Linux.
        for name in ["HOME", "LANG", "PATH", "TMPDIR", "SystemRoot", "TEMP", "USERPROFILE", "XDG_RUNTIME_DIR"]
        {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let mut child = spawn(&mut command)?;
        let mut input = BufWriter::new(child.stdin.take().expect("it is a pipe"));
        let mut output = BufReader::new(child.stdout.take().expect("it is a pipe"));
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (questions, asked) = mpsc::channel::<Request>();
        // Beside the user interface, because a busy extension may not read for a while.
        thread::spawn(move || {
            for request in asked {
                if message::write(&mut input, &request, &[]).is_err() {
                    return;
                }
            }
        });
        let answered = waiting.clone();
        thread::spawn(move || {
            while let Ok((Reply { id, answer }, bytes)) = message::read::<Reply>(&mut output) {
                let then = answered.lock().expect("not poisoned").as_mut().and_then(|w| w.remove(&id));
                if let Some(then) = then {
                    then(checked(answer, bytes));
                }
            }
            let left = answered.lock().expect("not poisoned").take();
            left.into_iter().flatten().for_each(|(_, then)| then(Answer::failed(ENDED)));
        });
        Ok(Process { child: Some(child), questions, waiting, next: AtomicU64::new(0) })
    }

    /// A number for a file that this process should open.
    pub fn new_document(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Asks something. The answer arrives on another thread, and always does.
    pub fn ask(&self, document: u64, ask: Ask, then: impl FnOnce(Answer) + Send + 'static) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        match self.waiting.lock().expect("not poisoned").as_mut() {
            Some(waiting) => drop(waiting.insert(id, Box::new(then))),
            None => return then(Answer::failed(ENDED)),
        }
        let _ = self.questions.send(Request { id, document, ask });
    }

    pub fn close(&self, document: u64) {
        let _ = self.questions.send(Request { id: u64::MAX, document, ask: Ask::Close });
    }

    pub fn has_ended(&self) -> bool {
        self.waiting.lock().expect("not poisoned").is_none()
    }

    pub fn id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // It has nothing to save, so it need not end by itself.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A file that was just written can count as busy for a moment, while another thread starts a program.
fn spawn(command: &mut Command) -> io::Result<Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

/// Answers come from another program, so nothing in them is taken for granted.
fn checked(answer: Answer, bytes: Vec<u8>) -> Answer {
    let valid = match &answer {
        Answer::Opened { pages, picture, solid, .. } => {
            let fine = |size: f32| size.is_finite() && size > 0.;
            let solid = solid.as_ref().is_none_or(|solid| {
                solid.first < solid.steps && solid.choices.iter().all(|c| c.first < c.options.len())
            });
            solid && (!picture || pages.len() == 1) && pages.iter().all(|p| fine(p.width) && fine(p.height))
        }
        Answer::Drawn { width, height, .. } | Answer::Seen { width, height, .. } => {
            *width > 0 && *height > 0 && *width as usize * *height as usize * 4 == bytes.len()
        }
        Answer::Shown { width, height, .. } => *width as usize * *height as usize * 4 == bytes.len(),
        Answer::Driven(driven) => driven.width as usize * driven.height as usize * 4 == bytes.len(),
        Answer::Text(text) => text.is_valid(),
        Answer::Form(form) => form.is_valid(),
        Answer::Notebook(notebook) => notebook.is_valid(),
        Answer::Board(board) => board.is_valid(),
        _ => true,
    };
    match answer {
        _ if !valid => Answer::failed("the extension gave an answer that makes no sense"),
        Answer::Drawn { width, height, .. } => Answer::Drawn { width, height, pixels: bytes },
        Answer::Shown { width, height, at, playing, again, .. } => {
            Answer::Shown { width, height, at, playing, again, pixels: bytes }
        }
        Answer::Seen { width, height, seen, .. } => Answer::Seen { width, height, seen, pixels: bytes },
        Answer::Driven(driven) => Answer::Driven(Driven { pixels: bytes, ..driven }),
        answer => answer,
    }
}
