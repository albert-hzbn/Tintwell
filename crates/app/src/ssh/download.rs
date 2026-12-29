//! Downloading files and whole folders from a host, piece by piece, so that their size does not matter.

use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
};

use super::{Connection, MARKER, Result, SshError, failure, files::EXPAND, remote_command};

/// Lines before the answer that are read at most, such as a greeting.
const GREETING: u64 = 1 << 20;
/// What the script says if it cannot start, unlike `tar`, which goes on without files that it cannot read.
const CANNOT_START: i32 = 9;

/// A download that is running, which others may look at and stop.
#[derive(Default)]
pub(crate) struct Download {
    arrived: AtomicU64,
    /// The size of a file, or 0 for folders, whose size nobody knows yet.
    size: AtomicU64,
    stopped: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Download {
    /// The bytes that are here, and how many there will be, if that is known.
    pub fn progress(&self) -> (u64, Option<u64>) {
        let size = self.size.load(Ordering::Relaxed);
        (self.arrived.load(Ordering::Relaxed), (size > 0).then_some(size))
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Otherwise it might wait for a host that says nothing.
        if let Some(child) = self.child.lock().expect("not poisoned").as_mut() {
            let _ = child.kill();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

/// What came of a download.
#[derive(Debug)]
pub(crate) struct Downloaded {
    pub path: PathBuf,
    /// Links in a folder, which may lead anywhere, are left out.
    pub links: usize,
    /// Why some of a folder may be missing.
    pub problem: Option<String>,
}

/// Counts what is read, and ends when the user wants that.
struct Counted<'a, R> {
    from: R,
    download: &'a Download,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.download.is_stopped() {
            return Err(io::Error::other("stopped"));
        }
        let count = self.from.read(into)?;
        self.download.arrived.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

/// Something that is not whole yet, beside where it will be. It goes away unless it is moved there.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        if self.0.is_dir() {
            let _ = fs::remove_dir_all(&self.0);
        } else {
            let _ = fs::remove_file(&self.0);
        }
    }
}

impl Connection {
    /// Copies a file, or a folder with everything in it, into a folder of this computer. `free` finds a name there
    /// that is not taken. It is asked when everything is here, since that may take hours.
    pub(crate) fn download(
        &self,
        path: &str,
        folder: &Path,
        free: impl Fn() -> io::Result<PathBuf>,
        download: &Download,
    ) -> Result<Downloaded> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let part = Part(folder.join(format!(".tintwell-{}-{number}.part", std::process::id())));
        let script = format!(
            "echo {MARKER}; {EXPAND} \
             if [ -d \"$p\" ]; then cd -- \"$p\" || exit {CANNOT_START}; echo folder; echo 0; exec tar -cf - .; fi; \
             if [ -e \"$p\" ] && [ ! -f \"$p\" ]; then echo 'not an ordinary file' >&2; exit {CANNOT_START}; fi; \
             exec 3<\"$p\" || exit {CANNOT_START}; \
             if [ -x \"$p\" ]; then echo program; else echo file; fi; wc -c <\"$p\"; exec cat <&3"
        );
        let mut command = self.quiet_command();
        command.args(["-T", "--", &self.target.destination(), &remote_command(&script, &[path])]);
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| SshError::Failed(format!("cannot run ssh: {e}")))?;
        let answer = child.stdout.take().expect("piped");
        let mut errors = child.stderr.take().expect("piped");
        *download.child.lock().expect("not poisoned") = Some(child);
        if download.is_stopped() {
            download.stop();
        }
        // Beside the answer, since the host may wait until somebody reads them.
        let errors = thread::spawn(move || {
            let mut text = vec![];
            let _ = errors.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        let received = receive(answer, &part.0, download);
        let mut child = download.child.lock().expect("not poisoned").take().expect("nobody else takes it");
        if received.is_err() {
            // Nobody reads what it has to say any more.
            let _ = child.kill();
        }
        let status = child.wait()?;
        let errors = errors.join().unwrap_or_default();
        if download.is_stopped() {
            return Err(SshError::Failed("stopped".into()));
        }
        let last = errors.lines().rfind(|line| !line.trim().is_empty()).map(|line| line.trim().to_owned());
        let (is_folder, links) = match received {
            Ok(received) => received,
            // Without an answer, the host or ssh says why. With one, what went wrong is here.
            Err(Failure::NoAnswer) if !status.success() => return Err(failure(status, &errors)),
            Err(Failure::NoAnswer) => return Err(SshError::Failed("the host gave no answer".into())),
            Err(Failure::Here(error)) => return Err(error.into()),
        };
        let problem = match status.code() {
            Some(0) => None,
            // `tar` has given what it could read. Such files may also have changed meanwhile.
            Some(1 | 2) if is_folder => Some(last.unwrap_or("some files could not be read".into())),
            _ => return Err(failure(status, &errors)),
        };
        let to = free()?;
        fs::rename(&part.0, &to)?;
        Ok(Downloaded { path: to, links, problem })
    }
}

