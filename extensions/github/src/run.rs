//! Runs `gh` and `git`, and says in plain words what went wrong.

use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

/// A slow network should not hold a page forever.
const PATIENCE: Duration = Duration::from_secs(90);
/// No list, comparison or log that people read is longer.
const MOST: u64 = 32 << 20;

const MISSING: &str = "The program gh from GitHub is needed. Install it from https://cli.github.com, then run \
    \"gh auth login\" in the terminal";
const NO_LOGIN: &str =
    "You are not logged in to GitHub. Run \"gh auth login\" in the terminal, then try again";

struct Done {
    out: Vec<u8>,
    error: String,
    /// None if it was ended by something else.
    code: Option<i32>,
}

fn finish(mut command: Command, input: &str) -> std::io::Result<Done> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().expect("it is a pipe");
    let input = input.to_owned();
    // It may answer before it has read everything.
    thread::spawn(move || drop(stdin.write_all(input.as_bytes())));
    fn collect(from: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
        thread::spawn(move || {
            let mut all = vec![];
            let mut from = from.take(MOST);
            let _ = from.read_to_end(&mut all);
            all
        })
    }
    let out = collect(child.stdout.take().expect("it is a pipe"));
    let error = collect(child.stderr.take().expect("it is a pipe"));
    let end = Instant::now() + PATIENCE;
    let code = loop {
        if let Some(status) = child.try_wait()? {
            break status.code();
        }
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(5));
    };
    let error = String::from_utf8_lossy(&error.join().unwrap_or_default()).trim().to_owned();
    Ok(Done { out: out.join().unwrap_or_default(), error, code })
}

/// Asks GitHub. `folder` is for what changes files there. Values of options are written as `--name=value`, so
/// that they are never taken for options themselves.
pub fn gh(folder: Option<&Path>, args: &[&str], input: &str) -> Result<String, String> {
    let mut command = Command::new("gh");
    command.args(args).current_dir(folder.unwrap_or(&std::env::temp_dir()));
    for (name, value) in [
        ("GH_PROMPT_DISABLED", "1"),
        ("GH_NO_UPDATE_NOTIFIER", "1"),
        ("NO_COLOR", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_SSH_COMMAND", "ssh -oBatchMode=yes"),
    ] {
        command.env(name, value);
    }
    let done = finish(command, input).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => MISSING.to_owned(),
        std::io::ErrorKind::TimedOut => "GitHub did not answer in time".to_owned(),
        _ => format!("gh cannot be started: {error}"),
    })?;
    match done.code {
        Some(0) => Ok(String::from_utf8_lossy(&done.out).into_owned()),
        // What gh says for this.
        Some(4) => Err(NO_LOGIN.to_owned()),
        _ if done.error.contains("gh auth login") => Err(NO_LOGIN.to_owned()),
        _ if done.error.is_empty() => Err("gh failed without a reason".to_owned()),
        _ => Err(done.error),
    }
}

pub fn gh_json(args: &[&str]) -> Result<Value, String> {
    let text = gh(None, args, "")?;
    serde_json::from_str(&text).map_err(|_| "GitHub gave an answer that makes no sense".to_owned())
}

/// Runs git in a folder. None of the programs that the repository names is run for reading.
pub fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .current_dir(folder)
        .args(["--no-pager", "-c", "core.fsmonitor=false", "-c", "log.showSignature=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes")
        .env("LC_ALL", "C");
    let done = finish(command, "").map_err(|error| format!("git cannot be used: {error}"))?;
    match done.code {
        Some(0) => Ok(String::from_utf8_lossy(&done.out).trim_end().to_owned()),
        _ => Err(done.error),
    }
}
