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

/// Lists the hosts in the file that came from the ssh configuration.
const IMPORTED: &str = "importedFromSshConfig";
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

    fn to_json(&self) -> Value {
        let mut entry = json!({ "name": self.name, "host": self.address });
        for (key, value) in [
            ("user", self.user.clone().map(Value::from)),
            ("port", self.port.map(Value::from)),
            ("identityFile", self.identity_file.clone().map(Value::from)),
            ("proxyJump", self.proxy_jump.clone().map(Value::from)),
            ("folder", self.folder.clone().map(Value::from)),
        ] {
            if let Some(value) = value {
                entry[key] = value;
            }
        }
        entry
    }

    /// Replaces names of saved hosts that are jumped through by how to reach them, as ssh does not know them.
    /// It cannot be told a key or another jump for those, so then the name stays.
    pub fn resolve_jumps(&mut self, saved: &[Host]) {
        let Some(jumps) = &self.proxy_jump else { return };
        let resolve = |jump: &str| {
            let host = saved.iter().find(|h| h.name == jump);
            match host.filter(|h| h.identity_file.is_none() && h.proxy_jump.is_none()) {
                Some(host) => {
                    let user = host.user.as_ref().map(|user| format!("{user}@")).unwrap_or_default();
                    let port = host.port.map(|port| format!(":{port}")).unwrap_or_default();
                    match host.address.contains(':') {
                        true => format!("{user}[{}]{port}", host.address),
                        false => format!("{user}{}{port}", host.address),
                    }
                }
                None => jump.to_owned(),
            }
        };
        self.proxy_jump = Some(jumps.split(',').map(resolve).collect::<Vec<_>>().join(","));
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
    write(file, &json!({ "hosts": [example("Example")] }))
}

/// Changes the list in the file and keeps everything else that is in it.
fn change(
    file: &Path,
    change: impl FnOnce(&mut Vec<Value>, &mut Vec<String>) -> io::Result<()>,
) -> io::Result<()> {
    let mut all = match fs::read(file) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => json!({ "hosts": [] }),
        Err(error) => return Err(error),
    };
    let mut imported = names(&all);
    let hosts = all.get_mut("hosts").and_then(Value::as_array_mut);
    change(hosts.ok_or_else(|| invalid("it needs a list named \"hosts\"".into()))?, &mut imported)?;
    imported.sort();
    imported.dedup();
    if !imported.is_empty() {
        all[IMPORTED] = imported.into();
    }
    write(file, &all)
}

fn is_named(entry: &Value, name: &str) -> bool {
    Host::from_json(entry).is_ok_and(|host| host.name == name)
}

/// Adds a host that the user typed.
pub fn add(file: &Path, typed: &str) -> io::Result<()> {
    change(file, |hosts, _| {
        hosts.push(Host::parse(typed).to_json());
        Ok(())
    })
}

/// Adds a host with all that can be said about one, for the user to fill in. Returns its name.
pub fn add_example(file: &Path) -> io::Result<String> {
    let mut name = "New host".to_owned();
    change(file, |hosts, _| {
        let numbered = (2..).map(|number| format!("New host {number}"));
        let mut names = std::iter::once(name.clone()).chain(numbered);
        name = names.find(|name| !hosts.iter().any(|entry| is_named(entry, name))).expect("it never ends");
        hosts.push(example(&name));
        Ok(())
    })?;
    Ok(name)
}

fn example(name: &str) -> Value {
    json!({
        "name": name,
        "host": "example.com",
        "user": "me",
        "port": 22,
        "identityFile": "~/.ssh/id_ed25519",
        "proxyJump": "",
        "folder": "~",
        "password": ""
    })
}

/// Copies hosts from the ssh configuration, so that all of them are in one file. Each is copied only once:
/// those that were changed or deleted here since then stay that way.
pub fn import(file: &Path, known: &[Host]) -> io::Result<()> {
    if known.is_empty() || all_imported(file, known)? {
        return Ok(());
    }
    change(file, |hosts, imported| {
        for host in known.iter().filter(|host| !imported.contains(&host.name)) {
            let entry = host.to_json();
            if !hosts.iter().any(|entry| is_named(entry, &host.name)) && Host::from_json(&entry).is_ok() {
                hosts.push(entry);
            }
        }
        imported.extend(known.iter().map(|host| host.name.clone()));
        Ok(())
    })
}

fn all_imported(file: &Path, known: &[Host]) -> io::Result<bool> {
    let all: Value = match fs::read(file) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let imported = names(&all);
    Ok(known.iter().all(|host| imported.contains(&host.name)))
}

/// The hosts that were copied from the ssh configuration at some time.
fn names(all: &Value) -> Vec<String> {
    let names = all.get(IMPORTED).and_then(Value::as_array).into_iter().flatten();
    names.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The line in the text of the file where a host is, counting from 0.
pub fn line_of(text: &str, name: &str) -> Option<usize> {
    let wanted = Value::from(name).to_string();
    let has = |key: &str| {
        text.lines().position(|line| {
            let after = line.split_once(key).map(|(_, rest)| rest.trim_start_matches([' ', ':']));
            after.is_some_and(|value| value.starts_with(&wanted))
        })
    };
    has("\"name\"").or_else(|| has("\"host\""))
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
    fn hosts_are_copied_once() {
        let file = file("import", r#"{ "note": "mine", "hosts": [{ "name": "a", "host": "mine" }] }"#);
        let known = |name: &str| Host { address: format!("{name}.com"), port: Some(22), ..Host::typed(name) };
        import(&file, &[known("a"), known("b"), Host { user: Some("-o".into()), ..known("bad") }]).unwrap();
        assert_eq!(read(&file).unwrap(), [Host { address: "mine".into(), ..Host::typed("a") }, known("b")]);
        // One that was deleted here does not come back, and a new one comes.
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text.replace("\"b\",\n      \"host", "\"renamed\",\n      \"host")).unwrap();
        import(&file, &[known("a"), known("b"), known("c")]).unwrap();
        let names: Vec<_> = read(&file).unwrap().into_iter().map(|h| h.name).collect();
        assert_eq!(names, ["a", "renamed", "c"]);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("mine"), "{text}");
        let line = line_of(&text, "renamed").unwrap();
        assert!(text.lines().nth(line).unwrap().contains("renamed"), "{text}");
        assert!(line_of(&text, "x").is_none());
        fs::write(&file, "{").unwrap();
        assert!(import(&file, &[known("d")]).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{", "a file with a mistake stays as it is");
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn examples_have_names_of_their_own() {
        let file = file("examples", r#"{ "hosts": [] }"#);
        assert_eq!(add_example(&file).unwrap(), "New host");
        assert_eq!(add_example(&file).unwrap(), "New host 2");
        assert_eq!(read(&file).unwrap().len(), 2);
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn jumps_through_saved_hosts() {
        let gate = Host {
            address: "1.2.3.4".into(),
            user: Some("me".into()),
            port: Some(2200),
            ..Host::typed("gate")
        };
        let six = Host { address: "::1".into(), ..Host::typed("six") };
        let key = Host { identity_file: Some("k".into()), ..Host::typed("key") };
        let mut host = Host { proxy_jump: Some("gate,six,key,x@other".into()), ..Host::typed("a") };
        host.resolve_jumps(&[gate, six, key]);
        assert_eq!(host.proxy_jump.as_deref(), Some("me@1.2.3.4:2200,[::1],key,x@other"));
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
