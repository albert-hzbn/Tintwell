//! Files on other computers, through the `ssh` program. That way the user's configuration, keys,
//! agent and jump hosts apply, and the editor sees no password unless the user saved one. The other
//! computer only needs a POSIX shell and the usual tools.

pub(crate) mod changes;
mod config;
mod download;
mod files;
mod paths;
mod session;

pub use config::{known_host, known_hosts};
pub(crate) use download::{Download, Downloaded};
use files::text_of;
pub(crate) use files::{ABSENT, cksum};
pub use files::{Opened, RemoteFile};
pub use paths::{folder_of, join};

use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crate::hosts::{Host, PasswordSource};
use session::{Session, Silence};

/// Printed before every answer, because the user's shell may greet with other text.
const MARKER: &str = "tintwell-answer-7c1f";
/// How long a login without questions may take, before the user gets to see what it waits for.
const QUIET_LOGIN: Duration = Duration::from_secs(8);
const SAVED_LOGIN: Duration = Duration::from_secs(40);
/// Seconds that ssh waits for a host. Behind a jump host this also covers the time that the user
/// takes to answer the jump host's questions, so a login in a terminal gets much longer.
const CONNECT_TIMEOUT: u32 = 30;
const LOGIN_TIMEOUT: u32 = 600;
/// Logs in if nobody did yet, and then runs the command `$2` or a shell on the host `$1`. What follows is ssh
/// with its options. The login is made by a process of its own, because closing a terminal hangs up on
/// everything that was started in it, also on the ssh that leads through a jump host. The shell still ends then.
const SHELL: &str = "to=$1 run=$2; shift 2; \
    \"$@\" -O check -- \"$to\" 2>/dev/null || (trap '' HUP; exec \"$@\" -f -N -- \"$to\") || exit; \
    exec \"$@\" -t -- \"$to\" ${run:+\"$run\"}";

/// How long the shell that stays on the host may be silent, before a new command is tried instead.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshError {
    /// The user has to log in, for example with a password, or confirm a new host.
    NeedsLogin,
    /// Another program changed the file since it was read or saved here.
    Changed,
    /// A new file would replace one that is there already.
    Exists,
    Failed(String),
}

impl fmt::Display for SshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SshError::NeedsLogin => f.write_str("not logged in, or not any more"),
            SshError::Changed => f.write_str("the file was changed by another program"),
            SshError::Exists => f.write_str("there is a file with this name already"),
            SshError::Failed(text) => f.write_str(text),
        }
    }
}

impl From<io::Error> for SshError {
    fn from(error: io::Error) -> Self {
        SshError::Failed(error.to_string())
    }
}

type Result<T> = std::result::Result<T, SshError>;