enum Failure {
    NoAnswer,
    Here(io::Error),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Failure::Here(error)
    }
}

/// Writes the answer of the host to `part`. Returns whether it is a folder, and how many links were left out.
fn receive(
    answer: impl Read,
    part: &Path,
    download: &Download,
) -> std::result::Result<(bool, usize), Failure> {
    let mut answer = BufReader::with_capacity(1 << 16, answer);
    let mut left = GREETING;
    loop {
        match line(&mut answer, &mut left)? {
            Some(line) if line == MARKER => break,
            Some(_) => {}
            None => return Err(Failure::NoAnswer),
        }
    }
    let kind = line(&mut answer, &mut left)?.ok_or(Failure::NoAnswer)?;
    let size = line(&mut answer, &mut left)?.ok_or(Failure::NoAnswer)?;
    download.size.store(size.trim().parse().unwrap_or(0), Ordering::Relaxed);
    let mut content = Counted { from: answer, download };
    if kind == "folder" {
        fs::create_dir(part)?;
        let links = unpack(&mut content, part)?;
        // The host may wait until its last zeros are read.
        io::copy(&mut content, &mut io::sink())?;
        return Ok((true, links));
    }
    let mut file = fs::File::options().write(true).create_new(true).open(part)?;
    io::copy(&mut content, &mut file)?;
    file.flush()?;
    if kind == "program" {
        make_runnable(&file)?;
    }
    Ok((false, 0))
}

fn line(answer: &mut impl BufRead, left: &mut u64) -> io::Result<Option<String>> {
    let mut line = vec![];
    let count = answer.take(*left).read_until(b'\n', &mut line)?;
    *left -= count as u64;
    if line.pop() != Some(b'\n') {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&line).trim_end().to_owned()))
}

/// Writes the files of an archive into a new folder, and nothing outside of it, whatever their names are.
fn unpack(archive: impl Read, folder: &Path) -> io::Result<usize> {
    let mut links = 0;
    let mut archive = tar::Archive::new(archive);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let Some(inside) = inside(&entry.path()?) else { return Err(strange(&entry.path()?)) };
        if inside.as_os_str().is_empty() {
            continue;
        }
        let to = folder.join(inside);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&to)?;
            continue;
        }
        if kind.is_symlink() {
            links += 1;
            continue;
        }
        if !(kind.is_file() || kind.is_hard_link() || kind.is_contiguous() || kind.is_gnu_sparse()) {
            continue; // Such as pipes and devices.
        }
        if let Some(around) = to.parent() {
            fs::create_dir_all(around)?;
        }
        if kind.is_hard_link() {
            // Another name for a file that has arrived before.
            let other = entry.link_name()?.unwrap_or_default();
            let other = self::inside(&other).ok_or_else(|| strange(&other))?;
            fs::copy(folder.join(other), &to)?;
            continue;
        }
        let mut file = fs::File::options().write(true).create_new(true).open(&to)?;
        io::copy(&mut entry, &mut file)?;
        if entry.header().mode().is_ok_and(|mode| mode & 0o100 != 0) {
            make_runnable(&file)?;
        }
    }
    Ok(links)
}

/// A path without anything that leads out of a folder.
fn inside(path: &Path) -> Option<PathBuf> {
    let parts = path.components().filter(|part| *part != Component::CurDir);
    parts.map(|part| if let Component::Normal(name) = part { Some(name) } else { None }).collect()
}

fn strange(path: &Path) -> io::Error {
    io::Error::other(format!("{} is not a name that can be used here", path.display()))
}

#[cfg(unix)]
fn make_runnable(file: &fs::File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = file.metadata()?.permissions();
    // For those who may read it.
    let mode = permissions.mode();
    permissions.set_mode(mode | (mode & 0o444) >> 2);
    file.set_permissions(permissions)
}

#[cfg(not(unix))]
fn make_runnable(_: &fs::File) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_cannot_write_outside_of_its_folder() {
        let folder = std::env::temp_dir().join(format!("tintwell-unpack-{}", std::process::id()));
        for name in ["../out", "/out", "a/../../out"] {
            let mut header = tar::Header::new_ustar();
            // `set_path` would refuse such names.
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_size(1);
            header.set_mode(0o644);
            header.set_cksum();
            let mut archive = tar::Builder::new(vec![]);
            archive.append(&header, &b"x"[..]).unwrap();
            let archive = archive.into_inner().unwrap();
            fs::create_dir_all(folder.join("in")).unwrap();
            assert!(unpack(&archive[..], &folder.join("in")).is_err(), "{name}");
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "{name}");
            assert_eq!(fs::read_dir(folder.join("in")).unwrap().count(), 0, "{name}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
