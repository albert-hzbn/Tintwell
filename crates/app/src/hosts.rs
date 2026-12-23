//! SSH hosts that the user has saved, in a JSON file that is meant to be edited by hand.
//!
//! A password in it reaches `ssh` through its own way for asking other programs: `ssh` starts the editor
//! again, which reads the file and prints the password. So it is never in an argument or a variable.

use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use serde_json::{Value, json};

use crate::ssh::is_valid_host;

const FILE_VARIABLE: &str = "TEXTEDITOR_SSH_FILE";
const HOST_VARIABLE: &str = "TEXTEDITOR_SSH_HOST";

/// How to reach a host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Host {
    /// What the user calls it.
    pub name: String,
    /// An address, or a name from the ssh configuration.
    pub address: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
    pub proxy_jump: Option<String>,
    /// Opened after connecting.
    pub folder: Option<String>,
    pub has_password: bool,
}

fn invalid(text: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

impl Host {
    /// A host as the user types it: a name from the ssh configuration, `user@host`, or
    /// `ssh://user@host:22`.
    pub fn typed(text: &str) -> Host {
        Host { name: text.into(), address: text.into(), ..Host::default() }
    }

    /// The same with its parts taken apart.
    pub fn parse(typed: &str) -> Host {
        let rest = typed.strip_prefix("ssh://").unwrap_or(typed).trim_end_matches('/');
        let (user, address) = match rest.rsplit_once('@') {
            Some((user, address)) => (Some(user.to_owned()), address),
            None => (None, rest),
        };
        let (address, port) = match address.rsplit_once(':') {
            Some((host, port)) if typed.starts_with("ssh://") && port.parse::<u16>().is_ok() => {
                (host, port.parse::<u16>().ok())
            }
            _ => (address, None),
        };
        let address = address.trim_matches(['[', ']']).to_owned();
        Host { name: typed.into(), address, user, port, ..Host::default() }
    }

    fn from_json(entry: &Value) -> io::Result<Host> {
        let text = |name: &str| match entry.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.trim().to_owned()).filter(|t| !t.is_empty())),
            Some(_) => Err(invalid(format!("{name:?} must be a text in quotes"))),
        };
        let address = text("host")?.ok_or_else(|| invalid("a host has no \"host\"".into()))?;
        let name = text("name")?.unwrap_or_else(|| address.clone());
        let port = match entry.get("port") {
            None | Some(Value::Null) => None,
            Some(port) => {
                let number = port.as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0);
                Some(
                    number
                        .ok_or_else(|| invalid(format!("{name}: \"port\" must be a number up to 65535")))?,
                )
            }
        };
        let has_password = entry.get("password").and_then(Value::as_str).is_some_and(|p| !p.is_empty());
        let host = Host {
            user: text("user")?,
            port,
            identity_file: text("identityFile")?,
            proxy_jump: text("proxyJump")?,
            folder: text("folder")?,
            has_password,
            name,
            address,
        };
        // Anything that ssh could take for an option could run programs.
        let words = [Some(&host.address), host.user.as_ref(), host.proxy_jump.as_ref()];
        if let Some(word) = words.into_iter().flatten().find(|word| !is_valid_host(word)) {
            return Err(invalid(format!("{}: {word:?} is not valid", host.name)));
        }
        Ok(host)
    }

    /// What ssh calls it.
    pub fn destination(&self) -> String {
        match &self.user {
            Some(user) => format!("{user}@{}", self.address),
            None => self.address.clone(),
        }
    }

    /// Options for ssh, besides the destination.
    pub fn options(&self) -> Vec<String> {
        let mut options = vec![];
        if let Some(port) = self.port {
            options.extend(["-p".to_owned(), port.to_string()]);
        }
        if let Some(file) = &self.identity_file {
            let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
            let file = match (file.strip_prefix("~/"), home) {
                (Some(rest), Some(home)) => Path::new(&home).join(rest).to_string_lossy().into_owned(),
                _ => file.clone(),
            };
            options.extend(["-i".to_owned(), file]);
        }
        if let Some(jump) = &self.proxy_jump {
            options.extend(["-J".to_owned(), jump.clone()]);
        }
        options
    }

    /// The destination and port, for the list of hosts.
    pub fn detail(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{port}", self.destination()),
            None => self.destination(),
        }
    }
}

