//! Runs the program behind a notebook, here or on a host, and passes on what it says.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Sender, channel},
    thread,
    time::Duration,
};

use extension::notebook::Start;
use futures::{SinkExt, StreamExt, channel::mpsc};

/// What a program says.
pub enum Said {
    Line(String),
    /// It is gone, and this is why.
    Ended(String),
}

pub struct Kernel {
    child: Option<Child>,
    /// Lines for it. Another thread writes them, as it may not read for a while.
    lines: Option<Sender<String>>,
}

/// A line may hold a large picture, but not everything.
const LONGEST: u64 = 200 << 20;

impl Kernel {
    /// Starts a program that says what happens in lines.
    pub fn start(mut command: Command) -> std::io::Result<(Kernel, mpsc::Receiver<Said>)> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Stopping the editor in a terminal is not meant for it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let mut child = command.spawn()?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        };
        let (lines, asked) = channel::<String>();
        thread::spawn(move || write(input, asked.into_iter()));
        // It only prints there when it cannot start.
        let errors = thread::spawn(move || {
            let mut text = vec![];
            let _ = errors.take(64 << 10).read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        // When the editor is busy, the program has to wait.
        let (mut sender, said) = mpsc::channel(16);
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let mut line = vec![];
                match output.by_ref().take(LONGEST).read_until(b'\n', &mut line) {
                    Ok(count) if count > 0 && line.ends_with(b"\n") => {}
                    _ => break,
                }
                let line = Said::Line(String::from_utf8_lossy(&line).trim_end().to_owned());
                if futures::executor::block_on(sender.send(line)).is_err() {
                    return;
                }
            }
            drop(output);
            let errors = errors.join().unwrap_or_default();
            let reason =
                errors.lines().rfind(|line| !line.trim().is_empty()).unwrap_or("it stopped by itself");
            let _ = futures::executor::block_on(sender.send(Said::Ended(reason.trim().to_owned())));
        });
        Ok((Kernel { child: Some(child), lines: Some(lines) }, said))
    }

    pub fn say(&self, line: String) {
        self.lines.iter().for_each(|lines| drop(lines.send(line.clone())));
    }

    pub fn id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
}

