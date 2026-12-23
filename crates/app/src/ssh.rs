//! Files on other computers, through the `ssh` program. That way the user's configuration, keys,
//! agent and jump hosts apply, and the editor sees no password unless the user saved one. The other
//! computer only needs a POSIX shell and the usual tools.

use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use text::Snapshot;

use crate::{
    hosts::{Host, PasswordSource},
    session::{Session, Silence},
};

const BOM: &str = "\u{feff}";
/// Printed before every answer, because the user's shell may greet with other text.
const MARKER: &str = "tintwell-answer-7c1f";
const FILE_LIMIT: usize = 50_000;
/// How long a login without questions may take, before the user gets to see what it waits for.
const QUIET_LOGIN: Duration = Duration::from_secs(8);
const SAVED_LOGIN: Duration = Duration::from_secs(40);
/// Seconds that ssh waits for a host. Behind a jump host this also covers the time that the user
/// takes to answer the jump host's questions, so a login in a terminal gets much longer.
const CONNECT_TIMEOUT: u32 = 30;
const LOGIN_TIMEOUT: u32 = 600;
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

    /// The folder that should be opened after connecting.
    pub fn first_folder(&self) -> Option<&str> {
        self.target.folder.as_deref()
    }

    /// The program and arguments for a terminal on the host. Without a folder it starts where the
    /// host puts the user, which also works before logging in.
    pub fn shell(&self, folder: Option<&str>) -> Vec<String> {
        let mut words = vec![self.program.to_string_lossy().into_owned()];
        words.extend(self.options(LOGIN_TIMEOUT));
        words.extend(["-t".into(), "--".into(), self.target.destination()]);
        if let Some(folder) = folder {
            words.push(remote_command("cd -- \"$1\"; exec \"${SHELL:-sh}\" -l", &[folder]));
        }
        words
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
            let errors = String::from_utf8_lossy(&output.stderr).into_owned();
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
            if output.status.code() == Some(255) && !unreachable.iter().any(|u| errors.contains(u)) {
                return Err(SshError::NeedsLogin);
            }
            let last = errors.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("the command failed");
            return Err(SshError::Failed(last.trim().to_owned()));
        }
        self.keep();
        let marker = format!("{MARKER}\n");
        let start = output.stdout.windows(marker.len()).position(|w| w == marker.as_bytes());
        let start = start.ok_or_else(|| SshError::Failed("the host gave no answer".into()))?;
        Ok(output.stdout[start + marker.len()..].to_vec())
    }

    /// Files below a folder, relative to it. Follows `.gitignore` where Git is available.
    pub fn files(&self, folder: &str) -> Result<Vec<String>> {
        let script = format!(
            "cd -- \"$1\" || exit 1; {{ git -c core.quotePath=false ls-files -co --exclude-standard 2>/dev/null || \
             find . \\( -name .git -o -name node_modules -o -name .cache \\) -prune -o -type f -print; }} | \
             head -n {FILE_LIMIT}"
        );
        let mut files = lines(self.run(&script, &[folder], None)?);
        files.iter_mut().for_each(|f| *f = f.strip_prefix("./").unwrap_or(f).to_owned());
        files.sort();
        files.dedup();
        Ok(files)
    }

    /// The real path of a folder and what is in it, folders ending in a slash.
    pub fn list(&self, folder: &str) -> Result<(String, Vec<String>)> {
        let script = format!("{EXPAND} cd -- \"$p\" && pwd -P && ls -1Ap");
        let mut names = lines(self.ask(&script, &[folder])?);
        if names.is_empty() {
            return Err(SshError::Failed("the host gave no answer".into()));
        }
        let folder = names.remove(0);
        names.sort_by_key(|n| (!n.ends_with('/'), n.to_lowercase()));
        Ok((folder, names))
    }

    /// Reads a file of any kind.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let script = format!("{EXPAND} exec 3<\"$p\" || exit 1; cat <&3");
        self.ask(&script, &[path])
    }

    /// Reads a file. One that does not exist yet is empty and gets created on saving.
    pub fn open(self: &Arc<Self>, path: &str) -> Result<Opened> {
        let script = format!(
            "{EXPAND} if [ -d \"$p\" ]; then echo folder; cd -- \"$p\" && pwd -P; exit; fi; \
             d=$(dirname -- \"$p\"); r=$(readlink -f -- \"$p\" 2>/dev/null); \
             if [ -n \"$r\" ]; then p=$r; else d=$(cd -- \"$d\" && pwd -P) || exit 1; p=${{d%/}}/$(basename -- \"$p\"); fi; \
             if [ ! -e \"$p\" ]; then echo new; printf '%s\\n' \"$p\"; exit; fi; \
             if [ ! -f \"$p\" ]; then echo 'not an ordinary file' >&2; exit 1; fi; \
             exec 3<\"$p\" || exit 1; echo file; printf '%s\\n' \"$p\"; cat <&3"
        );
        let answer = self.ask(&script, &[path])?;
        let mut parts = answer.splitn(3, |b| *b == b'\n');
        let mut line = || text_of(parts.next().unwrap_or_default().to_vec());
        let (kind, path) = (line()?, line()?);
        let content = parts.next().unwrap_or_default();
        if kind == "folder" {
            return Ok(Opened::Folder(path));
        }
        let mut text = text_of(content.to_vec())?;
        let has_bom = text.starts_with(BOM);
        if has_bom {
            text.drain(..BOM.len());
        }
        let stamp = if kind == "new" { ABSENT.into() } else { cksum(content) };
        let state = Arc::new(Mutex::new(State { stamp, version: 0 }));
        Ok(Opened::File(RemoteFile { connection: self.clone(), path, has_bom, state }, text))
    }
}

