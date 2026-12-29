//! Files and logins on a stand-in for a host, which runs the commands on this computer.

use std::{os::unix::fs::PermissionsExt, sync::Arc};

use text::{Buffer, Snapshot};

use super::{files::cksum, *};

/// A stand-in for ssh that runs the commands on this computer.
fn host(name: &str) -> (PathBuf, Arc<Connection>) {
    let folder = std::env::temp_dir().join(format!("tintwell-ssh-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    (folder.canonicalize().unwrap(), Arc::new(Connection::new(&program, Host::typed("box"), None).unwrap()))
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

/// Downloads into a new folder beside the host's.
fn download(connection: &Arc<Connection>, from: &Path, into: &Path) -> Result<Downloaded> {
    let root = crate::tree::Root::Remote(connection.clone(), "/".into());
    root.download(from, into, &Download::default())
}

#[test]
fn downloads_of_files_are_exact_and_replace_nothing() {
    let (folder, connection) = host("download");
    let (from, into) = (folder.join("it's a \"$HOME\" *.bin"), folder.join("here"));
    fs::create_dir(&into).unwrap();
    // More than the pipes hold, and nothing like a text.
    let content: Vec<u8> = (0..3_000_000u32).flat_map(|n| n.to_le_bytes()).collect();
    fs::write(&from, &content).unwrap();
    fs::set_permissions(&from, fs::Permissions::from_mode(0o755)).unwrap();
    let first = download(&connection, &from, &into).unwrap();
    assert_eq!(first.path, into.join(from.file_name().unwrap()));
    assert!(fs::read(&first.path).unwrap() == content);
    assert_eq!(fs::metadata(&first.path).unwrap().permissions().mode() & 0o100, 0o100);
    fs::write(&first.path, "mine").unwrap();
    let second = download(&connection, &from, &into).unwrap();
    assert!(second.path != first.path && fs::read(second.path).unwrap() == content);
    assert_eq!(fs::read(first.path).unwrap(), b"mine");
    fs::write(folder.join("empty"), "").unwrap();
    assert_eq!(fs::read(download(&connection, &folder.join("empty"), &into).unwrap().path).unwrap(), b"");

    assert!(matches!(download(&connection, &folder.join("missing"), &into), Err(SshError::Failed(_))));
    let away = Arc::new(Connection::new(&connection.program, Host::typed("unknown"), None).unwrap());
    let error = download(&away, &from, &into).unwrap_err();
    assert!(error.to_string().contains("Could not resolve"), "{error}");
    assert_eq!(fs::read_dir(&into).unwrap().count(), 3, "no parts stay");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn downloads_of_folders_have_everything_but_links() {
    let (folder, connection) = host("download-folder");
    let (from, into) = (folder.join("run 1"), folder.join("here"));
    let deep = "a long name for a folder/".repeat(8);
    fs::create_dir_all(from.join(&deep)).unwrap();
    fs::create_dir_all(from.join("empty")).unwrap();
    fs::create_dir(&into).unwrap();
    fs::write(from.join(&deep).join("OUTCAR"), "deep").unwrap();
    fs::write(from.join(".hidden"), "dot").unwrap();
    fs::hard_link(from.join(".hidden"), from.join("same")).unwrap();
    // Around in a circle.
    std::os::unix::fs::symlink(&from, from.join("empty/loop")).unwrap();
    let done = download(&connection, &from, &into).unwrap();
    assert_eq!((done.path.clone(), done.links, done.problem), (into.join("run 1"), 1, None));
    assert_eq!(fs::read_to_string(done.path.join(&deep).join("OUTCAR")).unwrap(), "deep");
    assert_eq!(fs::read_to_string(done.path.join(".hidden")).unwrap(), "dot");
    assert_eq!(fs::read_to_string(done.path.join("same")).unwrap(), "dot");
    assert_eq!(fs::read_dir(done.path.join("empty")).unwrap().count(), 0);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_stopped_download_leaves_nothing() {
    let (folder, connection) = host("download-stop");
    let into = folder.join("here");
    fs::create_dir(&into).unwrap();
    // The host never says anything.
    let silent = Arc::new(Connection::new(&connection.program, Host::typed("touch"), None).unwrap());
    let running = Arc::new(Download::default());
    let root = crate::tree::Root::Remote(silent, "/".into());
    let (to, seen) = (into.clone(), running.clone());
    let work = thread::spawn(move || root.download(Path::new("/etc/hosts"), &to, &seen));
    thread::sleep(Duration::from_millis(100));
    running.stop();
    assert!(work.join().unwrap().is_err());
    assert_eq!(fs::read_dir(&into).unwrap().count(), 0);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn links_to_folders_can_be_looked_into() {
    let (folder, connection) = host("links");
    fs::create_dir(folder.join("real")).unwrap();
    fs::write(folder.join("file"), "").unwrap();
    std::os::unix::fs::symlink(folder.join("real"), folder.join("link")).unwrap();
    std::os::unix::fs::symlink("/no/such/thing", folder.join("lost")).unwrap();
    let (_, names) = connection.look_into(folder.to_str().unwrap()).unwrap();
    assert_eq!(names, ["link/", "real/", "file", "lost"]);
    assert!(connection.look_into("/no/such/folder").is_err());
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
fn files_change_places_but_replace_nothing() {
    let (folder, connection) = host("changes");
    let at = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    let odd = at("it's -a \"$HOME\" *");
    connection.write_new(&odd, b"\0one".to_vec(), true).unwrap();
    assert_eq!(fs::read(&odd).unwrap(), b"\0one");
    assert_eq!(fs::metadata(&odd).unwrap().permissions().mode() & 0o100, 0o100);
    assert_eq!(connection.write_new(&odd, vec![], false), Err(SshError::Exists));
    connection.create_folder(&at("in")).unwrap();
    assert_eq!(connection.create_folder(&at("in")), Err(SshError::Exists));
    // Not into the folder, as `mv` alone would do.
    assert_eq!(connection.rename(&odd, &at("in")), Err(SshError::Exists));
    connection.rename(&odd, &at("in/b")).unwrap();
    connection.copy(&at("in"), &at("in copy")).unwrap();
    assert_eq!(connection.copy(&at("in"), &at("in copy")), Err(SshError::Exists));
    assert_eq!(fs::read(at("in copy/b")).unwrap(), b"\0one");
    assert!(connection.is_folder(&at("in")).unwrap() && !connection.is_folder(&at("in/b")).unwrap());
    connection.delete(&at("in/b")).unwrap();
    assert!(folder.join("in").exists() && !folder.join("in/b").exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "no temporary files stay");
    fs::remove_dir_all(folder).unwrap();
}