fn entries(file: &Path) -> io::Result<Vec<Value>> {
    let text = match fs::read(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error),
    };
    let mut all: Value = serde_json::from_slice(&text)?;
    match all.get_mut("hosts").map(Value::take) {
        Some(Value::Array(hosts)) => Ok(hosts),
        _ => Err(invalid("it needs a list named \"hosts\"".into())),
    }
}

/// The saved hosts. A file that does not exist has none.
pub fn read(file: &Path) -> io::Result<Vec<Host>> {
    let hosts = entries(file)?.iter().map(Host::from_json).collect::<io::Result<Vec<_>>>()?;
    if hosts.iter().any(|h| h.has_password) {
        make_private(file)?;
    }
    Ok(hosts)
}

/// Keeps other users of the computer from reading the file.
fn make_private(file: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(file)?.permissions().mode();
        if mode & 0o077 != 0 {
            fs::set_permissions(file, fs::Permissions::from_mode(mode & 0o700))?;
        }
    }
    let _ = file;
    Ok(())
}

fn write(file: &Path, hosts: &Value) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension(format!("{}.tmp", std::process::id()));
    let _ = fs::remove_file(&new);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&new)?;
    out.write_all(&serde_json::to_vec_pretty(hosts)?)?;
    out.write_all(b"\n")?;
    fs::rename(&new, file)
}

/// Creates the file with an example, unless there is one.
pub fn create(file: &Path) -> io::Result<()> {
    if file.exists() {
        return Ok(());
    }
    let example = json!({
        "name": "Example",
        "host": "example.com",
        "user": "me",
        "port": 22,
        "identityFile": "~/.ssh/id_ed25519",
        "proxyJump": "",
        "folder": "~",
        "password": ""
    });
    write(file, &json!({ "hosts": [example] }))
}

/// Changes the list in the file and keeps everything else that is in it.
fn change(file: &Path, change: impl FnOnce(&mut Vec<Value>) -> io::Result<()>) -> io::Result<()> {
    let mut all = match fs::read(file) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => json!({ "hosts": [] }),
        Err(error) => return Err(error),
    };
    let hosts = all.get_mut("hosts").and_then(Value::as_array_mut);
    change(hosts.ok_or_else(|| invalid("it needs a list named \"hosts\"".into()))?)?;
    write(file, &all)
}

fn is_named(entry: &Value, name: &str) -> bool {
    Host::from_json(entry).is_ok_and(|host| host.name == name)
}

/// Adds a host that the user typed.
pub fn add(file: &Path, typed: &str) -> io::Result<()> {
    save(file, None, &Host::parse(typed), "")
}

/// Saves a host, in the place of the one with the name `old` if there is one.
pub fn save(file: &Path, old: Option<&str>, host: &Host, password: &str) -> io::Result<()> {
    change(file, |hosts| {
        let index = old.and_then(|old| hosts.iter().position(|entry| is_named(entry, old)));
        let is_taken = |(i, entry)| Some(i) != index && is_named(entry, &host.name);
        if hosts.iter().enumerate().any(is_taken) {
            return Err(invalid(format!("another host has the name {:?}", host.name)));
        }
        let mut entry = index.map_or_else(|| json!({}), |index| hosts[index].clone());
        entry["name"] = host.name.as_str().into();
        entry["host"] = host.address.as_str().into();
        let password = Some(password.to_owned()).filter(|p| !p.is_empty());
        for (key, value) in [
            ("user", host.user.clone().map(Value::from)),
            ("port", host.port.map(Value::from)),
            ("identityFile", host.identity_file.clone().map(Value::from)),
            ("proxyJump", host.proxy_jump.clone().map(Value::from)),
            ("folder", host.folder.clone().map(Value::from)),
            ("password", password.map(Value::from)),
        ] {
            match (value, entry.as_object_mut()) {
                (Some(value), _) => entry[key] = value,
                (None, Some(entry)) => drop(entry.shift_remove(key)),
                _ => {}
            }
        }
        // The same checks as for what was typed into the file.
        Host::from_json(&entry)?;
        match index {
            Some(index) => hosts[index] = entry,
            None => hosts.push(entry),
        }
        Ok(())
    })
}