fn write(mut input: ChildStdin, lines: impl Iterator<Item = String>) {
    for line in lines {
        if input.write_all(format!("{line}\n").as_bytes()).and_then(|()| input.flush()).is_err() {
            return;
        }
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        // The end of its input tells it to end, also on a host.
        self.lines = None;
        if let Some(mut child) = self.child.take() {
            thread::spawn(move || {
                for _ in 0..20 {
                    if !matches!(child.try_wait(), Ok(None)) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                let _ = child.kill();
                let _ = child.wait();
            });
        }
    }
}

/// The next lines, all that are there.
pub async fn next(said: &mut mpsc::Receiver<Said>) -> Option<Vec<Said>> {
    let mut all = vec![said.next().await?];
    while all.len() < 100
        && let Ok(more) = said.try_recv()
    {
        all.push(more);
    }
    Some(all)
}

/// The command that starts a program on this computer. `wanted` is what the user has chosen.
pub fn command(start: &Start, wanted: &str, folder: &Path) -> Result<Command, String> {
    let program = match wanted.trim() {
        "" => {
            let above = folder.ancestors().flat_map(|folder| start.near.iter().map(|near| folder.join(near)));
            let paths = std::env::var_os("PATH").unwrap_or_default();
            let paths: Vec<PathBuf> =
                std::env::split_paths(&paths).filter(|path| path.is_absolute()).collect();
            let known = start.programs.iter().flat_map(|name| {
                let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
                paths.iter().map(move |path| path.join(&name))
            });
            let found = above.chain(known).find(|path| path.is_file());
            found.ok_or("Python was not found. Install it, or click on Python above to choose one")?
        }
        wanted => match wanted.strip_prefix("~/").and_then(|rest| Some(std::env::home_dir()?.join(rest))) {
            Some(path) => path,
            None => wanted.into(),
        },
    };
    let mut command = Command::new(program);
    command.args(&start.arguments).current_dir(folder);
    Ok(command)
}

/// The same for a script on a host, with its arguments.
pub fn script(start: &Start, wanted: &str, folder: &str) -> (&'static str, Vec<String>) {
    // The PATH of a login shell is the one that people know. Conda often is only in that of a terminal.
    let script = r#"cd -- "$1" || exit 1; w=$2; n=$3; shift 3; f=
case $w in "~/"*) f=$HOME/${w#??};; ?*) f=$w;; esac
while [ "$n" -gt 0 ]; do d=$PWD
while [ -n "$d" ]; do [ -z "$f" ] && [ -x "$d/$1" ] && f=$d/$1; d=${d%/*}; done
shift; n=$((n-1)); done
n=$1; shift
while [ "$n" -gt 0 ]; do
[ -z "$f" ] && f=$("${SHELL:-sh}" -lc "command -v $1" </dev/null 2>/dev/null | tail -n 1) && [ ! -x "$f" ] && f=
shift; n=$((n-1)); done
for d in miniforge3 mambaforge miniconda3 anaconda3; do [ -z "$f" ] && [ -x "$HOME/$d/bin/python" ] && f=$HOME/$d/bin/python; done
[ -z "$f" ] && { echo 'Python was not found on the host. Click on Python above to choose one' >&2; exit 1; }
exec "$f" "$@""#;
    // These become part of a command.
    let is_plain = |name: &&String| name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let programs: Vec<String> = start.programs.iter().filter(is_plain).cloned().collect();
    let mut arguments = vec![folder.to_owned(), wanted.trim().to_owned(), start.near.len().to_string()];
    arguments.extend(start.near.iter().cloned());
    arguments.push(programs.len().to_string());
    arguments.extend(programs);
    arguments.extend(start.arguments.iter().cloned());
    (script, arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(mut said: mpsc::Receiver<Said>) -> (Vec<String>, String) {
        let (mut lines, mut end) = (vec![], String::new());
        while let Some(more) = futures::executor::block_on(next(&mut said)) {
            for one in more {
                match one {
                    Said::Line(line) => lines.push(line),
                    Said::Ended(reason) => end = reason,
                }
            }
        }
        (lines, end)
    }

    #[test]
    #[cfg(unix)]
    fn programs_are_found_and_talked_to() {
        let folder = std::env::temp_dir().join(format!("tintwell-kernel-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // The system's folder may be behind a link.
        let folder = folder.canonicalize().unwrap();
        let inner = folder.join("a b/c");
        std::fs::create_dir_all(folder.join("env/bin")).unwrap();
        std::fs::create_dir_all(&inner).unwrap();
        std::os::unix::fs::symlink("/bin/sh", folder.join("env/bin/python")).unwrap();
        let start = Start {
            near: vec!["env/bin/python".into()],
            programs: vec!["no-such-program".into(), "sh".into()],
            arguments: vec![
                "-c".into(),
                "echo $0; pwd; read x; echo \"got $x\"; echo 'the reason' >&2".into(),
            ],
            ..Start::default()
        };
        let own = folder.join("env/bin/python");
        for (near, wanted, name) in
            [(true, "", own.to_str().unwrap()), (false, "", "sh"), (true, "/bin/sh", "/bin/sh")]
        {
            let mut start = start.clone();
            if !near {
                start.near = vec!["nothing/python".into()];
            }
            let here = command(&start, wanted, &inner).unwrap();
            let (script, arguments) = script(&start, wanted, inner.to_str().unwrap());
            let mut there = Command::new("sh");
            there.args(["-c", script, "sh"]).args(arguments);
            for command in [here, there] {
                let (kernel, said) = Kernel::start(command).unwrap();
                kernel.say("some words".into());
                let (lines, end) = all(said);
                assert!(lines[0].ends_with(name), "{lines:?} {name}");
                assert!(
                    lines[1].ends_with("a b/c") && lines[2] == "got some words" && end == "the reason",
                    "{lines:?} {end}"
                );
            }
        }
        let none = Start::default();
        assert!(command(&none, "", &inner).unwrap_err().contains("not found"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