/// A host as the user names it: an alias from the configuration, `user@host`, or `ssh://user@host:22`.
pub fn is_valid_host(host: &str) -> bool {
    // A leading dash would be taken for an option, which can run programs.
    !host.is_empty()
        && !host.starts_with('-')
        && !host.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// One login, shared by all commands and terminals for a host.
pub struct Connection {
    program: PathBuf,
    /// What the user calls the host.
    pub host: String,
    target: Host,
    /// Only if a password was saved for the host.
    password: Option<PasswordSource>,
    /// Holds the socket that shares the login. Only this user can enter it.
    folder: PathBuf,
    /// Keeps the login open. It ends by itself when the editor does, even after a crash.
    keeper: Mutex<Keeper>,
    /// Asks the keeper, which is faster than a new command.
    session: Mutex<Option<Session>>,
    /// The keeper does not answer on this host.
    is_mute: AtomicBool,
}

#[derive(Default)]
struct Keeper {
    child: Option<Child>,
    /// The user ended the login, so nothing should keep it open any more.
    closed: bool,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Connection {
    /// `passwords` tells where to find the password of a host that has one.
    pub fn new(program: &Path, target: Host, passwords: Option<PasswordSource>) -> Result<Connection> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        if !is_valid_host(&target.destination()) {
            return Err(SshError::Failed(format!("{:?} is not a host", target.name)));
        }
        // Short, because socket paths must be.
        let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let time = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.subsec_nanos());
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = base.join(format!("te-{}-{number}-{time:x}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // Fails if it exists, so nobody else can have prepared it.
        builder.create(&folder)?;
        Ok(Connection {
            program: program.into(),
            host: target.name.clone(),
            password: passwords.filter(|_| target.has_password),
            target,
            folder,
            keeper: Mutex::default(),
            session: Mutex::default(),
            is_mute: AtomicBool::new(false),
        })
    }

    fn socket(&self) -> PathBuf {
        self.folder.join("s")
    }

    fn options(&self, connect_timeout: u32) -> Vec<String> {
        // Regular signs of life keep firewalls and hosts from ending a quiet connection. Missing
        // answers are fine for three minutes, so that it survives a change of network or a short sleep.
        let mut options = vec![
            format!("ConnectTimeout={connect_timeout}"),
            "ServerAliveInterval=15".into(),
            "ServerAliveCountMax=12".into(),
        ];
        // Windows' ssh cannot share a login, so there every command logs in by itself.
        if cfg!(unix) {
            options.push("ControlMaster=auto".into());
            // Normally the keeper holds the login. This is for hosts that end the keeper.
            options.push("ControlPersist=600".into());
            options.push(format!("ControlPath={}", self.socket().display()));
        }
        let options = options.into_iter().flat_map(|o| ["-o".to_owned(), o]);
        options.chain(self.target.options()).collect()
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(self.options(CONNECT_TIMEOUT));
        // Questions belong in the terminal, not in a window that disappears with this command.
        command.env("SSH_ASKPASS_REQUIRE", "never");
        command
    }

    /// A command that never waits for an answer from the user. If there is a saved password, it logs in
    /// with that when necessary.
    fn quiet_command(&self) -> Command {
        let mut command = self.command();
        match &self.password {
            Some(source) => source.use_for(&self.target, &mut command),
            None => drop(command.args(["-o", "BatchMode=yes"])),
        }
        command
    }

    /// Whether this is a login for the same host, with the same settings.
    pub fn is_for(&self, target: &Host) -> bool {
        self.target == *target
    }

    /// The folder that should be opened after connecting.
    pub fn first_folder(&self) -> Option<&str> {
        self.target.folder.as_deref()
    }

    /// The program and arguments for a terminal on the host. Without a folder it starts where the
    /// host puts the user, which also works before logging in.
    pub fn shell(&self, folder: Option<&str>) -> Vec<String> {
        let run = folder.map(|f| remote_command("cd -- \"$1\"; exec \"${SHELL:-sh}\" -l", &[f]));
        let to = self.target.destination();
        let mut ssh = vec![self.program.to_string_lossy().into_owned()];
        ssh.extend(self.options(LOGIN_TIMEOUT));
        if cfg!(unix) {
            let mut words = ["sh", "-c", SHELL, "sh"].map(str::to_owned).to_vec();
            words.extend([to, run.unwrap_or_default()]);
            words.extend(ssh);
            return words;
        }
        ssh.extend(["-t".into(), "--".into(), to]);
        ssh.extend(run);
        ssh
    }

    /// The command for a program on the host that reads and writes as if it were here.
    pub fn program(&self, script: &str, args: &[&str]) -> Command {
        let mut command = self.quiet_command();
        command.args(["-T", "--", &self.target.destination(), &remote_command(script, args)]);
        command
    }

    /// Whether the user has logged in, without trying to.
    pub fn is_open(&self) -> bool {
        let mut command = self.command();
        command.args(["-O", "check", "--", &self.target.destination()]);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command.status().is_ok_and(|s| s.success())
    }

    /// Logs in if that needs no questions, and returns the home folder.
    pub fn connect(&self) -> Result<String> {
        // With a saved password there is nothing to show while it takes a while.
        let limit = if self.password.is_some() { SAVED_LOGIN } else { QUIET_LOGIN };
        self.home(Some(limit))
    }

    /// Goes on after the user has logged in. A slow host may take its time now.
    pub fn logged_in(&self) -> Result<String> {
        self.home(None)
    }

    fn home(&self, limit: Option<Duration>) -> Result<String> {
        Ok(text_of(self.run_within(limit, "cd && pwd -P", &[], None)?)?.trim_end().to_owned())
    }

    /// Makes sure that something holds the login open, also after it was lost and made again.
    fn keep(&self) {
        let mut keeper = self.keeper.lock().expect("not poisoned");
        // While somebody asks it, it is there.
        let Ok(mut session) = self.session.try_lock() else { return };
        let running = keeper.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        let answers = session.is_some() || self.is_mute.load(Ordering::Relaxed);
        if !cfg!(unix) || keeper.closed || running && answers {
            return;
        }
        if let Some(mut child) = keeper.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let started = Session::start(self.program(Session::script(), &[]), PATIENCE).ok();
        (keeper.child, *session) = started.unzip();
    }

    /// Ends the login and everything that uses it.
    pub fn close(&self) {
        let Ok(mut keeper) = self.keeper.lock() else { return };
        keeper.closed = true;
        if self.socket().exists() {
            let mut command = self.command();
            command.args(["-O", "exit", "--", &self.target.destination()]);
            command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let _ = command.status();
        }
        if let Some(mut child) = keeper.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Like `run` without input, but faster if the shell that stays on the host is free. Only for scripts
    /// that change nothing and take no time, since they may run twice and others wait.
    fn ask(&self, script: &str, args: &[&str]) -> Result<Vec<u8>> {
        if let Ok(mut session) = self.session.try_lock()
            && !self.is_mute.load(Ordering::Relaxed)
            && let Some(shell) = session.as_mut()
        {
            let args: String = args.iter().map(|arg| format!(" {}", quote(arg))).collect();
            match shell.ask(&format!("set --{args}; {script}")) {
                Ok(answer) => return Ok(answer),
                // The command below tells why.
                Err(Silence::Failed) => {}
                Err(Silence::Lost) => *session = None,
                // It stays, since it still keeps the login.
                Err(Silence::Mute) => self.is_mute.store(true, Ordering::Relaxed),
            }
        }
        self.run(script, args, None)
    }

    /// Runs a script on the host without ever asking anything, and returns what it prints.
    fn run(&self, script: &str, args: &[&str], input: Option<Vec<u8>>) -> Result<Vec<u8>> {
        self.run_within(None, script, args, input)
    }

    fn run_within(
        &self,
        limit: Option<Duration>,
        script: &str,
        args: &[&str],
        input: Option<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let mut command = self.quiet_command();
        command.args(["-T", "--", &self.target.destination()]);
        command.arg(remote_command(&format!("echo {MARKER}; {script}"), args));
        command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| SshError::Failed(format!("cannot run ssh: {e}")))?;
        if let Some(limit) = limit {
            // Some logins wait silently, for a touch of a security key or an approval in a browser.
            let start = Instant::now();
            while child.try_wait()?.is_none() {
                if start.elapsed() > limit {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(SshError::NeedsLogin);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        // Writing beside reading, since each side may wait for the other.
        let writer = child.stdin.take().zip(input).map(|(mut pipe, input)| {
            thread::spawn(move || {
                // If this fails, the script notices that something is missing.
                let _ = pipe.write_all(&input);
            })
        });
        let output = child.wait_with_output()?;
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        if !output.status.success() {
            return Err(failure(output.status, &String::from_utf8_lossy(&output.stderr)));
        }
        self.keep();
        let marker = format!("{MARKER}\n");
        let start = output.stdout.windows(marker.len()).position(|w| w == marker.as_bytes());
        let start = start.ok_or_else(|| SshError::Failed("the host gave no answer".into()))?;
        Ok(output.stdout[start + marker.len()..].to_vec())
    }
}

/// Why a command failed, from its code and what it wrote about that.
fn failure(status: ExitStatus, errors: &str) -> SshError {
    // ssh itself fails with 255. Other codes come from the script. Unless the host cannot be
    // reached, the user may be able to help: there are many ways to log in.
    let unreachable = [
        "Could not resolve",
        "Connection refused",
        "No route to host",
        "Network is unreachable",
        "Connection timed out",
        "Bad configuration",
        "Bad owner",
    ];
    if status.code() == Some(255) && !unreachable.iter().any(|u| errors.contains(u)) {
        return SshError::NeedsLogin;
    }
    let last = errors.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("the command failed");
    SshError::Failed(last.trim().to_owned())
}

/// Runs a script in `sh`, whatever the user's own shell is.
fn remote_command(script: &str, args: &[&str]) -> String {
    let mut command = format!("exec sh -c {} sh", quote(script));
    for arg in args {
        command.push(' ');
        command += &quote(arg);
    }
    command
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Why ssh gave up, from what a terminal shows. Only its own messages count, because other lines may
/// repeat what the user typed.
pub fn reason(screen: &str) -> Option<&str> {
    let known = [
        "Permission denied",
        "Host key verification failed",
        "Too many authentication failures",
        "timed out",
        "Timeout",
        "Connection closed by",
        "Connection reset by",
        "Connection refused",
        "Could not resolve",
        "No route to host",
    ];
    let mut lines = screen.lines().map(str::trim);
    lines.rfind(|l| known.iter().any(|k| l.contains(k)))
}

#[cfg(all(test, unix))]
mod tests;