/// Forgets a host with everything that was saved about it.
pub fn remove(file: &Path, name: &str) -> io::Result<()> {
    change(file, |hosts| {
        let index = hosts.iter().position(|entry| is_named(entry, name));
        hosts.remove(index.ok_or_else(|| invalid(format!("there is no host named {name:?}")))?);
        Ok(())
    })
}

/// The password that was saved for a host, to change it. Empty if there is none.
pub fn password(file: &Path, name: &str) -> String {
    let entries = entries(file).unwrap_or_default();
    let entry = entries.iter().find(|entry| is_named(entry, name));
    entry.and_then(|entry| entry["password"].as_str()).unwrap_or_default().to_owned()
}

/// Where a password comes from: the file, and the program that `ssh` starts to read it.
#[derive(Clone, Debug)]
pub struct PasswordSource {
    pub file: PathBuf,
    pub program: PathBuf,
}

impl PasswordSource {
    /// Makes `ssh` ask for the password of this host, once.
    pub fn use_for(&self, host: &Host, command: &mut Command) {
        command.args(["-o", "NumberOfPasswordPrompts=1"]);
        command.env("SSH_ASKPASS", &self.program).env("SSH_ASKPASS_REQUIRE", "force");
        command.env(FILE_VARIABLE, &self.file).env(HOST_VARIABLE, &host.name);
    }
}

/// The password, if this is the host's own question for it. With a jump host, `ssh` also asks for that
/// one's password, and either may ask for other things.
fn answer(file: &Path, name: &str, question: &str) -> Option<String> {
    let entries = entries(file).ok()?;
    let is_it = |entry: &&Value| Host::from_json(entry).is_ok_and(|h| h.name == name);
    let entry = entries.iter().find(is_it)?;
    let host = Host::from_json(entry).ok()?;
    let question = question.trim();
    let asker = match question.strip_suffix("'s password:") {
        Some(asker) => asker,
        None => {
            let (asker, rest) = question.strip_prefix('(')?.split_once(") ")?;
            rest.trim().eq_ignore_ascii_case("password:").then_some(asker)?
        }
    };
    let (user, address) = asker.rsplit_once('@')?;
    let is_own = address == host.address && host.user.as_ref().is_none_or(|u| u == user);
    is_own.then(|| entry["password"].as_str().map(str::to_owned))?
}

