//! A shell on the host that stays and answers one question after the other. A new `ssh` command for each
//! would take several round trips, and the time that the user's shell needs to start.

use std::{
    hash::{BuildHasher, RandomState},
    io::{self, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

/// Reads the word that ends questions, then questions, which may have several lines. What each prints is
/// followed by the word and the exit code. `read` takes no more than its line, unlike a shell that reads
/// its script from the same place.
const LOOP: &str = "IFS= read -r e || exit; printf '%s\\n' \"$e\"; c=; while IFS= read -r l; do \
    if [ \"$l\" = \"$e\" ]; then (eval \"$c\") </dev/null 2>/dev/null; printf '\\n%s %s\\n' \"$e\" \"$?\"; c=; \
    else c=\"$c$l\n\"; fi; done";

#[derive(Debug, PartialEq)]
pub enum Silence {
    /// It ran, but did not succeed.
    Failed,
    /// It answered before, but not any more.
    Lost,
    /// It never said anything. Another one would not either.
    Mute,
}

pub struct Session {
    input: ChildStdin,
    output: Receiver<Vec<u8>>,
    /// Ends questions and answers. Nobody can know it and put it into a file.
    end: String,
    is_ready: bool,
    patience: Duration,
}

impl Session {
    /// The script that the command has to run on the host.
    pub fn script() -> &'static str {
        LOOP
    }

    /// The shell ends when the session is dropped, at the latest when this process ends.
    pub fn start(mut command: Command, patience: Duration) -> io::Result<(Child, Session)> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn()?;
        let mut input = child.stdin.take().expect("piped");
        let mut from = child.stdout.take().expect("piped");
        let (sender, output) = mpsc::channel();
        thread::spawn(move || {
            let mut part = vec![0; 1 << 16];
            while let Ok(length @ 1..) = from.read(&mut part) {
                if sender.send(part[..length].to_vec()).is_err() {
                    return;
                }
            }
        });
        let random = RandomState::new();
        let end = format!("end-{:016x}{:016x}", random.hash_one(1), random.hash_one(2));
        // If this fails, the first question notices it.
        let _ = writeln!(input, "{end}");
        Ok((child, Session { input, output, end, is_ready: false, patience }))
    }

    /// Runs a script that reads nothing, and returns what it prints. After `Lost` and `Mute` the session
    /// is of no use any more.
    pub fn ask(&mut self, script: &str) -> Result<Vec<u8>, Silence> {
        let question = format!("{script}\n{}\n", self.end);
        let sent = self.input.write_all(question.as_bytes()).and_then(|()| self.input.flush());
        let lost = |ready: bool| if ready { Silence::Lost } else { Silence::Mute };
        sent.map_err(|_| lost(self.is_ready))?;
        let mut answer = vec![];
        loop {
            if !self.is_ready {
                // The user's shell may greet with other text before.
                let first = format!("{}\n", self.end);
                if let Some(at) = answer.windows(first.len()).position(|part| part == first.as_bytes()) {
                    answer.drain(..at + first.len());
                    self.is_ready = true;
                }
            }
            if self.is_ready
                && let Some((length, succeeded)) = self.finished(&answer)
            {
                answer.truncate(length);
                return if succeeded { Ok(answer) } else { Err(Silence::Failed) };
            }
            let part = self.output.recv_timeout(self.patience).map_err(|_| lost(self.is_ready))?;
            answer.extend(part);
        }
    }

    /// The length of a complete answer, and whether the script succeeded. Nothing follows it before the next question.
    fn finished(&self, answer: &[u8]) -> Option<(usize, bool)> {
        let longest = self.end.len() + 6;
        let tail = &answer[answer.len().saturating_sub(longest)..];
        let line = tail.strip_suffix(b"\n")?;
        let start = line.iter().rposition(|byte| *byte == b'\n')?;
        let code = line[start + 1..].strip_prefix(self.end.as_bytes())?.strip_prefix(b" ")?;
        Some((answer.len() - tail.len() + start, code == b"0"))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn start(script: &str) -> (Child, Session) {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        Session::start(command, Duration::from_millis(500)).unwrap()
    }

    #[test]
    fn answers_are_exact() {
        let (mut child, mut session) = start(&format!("echo Welcome; {LOOP}"));
        assert_eq!(session.ask("printf 'a\nb'").unwrap(), b"a\nb");
        assert_eq!(session.ask("printf 'a\\n\\n'").unwrap(), b"a\n\n");
        assert_eq!(session.ask("true").unwrap(), b"");
        assert_eq!(session.ask("printf '\\377\\000\\\\'").unwrap(), b"\xff\0\\");
        // Questions do not change what later ones find, and cannot take their text.
        assert_eq!(session.ask("x=1; cd /; cat; exit 3"), Err(Silence::Failed));
        assert_eq!(session.ask("echo \"$x\"; if"), Err(Silence::Failed));
        assert_eq!(session.ask("echo \"[$x]\"").unwrap(), b"[]\n");
        let large = session.ask("head -c 3000000 /dev/zero").unwrap();
        assert_eq!(large.len(), 3_000_000);
        drop(session);
        assert!(child.wait().is_ok(), "it ends without anybody who asks");
    }

    #[test]
    fn silence_does_not_last() {
        let (mut child, mut session) = start(LOOP);
        assert_eq!(session.ask("sleep 5"), Err(Silence::Lost));
        child.kill().unwrap();
        child.wait().unwrap();
        for script in ["sleep 5", "echo only this", "cat >/dev/null"] {
            let (mut child, mut session) = start(script);
            assert_eq!(session.ask("true"), Err(Silence::Mute), "{script}");
            let _ = child.kill();
            child.wait().unwrap();
        }
    }
}