pub enum Opened {
    File(RemoteFile, String),
    Folder(String),
}

/// `$1` with `~` replaced, in `$p`.
const EXPAND: &str = "p=$1; case $p in '~') p=$HOME;; '~/'*) p=$HOME/${p#??};; esac;";
const ABSENT: &str = "absent";

struct State {
    /// The checksum of what is on the host, as far as this editor knows.
    stamp: String,
    /// The version of the text that was saved last.
    version: u64,
}

/// A file on another computer, as this editor last saw it.
#[derive(Clone)]
pub struct RemoteFile {
    pub connection: Arc<Connection>,
    /// Absolute, with symbolic links resolved.
    pub path: String,
    has_bom: bool,
    state: Arc<Mutex<State>>,
}

impl PartialEq for RemoteFile {
    fn eq(&self, other: &Self) -> bool {
        self.connection.host == other.connection.host && self.path == other.path
    }
}

impl RemoteFile {
    /// The same place for a new text, which must not replace what is there without asking.
    pub fn for_new_text(self) -> RemoteFile {
        let state = Arc::new(Mutex::new(State { stamp: ABSENT.into(), version: 0 }));
        RemoteFile { has_bom: false, state, ..self }
    }

    /// Writes a new file and moves it into place, but only after all of it arrived.
    pub fn save(&self, text: &Snapshot, overwrite: bool) -> Result<()> {
        let mut state = self.state.lock().expect("not poisoned");
        if state.version > text.version() {
            return Ok(()); // A later save was faster.
        }
        let mut content = if self.has_bom { BOM.as_bytes().to_vec() } else { vec![] };
        text.rope().chunks().for_each(|chunk| content.extend(chunk.as_bytes()));
        let stamp = cksum(&content);
        let length = content.len().to_string();
        let (folder, name) = self.path.rsplit_once('/').unwrap_or((".", &self.path));
        let temporary = format!("{folder}/.{name}.{}.tmp", std::process::id());
        let expected = if overwrite { "any" } else { state.stamp.as_str() };
        // `cp -p` gives the new file the permissions of the old one.
        let script = "p=$1; t=$2; trap 'rm -f -- \"$t\"' EXIT; trap 'exit 1' HUP INT TERM; \
            if [ -e \"$p\" ]; then cp -p -- \"$p\" \"$t\" || exit 1; fi; \
            cat >\"$t\" || exit 1; n=$(wc -c <\"$t\"); \
            if [ \"$((n))\" != \"$3\" ]; then echo 'the connection broke while saving' >&2; exit 1; fi; \
            if [ \"$4\" != any ]; then now=absent; \
            if [ -e \"$p\" ]; then s=$(cksum <\"$p\") || exit 1; set -- \"$1\" \"$2\" \"$3\" \"$4\" $s; now=\"$5 $6\"; fi; \
            if [ \"$now\" != \"$4\" ]; then echo changed; exit; fi; fi; \
            mv -f -- \"$t\" \"$p\" || exit 1; echo saved";
        let answer =
            self.connection.run(script, &[&self.path, &temporary, &length, expected], Some(content))?;
        match text_of(answer)?.trim_end() {
            "saved" => {
                *state = State { stamp, version: text.version() };
                Ok(())
            }
            "changed" if expected == ABSENT => Err(SshError::Exists),
            "changed" => Err(SshError::Changed),
            other => Err(SshError::Failed(format!("unexpected answer: {other}"))),
        }
    }
}