/// When `ssh` started this program for a password, prints it. Otherwise returns `None`.
pub fn answer_ssh() -> Option<ExitCode> {
    let (file, name) = (std::env::var_os(FILE_VARIABLE)?, std::env::var(HOST_VARIABLE).ok()?);
    let question = std::env::args_os().nth(1);
    let question = question.as_deref().and_then(OsStr::to_str).unwrap_or_default();
    Some(match answer(Path::new(&file), &name, question) {
        Some(password) => {
            println!("{password}");
            ExitCode::SUCCESS
        }
        // Then ssh gives up, and the user gets to answer in the terminal.
        None => ExitCode::FAILURE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, content: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("texteditor-hosts-{}-{name}.json", std::process::id()));
        fs::write(&file, content).unwrap();
        file
    }

    #[test]
    fn hosts_become_options() {
        let file = file(
            "options",
            r#"{ "hosts": [
                { "name": "Web", "host": "example.com", "user": "me", "port": 2222, "identityFile": "/k y",
                  "proxyJump": "jump", "folder": "/srv", "password": "" },
                { "host": "alias" }
            ] }"#,
        );
        let hosts = read(&file).unwrap();
        assert_eq!(hosts[0].destination(), "me@example.com");
        assert_eq!(hosts[0].options(), ["-p", "2222", "-i", "/k y", "-J", "jump"]);
        assert_eq!((hosts[0].folder.as_deref(), hosts[0].has_password), (Some("/srv"), false));
        assert_eq!(hosts[1], Host::typed("alias"));
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn mistakes_are_explained() {
        for (content, reason) in [
            ("{", "line 1"),
            ("[]", "\"hosts\""),
            (r#"{ "hosts": [{ "name": "x" }] }"#, "no \"host\""),
            (r#"{ "hosts": [{ "host": "x", "port": "22" }] }"#, "\"port\""),
            (r#"{ "hosts": [{ "host": "-oProxyCommand=evil" }] }"#, "not valid"),
            (r#"{ "hosts": [{ "host": "x", "user": "-oa" }] }"#, "not valid"),
            (r#"{ "hosts": [{ "host": "x", "proxyJump": "-oa" }] }"#, "not valid"),
        ] {
            let file = file("mistakes", content);
            let error = read(&file).unwrap_err().to_string();
            assert!(error.contains(reason), "{content}: {error}");
            fs::remove_file(file).unwrap();
        }
        assert_eq!(read(Path::new("/no/such/file")).unwrap(), []);
    }

    #[test]
    fn typed_hosts_are_saved_beside_the_others() {
        let file = file("add", r#"{ "note": "mine", "hosts": [{ "host": "a", "extra": 1 }] }"#);
        add(&file, "me@example.com").unwrap();
        add(&file, "ssh://you@[::1]:2200").unwrap();
        let hosts = read(&file).unwrap();
        assert_eq!((hosts[1].destination().as_str(), hosts[1].port), ("me@example.com", None));
        assert_eq!((hosts[2].destination().as_str(), hosts[2].port), ("you@::1", Some(2200)));
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"extra\": 1") && text.contains("mine"), "{text}");
        fs::write(&file, "{").unwrap();
        assert!(add(&file, "b").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{", "a file with a mistake stays as it is");
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn hosts_are_changed_and_removed() {
        let file = file(
            "change",
            r#"{ "note": "mine", "hosts": [
                { "name": "A", "host": "a", "extra": 1, "port": 22, "password": "x" }, { "host": "b" }
            ] }"#,
        );
        assert_eq!(password(&file, "A"), "x");
        let mut host = Host { user: Some("me".into()), ..read(&file).unwrap().remove(0) };
        (host.name, host.port) = ("New".into(), None);
        save(&file, Some("A"), &host, "").unwrap();
        let hosts = read(&file).unwrap();
        assert_eq!(hosts, [Host { has_password: false, ..host.clone() }, Host::typed("b")]);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"extra\": 1") && text.contains("mine"), "{text}");
        assert!(!text.contains("password") && !text.contains("port"), "{text}");
        // Nothing is written if something is wrong.
        for (old, name, address) in [(Some("New"), "b", "a"), (None, "New", "c"), (None, "c", "-oa")] {
            let bad = Host { name: name.into(), address: address.into(), ..Host::default() };
            assert!(save(&file, old, &bad, "").is_err(), "{bad:?}");
        }
        assert!(remove(&file, "A").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        remove(&file, "New").unwrap();
        assert_eq!(read(&file).unwrap(), [Host::typed("b")]);
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn passwords_only_answer_their_own_question() {
        let file = file(
            "password",
            r#"{ "hosts": [{ "name": "Web", "host": "example.com", "user": "me", "password": "s3 \"é" }] }"#,
        );
        let ask = |question| answer(&file, "Web", question);
        assert_eq!(ask("me@example.com's password: ").as_deref(), Some("s3 \"é"));
        assert_eq!(ask("(me@example.com) Password: ").as_deref(), Some("s3 \"é"));
        for other in [
            "me@jump.example.com's password: ",
            "root@example.com's password: ",
            "(me@jump) Password: ",
            "(me@example.com) Verification code: ",
            "(me@example.com) New password: ",
            "Password: ",
            "Enter passphrase for key '/home/me/.ssh/id': ",
            "Are you sure you want to continue connecting (yes/no/[fingerprint])? ",
        ] {
            assert_eq!(ask(other), None, "{other}");
        }
        assert_eq!(answer(&file, "Other", "me@example.com's password: "), None);
        fs::remove_file(file).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn others_cannot_read_passwords() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |file: &Path| fs::metadata(file).unwrap().permissions().mode() & 0o777;
        let path = file("private", r#"{ "hosts": [{ "host": "a", "password": "x" }] }"#);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        read(&path).unwrap();
        assert_eq!(mode(&path), 0o600);
        fs::remove_file(&path).unwrap();
        create(&path).unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(read(&path).unwrap()[0].name, "Example");
        fs::remove_file(path).unwrap();
    }
}
