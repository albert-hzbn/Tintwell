//! A running AtomForge: starting it, asking it for frames, and letting it end.

use std::{
    ffi::OsString,
    fs, io,
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

use extension::program::{self, Drive, Driven};

/// How long it may take until AtomForge asks for its editor, which it does first of all.
const START: Duration = Duration::from_secs(20);

pub struct Running {
    child: Option<Child>,
    socket: UnixStream,
    folder: PathBuf,
    /// What AtomForge wants to show, such as its manual.
    shown: fs::File,
}

impl Running {
    pub fn start(
        program: &Path,
        file: Option<&Path>,
        folder: &Path,
        host: Option<&Path>,
    ) -> io::Result<Running> {
        let own = private_folder()?;
        let started = listen(&own).and_then(|(listener, shown)| {
            let mut command = Command::new(program);
            command.args(file).current_dir(folder).env("PATH", path_with(&own)).env(program::FOLDER, &own);
            command.envs(host.map(|host| (program::HOST, host)));
            command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let mut child = command.spawn()?;
            match wait_for(&listener, &mut child) {
                Ok(socket) => Ok(Running { child: Some(child), socket, folder: own.clone(), shown }),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    Err(error)
                }
            }
        });
        if started.is_err() {
            let _ = fs::remove_dir_all(&own);
        }
        started
    }

    /// Tells AtomForge what the user did, and waits for its next frame.
    pub fn drive(&mut self, drive: &Drive) -> io::Result<Driven> {
        let closed = |_| io::Error::other("AtomForge has ended unexpectedly");
        program::write(&mut self.socket, drive, &[]).map_err(closed)?;
        let (mut driven, pixels) = program::read::<Driven>(&mut self.socket).map_err(closed)?;
        driven.pixels = pixels;
        let mut lines = String::new();
        let _ = io::Read::read_to_string(&mut self.shown, &mut lines);
        driven.shown.extend(lines.lines().map(String::from));
        Ok(driven)
    }
}

impl Drop for Running {
    /// AtomForge sees that nobody is there any more, saves what it can recover, and ends by itself.
    fn drop(&mut self) {
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
        let (Some(mut child), folder) = (self.child.take(), self.folder.clone()) else { return };
        thread::spawn(move || {
            let _ = child.wait();
            // It does this itself, unless it has crashed.
            let _ = fs::remove_dir_all(folder);
        });
    }
}

/// A folder that only this user can enter, as who writes to the socket controls the program.
fn private_folder() -> io::Result<PathBuf> {
    let time = UNIX_EPOCH.elapsed().map_or(0, |time| time.as_nanos());
    let folder = std::env::temp_dir().join(format!("te-atomforge-{}-{time:x}", std::process::id()));
    // Fails if it exists, so nobody else can have prepared it.
    fs::DirBuilder::new().mode(0o700).create(&folder)?;
    Ok(folder)
}

/// Fills the folder, and listens there.
fn listen(folder: &Path) -> io::Result<(UnixListener, fs::File)> {
    let shown = folder.join(program::SHOWN);
    fs::write(&shown, "")?;
    // Whole paths, because the editor does not know the folder that they start from.
    let opener = format!(
        "#!/bin/sh\ncase \"$1\" in *://*) ;; *) set -- \"$(realpath -- \"$1\")\" ;; esac\nprintf '%s\\n' \"$1\" >> '{}'\n",
        shown.display().to_string().replace('\'', "'\\''")
    );
    let options = fs::OpenOptions::new().write(true).create_new(true).mode(0o700).clone();
    io::Write::write_all(&mut options.open(folder.join(program::OPENER))?, opener.as_bytes())?;
    let listener = UnixListener::bind(folder.join(program::SOCKET))?;
    listener.set_nonblocking(true)?;
    Ok((listener, fs::File::open(shown)?))
}

fn path_with(folder: &Path) -> OsString {
    let before = std::env::var_os("PATH").unwrap_or_default();
    let all = std::iter::once(folder.to_owned()).chain(std::env::split_paths(&before));
    std::env::join_paths(all).unwrap_or(before)
}

fn wait_for(listener: &UnixListener, child: &mut Child) -> io::Result<UnixStream> {
    let start = Instant::now();
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false)?;
                return Ok(socket);
            }
            Err(error) if error.kind() != io::ErrorKind::WouldBlock => return Err(error),
            Err(_) => {}
        }
        if let Some(status) = child.try_wait()? {
            return Err(io::Error::other(format!("AtomForge does not start ({status})")));
        }
        if start.elapsed() > START {
            return Err(io::Error::other("AtomForge does not answer"));
        }
        thread::sleep(Duration::from_millis(5));
    }
}