fn text_of(bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes).map_err(|_| {
        SshError::Failed("the file is not UTF-8 text, which is all that is supported so far".into())
    })
}

fn lines(bytes: Vec<u8>) -> Vec<String> {
    String::from_utf8_lossy(&bytes).lines().map(str::to_owned).collect()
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

/// What the POSIX `cksum` command prints for these bytes.
fn cksum(bytes: &[u8]) -> String {
    let mut crc = 0u32;
    let mut add = |byte: u8| {
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            crc = if crc >> 31 == 1 { crc << 1 ^ 0x04c1_1db7 } else { crc << 1 };
        }
    };
    bytes.iter().for_each(|b| add(*b));
    let mut length = bytes.len();
    while length > 0 {
        add(length as u8);
        length >>= 8;
    }
    format!("{} {}", !crc, bytes.len())
}

/// A part of an ssh configuration that is for some hosts.
struct Block {
    /// Names and patterns. Empty for `Match`, and for what comes before the first host.
    hosts: Vec<String>,
    options: Vec<(String, String)>,
}

/// The hosts that an ssh configuration names, following its includes.
pub fn known_hosts(config: &Path) -> Vec<String> {
    let mut hosts: Vec<String> = vec![];
    for host in blocks(config).into_iter().flat_map(|block| block.hosts) {
        if !is_pattern(&host) && is_valid_host(&host) && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

/// What an ssh configuration says about a host that it names, to be saved as a host of the editor's own.
/// If it says more than can be saved there, the name stays the address, so that ssh still finds the rest.
pub fn known_host(config: &Path, name: &str) -> Host {
    let mut host = Host::typed(name);
    let mut real_address = None;
    let mut has_more = false;
    for block in blocks(config) {
        if !block.hosts.iter().any(|h| h == name) {
            // These may be for this host as well. Those for every host work for its address too.
            has_more |= block.hosts.iter().any(|h| is_pattern(h) && h != "*");
            has_more |= block.hosts.is_empty() && !block.options.is_empty();
            continue;
        }
        for (key, value) in block.options {
            let place = match key.as_str() {
                "hostname" => &mut real_address,
                "user" => &mut host.user,
                "identityfile" => &mut host.identity_file,
                "proxyjump" => &mut host.proxy_jump,
                "port" => {
                    host.port = host.port.or(value.parse().ok());
                    continue;
                }
                // The editor has its own way for these.
                "connecttimeout" | "serveraliveinterval" | "serveralivecountmax" => continue,
                _ => {
                    has_more = true;
                    continue;
                }
            };
            // As in ssh, the first one counts.
            if place.is_none() {
                *place = Some(value);
            }
        }
    }
    if let Some(address) = real_address.filter(|a| !has_more && !a.contains('%') && is_valid_host(a)) {
        host.address = address;
    }
    host
}

fn is_pattern(host: &str) -> bool {
    host.contains(['*', '?', '!'])
}

fn blocks(config: &Path) -> Vec<Block> {
    let mut blocks = vec![Block { hosts: vec![], options: vec![] }];
    read_config(config, config.parent().unwrap_or(Path::new("")), 0, &mut blocks);
    blocks
}

fn read_config(path: &Path, base: &Path, depth: usize, blocks: &mut Vec<Block>) {
    let Ok(text) = fs::read_to_string(path) else { return };
    for line in text.lines().map(str::trim).filter(|line| !line.starts_with('#')) {
        let is_gap = |c: char| c.is_whitespace() || c == '=';
        let Some((key, value)) = line.split_once(is_gap) else { continue };
        let value = value.trim_matches(is_gap);
        let words = value.split(is_gap).filter(|w| !w.is_empty()).map(|w| w.trim_matches('"'));
        match key.to_lowercase().as_str() {
            "host" => blocks.push(Block { hosts: words.map(str::to_owned).collect(), options: vec![] }),
            "match" => blocks.push(Block { hosts: vec![], options: vec![] }),
            "include" if depth < 8 => {
                for file in words {
                    let file = match file.strip_prefix("~/") {
                        Some(rest) => base.parent().unwrap_or(base).join(rest),
                        None => base.join(file),
                    };
                    for file in matching(&file) {
                        // Its hosts end with it.
                        let last = blocks.last().map(|block| block.hosts.clone()).unwrap_or_default();
                        read_config(&file, base, depth + 1, blocks);
                        blocks.push(Block { hosts: last, options: vec![] });
                    }
                }
            }
            key => {
                let option = (key.to_owned(), value.trim_matches('"').to_owned());
                blocks.last_mut().expect("there is a first one").options.push(option);
            }
        }
    }
}

/// The files that a path with one `*` in its last part stands for.
fn matching(path: &Path) -> Vec<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some((start, end)) = name.split_once('*') else { return vec![path.into()] };
    let entries = path.parent().and_then(|p| fs::read_dir(p).ok()).into_iter().flatten().flatten();
    let fits = |n: &str| n.len() >= start.len() + end.len() && n.starts_with(start) && n.ends_with(end);
    let mut files: Vec<_> =
        entries.filter(|e| fits(&e.file_name().to_string_lossy())).map(|e| e.path()).collect();
    files.sort();
    files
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

/// Joins a folder and a name on the host, where paths always use slashes.
pub fn join(folder: &str, name: &str) -> String {
    if name.starts_with(['/', '~']) {
        name.into()
    } else {
        format!("{}/{name}", folder.trim_end_matches('/'))
    }
}

/// The folder that a path on the host leads to.
pub fn folder_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((folder, _)) => folder,
        None => ".",
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use text::Buffer;

    use super::*;

    /// A stand-in for ssh that runs the commands on this computer.
    fn host(name: &str) -> (PathBuf, Arc<Connection>) {
        let folder = std::env::temp_dir().join(format!("tintwell-ssh-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
        (
            folder.canonicalize().unwrap(),
            Arc::new(Connection::new(&program, Host::typed("box"), None).unwrap()),
        )
    }

    fn snapshot(text: &str) -> Snapshot {
        Buffer::new(text).snapshot()
    }

    fn open(connection: &Arc<Connection>, path: &Path) -> (RemoteFile, String) {
        match connection.open(path.to_str().unwrap()).unwrap() {
            Opened::File(file, text) => (file, text),
            Opened::Folder(path) => panic!("{path} is a folder"),
        }
    }

    #[test]
    fn what_the_configuration_says_about_a_host() {
        let folder = std::env::temp_dir().join(format!("tintwell-known-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let config = folder.join("config");
        fs::write(
            &config,
            "# HostName no\nHost web w2\n  HostName = 10.0.0.5\n\tUser root\n  Port 2200\n  IdentityFile \"~/my key\"\n\
             Include more\n  User late\nHost *\n  ServerAliveInterval 5\n  Compression yes\n",
        )
        .unwrap();
        fs::write(folder.join("more"), "Host proxied\n HostName 1.2.3.4\n User me\n ProxyCommand nc %h\n")
            .unwrap();
        assert_eq!(known_hosts(&config), ["web", "w2", "proxied"]);
        let web = known_host(&config, "web");
        assert_eq!(web.detail(), "root@10.0.0.5:2200");
        assert_eq!((web.name.as_str(), web.identity_file.as_deref()), ("web", Some("~/my key")));
        // ssh has to find the command by the name.
        assert_eq!(known_host(&config, "proxied").destination(), "me@proxied");
        fs::write(&config, "Host web\n HostName a\nHost w*\n User x\n").unwrap();
        assert_eq!(known_host(&config, "web").destination(), "web");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn checksums_match_the_command() {
        assert_eq!(cksum(b""), "4294967295 0");
        assert_eq!(cksum(b"123456789"), "930766865 9");
    }

    #[test]
    fn saving_keeps_permissions_links_and_others_changes() {
        let (folder, connection) = host("save");
        // Every character that a shell might treat specially.
        let path = folder.join("it's a \"$HOME\" `x` *.sh");
        fs::write(&path, "\u{feff}old ünï\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
        std::os::unix::fs::symlink(&path, folder.join("link")).unwrap();
        let (file, text) = open(&connection, &folder.join("link"));
        assert_eq!((file.path.as_str(), text.as_str()), (path.to_str().unwrap(), "old ünï\n"));
        file.save(&snapshot("new\n\n"), false).unwrap();
        file.save(&snapshot("newer\n"), false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}newer\n");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o750);

        fs::write(&path, "theirs").unwrap();
        assert_eq!(file.save(&snapshot("mine"), false), Err(SshError::Changed));
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
        file.save(&snapshot("mine"), true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}mine");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "no temporary files stay");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn new_files_folders_and_failures() {
        let (folder, connection) = host("new");
        let (file, text) = open(&connection, &folder.join("new.txt"));
        assert_eq!(text, "");
        fs::write(folder.join("new.txt"), "someone was faster").unwrap();
        assert_eq!(file.save(&snapshot("x"), false), Err(SshError::Exists));
        fs::write(folder.join("binary"), [0xff, 0]).unwrap();
        assert!(connection.open(folder.join("binary").to_str().unwrap()).is_err());
        assert!(connection.open("/no/such/folder/file").is_err());
        assert!(matches!(connection.open(folder.to_str().unwrap()), Ok(Opened::Folder(_))));

        fs::create_dir(folder.join("Sub")).unwrap();
        fs::write(folder.join("Sub/deep.txt"), "").unwrap();
        let (real, names) = connection.list(folder.to_str().unwrap()).unwrap();
        assert_eq!(real, folder.to_str().unwrap());
        assert_eq!(names, ["Sub/", "binary", "new.txt"]);
        assert_eq!(connection.files(&real).unwrap(), ["Sub/deep.txt", "binary", "new.txt"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_interrupted_save_changes_nothing() {
        let (folder, connection) = host("broken");
        let path = folder.join("a.txt");
        fs::write(&path, "precious").unwrap();
        let (file, _) = open(&connection, &path);
        fs::write(folder.join("a.txt"), "precious").unwrap();
        // The stand-in passes on only the start of what it gets for this name.
        let cut = Connection::new(&connection.program, Host::typed("cut"), None).unwrap();
        let file = RemoteFile { connection: Arc::new(cut), ..file };
        assert!(matches!(file.save(&snapshot("a much longer text"), false), Err(SshError::Failed(_))));
        assert_eq!(fs::read_to_string(&path).unwrap(), "precious");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn logins_that_wait_for_something_are_shown() {
        let (folder, connection) = host("touch");
        let waiting = Connection::new(&connection.program, Host::typed("touch"), None).unwrap();
        let limit = Some(Duration::from_millis(200));
        assert_eq!(waiting.run_within(limit, "true", &[], None), Err(SshError::NeedsLogin));
        assert_eq!(connection.run_within(limit, "echo hi", &[], None).unwrap(), b"hi\n");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn slow_answers_and_quiet_times_do_not_end_a_login() {
        let (folder, connection) = host("patience");
        let shell = connection.shell(None).join(" ");
        assert!(shell.contains("ConnectTimeout=600"), "{shell}");
        connection.connect().unwrap();
        let process = |c: &Connection| c.keeper.lock().unwrap().child.as_ref().map(Child::id);
        let first = process(&connection).expect("something keeps the login");
        connection.list("/").unwrap();
        assert_eq!(process(&connection), Some(first), "one is enough");
        // As when the network was gone for too long.
        let mut child = connection.keeper.lock().unwrap().child.take().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        connection.keeper.lock().unwrap().child = Some(child);
        connection.list("/").unwrap();
        assert!(process(&connection).is_some_and(|p| p != first), "the new login is kept too");
        connection.close();
        connection.list("/").unwrap();
        assert_eq!(process(&connection), None, "the user ended it");
        fs::remove_dir_all(folder).unwrap();
    }

    /// Prints how long a real host takes. `SPEED_SSH` is the program, `SPEED_FILE` a text on the host.
    #[test]
    #[ignore = "needs a host"]
    fn how_fast_a_host_answers() {
        let program = std::env::var_os("SPEED_SSH").expect("SPEED_SSH");
        let file = std::env::var("SPEED_FILE").expect("SPEED_FILE");
        let connection = Arc::new(Connection::new(Path::new(&program), Host::typed("box"), None).unwrap());
        let time = |what: &str, work: &dyn Fn()| {
            let mut times: Vec<_> = (0..9)
                .map(|_| {
                    let start = Instant::now();
                    work();
                    start.elapsed()
                })
                .collect();
            let first = times[0];
            times.sort();
            println!("{what}: first {first:.0?}, median {:.0?}, worst {:.0?}", times[4], times[8]);
        };
        let start = Instant::now();
        connection.connect().unwrap();
        println!("login: {:.0?}", start.elapsed());
        time("folder", &|| drop(connection.list(folder_of(&file)).unwrap()));
        time("text", &|| drop(connection.open(&file).unwrap()));
        time("bytes", &|| drop(connection.read(&file).unwrap()));
    }

    #[test]
    fn reasons_leave_out_what_was_typed() {
        let screen = "me@box's password: \nCode: 123456\nConnection closed by 10.0.0.1 port 22\n\n";
        assert_eq!(reason(screen), Some("Connection closed by 10.0.0.1 port 22"));
        assert_eq!(reason("Code: 123456\n"), None);
    }

    #[test]
    fn hosts_come_from_the_configuration() {
        let folder = std::env::temp_dir().join(format!("tintwell-ssh-config-{}", std::process::id()));
        fs::create_dir_all(folder.join("conf.d")).unwrap();
        fs::write(
            folder.join("config"),
            "Include conf.d/*.conf\nHost web *.internal db\n  User me\nhost=mail\nHost -x\n",
        )
        .unwrap();
        fs::write(folder.join("conf.d/work.conf"), "Host work\n").unwrap();
        assert_eq!(known_hosts(&folder.join("config")), ["work", "web", "db", "mail"]);
        assert!(Connection::new(Path::new("ssh"), Host::typed("-oProxyCommand=evil"), None).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
