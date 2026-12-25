//! The editor, as who asks for frames and gets them.

use std::{
    io::{self, BufReader, BufWriter},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use extension::program::{self, Drive, Driven};

/// Asks the editor for files of the host, while a frame waits for them.
struct Host {
    top: PathBuf,
    needs: Mutex<(UnixStream, Receiver<String>)>,
}

static HOST: OnceLock<Host> = OnceLock::new();

/// The folder that stands for the host, if the program works on a file from there.
pub fn host() -> Option<&'static Path> {
    HOST.get().map(|host| host.top.as_path())
}

/// Makes sure that a file or a folder of the host is here. What is not from there needs nothing.
pub fn fetch(path: &Path) -> Result<(), String> {
    let Some(host) = HOST.get().filter(|host| path.starts_with(&host.top)) else { return Ok(()) };
    let mut needs = host.needs.lock().unwrap_or_else(|broken| broken.into_inner());
    let needed = Driven { needs: Some(path.to_string_lossy().into_owned()), ..Driven::default() };
    program::write(&mut needs.0, &needed, &[]).map_err(|error| error.to_string())?;
    match needs.1.recv() {
        Ok(problem) if problem.is_empty() => Ok(()),
        Ok(problem) => Err(problem),
        Err(_) => Err("the editor is gone".into()),
    }
}

/// What wakes the program.
pub enum Call {
    Drive(Drive),
    /// It wants to draw again itself, perhaps from another thread.
    Again,
    /// Nobody is there any more.
    Left,
}

pub struct Audience {
    answers: BufWriter<UnixStream>,
    folder: PathBuf,
}

impl Audience {
    /// Connects to the editor, if it has started this program. What it asks goes to `calls`.
    pub fn new(calls: Sender<Call>) -> Option<io::Result<Audience>> {
        let folder = PathBuf::from(std::env::var_os(program::FOLDER)?);
        let connect = || {
            let socket = UnixStream::connect(folder.join(program::SOCKET))?;
            let mut questions = BufReader::new(socket.try_clone()?);
            let (sender, got) = mpsc::channel();
            if let Some(top) = std::env::var_os(program::HOST) {
                let needs = Mutex::new((socket.try_clone()?, got));
                let _ = HOST.set(Host { top: top.into(), needs });
            }
            thread::spawn(move || {
                while let Ok((drive, _)) = program::read::<Drive>(&mut questions) {
                    if let Some(problem) = drive.got {
                        let _ = sender.send(problem);
                    } else if calls.send(Call::Drive(drive)).is_err() {
                        return;
                    }
                }
                let _ = calls.send(Call::Left);
            });
            Ok(BufWriter::with_capacity(1 << 16, socket))
        };
        Some(connect().map(|answers| Audience { answers, folder }))
    }

    pub fn answer(&mut self, driven: &Driven, pixels: &[u8]) -> io::Result<()> {
        program::write(&mut self.answers, driven, pixels)
    }
}

impl Drop for Audience {
    fn drop(&mut self) {
        tidy(&self.folder);
    }
}

/// Removes the folder, with nothing but what belongs there.
fn tidy(folder: &Path) {
    for name in [program::SOCKET, program::SHOWN, program::OPENER] {
        let _ = std::fs::remove_file(folder.join(name));
    }
    let _ = std::fs::remove_dir(folder);
}
