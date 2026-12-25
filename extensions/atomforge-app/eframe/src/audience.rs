//! The editor, as who asks for frames and gets them.

use std::{
    io::{self, BufReader, BufWriter},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    thread,
};

use extension::program::{self, Drive, Driven};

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
            thread::spawn(move || {
                while let Ok((drive, _)) = program::read::<Drive>(&mut questions) {
                    if calls.send(Call::Drive(drive)).is_err() {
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
