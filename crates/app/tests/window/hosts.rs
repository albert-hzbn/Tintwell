//! Files, terminals and saved logins on other computers, with a stand-in for `ssh`.

use std::path::PathBuf;
use std::time::Instant;

use testing::Test;

#[cfg(unix)]
#[test]
fn working_on_another_computer() {
    let mut t = Test::new("ssh", "local.txt", "local\n");
    t.use_plain_shell();
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::create_dir_all(host.join("src")).unwrap();
    std::fs::write(host.join("src/main.rs"), "fn main() {}\n").unwrap();
    let config = t.folder.join("ssh-config");
    let login = t.folder.join("logged-in");
    std::fs::write(&config, format!("Host locked:{} other *.example\n", login.display())).unwrap();
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(program, config));

    // This host wants a password, which only ssh itself gets to see.
    t.keys("ctrl-alt-o");
    assert_eq!(t.offered().len(), 2);
    t.keys("l o c k e d enter");
    t.wait("the question", |t| t.screen().contains("password:"));
    t.keys("s e c r e t enter");
    t.wait("the captcha", |t| t.screen().contains("K7Q:"));
    t.type_text("K7Q");
    t.keys("enter");
    t.wait("the second factor", |t| t.screen().contains("One-time code:"));
    t.type_text("123456");
    t.screenshot();
    t.keys("enter");
    t.wait("the home folder", |t| t.browsing());
    let path = host.to_str().unwrap().to_owned();
    t.type_text(&path);
    t.keys("enter");
    t.wait("the folder", |t| t.browsing() && t.offered().iter().any(|n| n == "src/"));
    assert_eq!(t.offered(), ["Open this folder", "../", "src/"]);
    t.keys("enter");
    t.wait("its files", |t| t.tree() == ["src"]);
    t.keys("down right");
    t.wait("the files inside", |t| t.tree() == ["src", "  main.rs"]);
    t.keys("ctrl-p");
    t.wait("all files", |t| t.browsing() && t.offered() == ["src/main.rs"]);
    t.keys("escape down enter");
    t.wait("the file", |t| t.text() == "fn main() {}\n");

    t.keys("x ctrl-s y");
    t.wait("the save", |t| t.on_disk("host/src/main.rs") == "xfn main() {}\n");
    assert!(t.titles().iter().any(|n| n == "main.rs •"), "what was typed since is not saved");
    t.keys("ctrl-s");
    t.wait("the second save", |t| t.titles().iter().any(|n| n == "main.rs"));
    assert_eq!(t.on_disk("host/src/main.rs"), "xyfn main() {}\n");

    // Opening it again goes to its tab, whatever is on the host.
    t.keys("ctrl-n ctrl-shift-e enter");
    assert_eq!(t.text(), "xyfn main() {}\n", "at once");
    std::fs::write(host.join("src/main.rs"), "theirs\n").unwrap();
    t.keys("z ctrl-s");
    t.wait("the warning", |t| t.notices().iter().any(|n| n.contains("another program")));
    assert_eq!(t.on_disk("host/src/main.rs"), "theirs\n");

    // New texts and terminals belong to the host too.
    t.keys("ctrl-n n e w ctrl-s");
    t.type_text("new.txt");
    t.keys("enter");
    t.wait("the new file", |t| host.join("new.txt").exists() && t.titles().iter().any(|n| n == "new.txt"));
    assert_eq!(t.on_disk("host/new.txt"), "new");
    t.wait("the new file in the tree", |t| t.tree() == ["src", "  main.rs", "new.txt"]);
    t.screenshot();
    t.keys("ctrl-shift-`");
    t.wait("the remote shell", |t| t.screen().contains("Welcome to locked"));
    t.type_text("pwd");
    t.keys("enter");
    t.wait("the remote folder", |t| t.screen().contains(&path));

    t.keys("ctrl-alt-d");
    assert!(t.work(|w, _| w.remote_host().is_none()));
    t.wait("this computer's files", |t| t.tree().iter().any(|n| n == "local.txt"));
    t.keys("ctrl-alt-o");
    t.type_text("unknown");
    t.keys("enter");
    t.wait("the failure", |t| t.notices().iter().any(|n| n.contains("Could not resolve")));
}

/// Connects to a stand-in for a host with a few folders, and returns the one around them.
#[cfg(unix)]
fn with_folders(name: &str, host: &str) -> (Test, String) {
    let mut t = Test::new(name, "local.txt", "local\n");
    let folder = t.folder.canonicalize().unwrap().join("host");
    for inner in ["projects/alloy", "projects/steel", "pictures", ".cache"] {
        std::fs::create_dir_all(folder.join(inner)).unwrap();
    }
    std::fs::write(folder.join("projects/alloy/POSCAR"), "Al\n").unwrap();
    std::fs::write(folder.join("projects/plan.txt"), "plan\n").unwrap();
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    t.keys("ctrl-alt-o");
    t.type_text(host);
    t.keys("enter");
    t.wait("the home folder", |t| t.browsing());
    (t, folder.to_str().unwrap().to_owned())
}

#[cfg(unix)]
#[test]
fn folders_are_offered_while_an_address_is_typed() {
    let (mut t, host) = with_folders("address", "box");
    t.keys("escape ctrl-k h ctrl-alt-b");
    let address = |t: &mut Test| t.work(|w, cx| w.picker().unwrap().read(cx).text(cx));
    // One behind the folder that is there already starts again.
    t.type_text(&format!("{host}/"));
    assert_eq!(address(&mut t), format!("{host}/"));
    t.wait("its folders", |t| t.offered() == ["Open this folder", "../", "pictures/", "projects/"]);
    t.type_text("p");
    assert_eq!(t.offered(), ["pictures/", "projects/"], "what is known is there at once");
    t.type_text("ro");
    assert_eq!(t.offered(), ["projects/"]);
    t.screenshot();
    t.keys("tab");
    assert_eq!(address(&mut t), format!("{host}/projects/"));
    t.wait("the next folder", |t| t.offered().len() == 5);
    assert_eq!(t.offered()[2..], ["alloy/", "steel/", "plan.txt"]);
    t.screenshot();
    // Without the slash it is a name in the folder around it again.
    t.keys("backspace");
    assert_eq!(t.offered(), ["projects/"]);
    t.type_text("/");
    t.keys("down enter");
    assert_eq!(address(&mut t), format!("{host}/"));
    t.type_text(".");
    assert_eq!(t.offered(), [".cache/"], "hidden folders for those who ask");
    t.keys("backspace");
    t.type_text("nowhere/x");
    t.wait("the reason", |t| {
        t.work(|w, cx| w.picker().unwrap().read(cx).empty().contains("Cannot look into"))
    });
    assert_eq!(t.notices(), [""; 0], "nothing went wrong yet");
    t.keys("ctrl-a");
    t.type_text(&format!("{host}/projects/al"));
    t.wait("the folder", |t| t.offered() == ["alloy/"]);
    t.keys("enter");
    t.wait("what is in it", |t| t.offered() == ["Open this folder", "../", "POSCAR"]);
    t.keys("enter");
    t.wait("the tree", |t| t.tree() == ["POSCAR"]);

    // Saving offers the folders too, and takes a new name as it is.
    t.keys("ctrl-n n e w ctrl-s");
    t.wait("the folder to save in", |t| t.offered() == ["../", "POSCAR"]);
    t.type_text("POS");
    assert_eq!(t.offered(), ["Save as POS", "POSCAR"]);
    t.screenshot();
    t.keys("enter");
    t.wait("the file", |t| t.titles().contains(&"POS".to_owned()));
    assert_eq!(t.on_disk("host/projects/alloy/POS"), "new");
}

#[cfg(unix)]
#[test]
fn a_download_shows_how_far_it_is_and_can_be_stopped() {
    let (mut t, host) = with_folders("download", "slow");
    t.keys("escape");
    std::fs::write(format!("{host}/large.bin"), vec![7; 2_000_000]).unwrap();
    let here = t.folder.join("here");
    std::fs::create_dir(&here).unwrap();
    let into = here.clone();
    t.change(move |w, _, cx| w.download(&format!("{host}/large.bin"), &into, cx));
    let says = |t: &mut Test, text: &str| t.notices().iter().any(|n| n.contains(text));
    t.wait("how far it is", |t| says(t, "Downloading large.bin… 2.0 MB of 2.0 MB"));
    t.screenshot();
    t.click_button();
    t.wait("the end", |t| says(t, "The download of large.bin was stopped"));
    assert!(!says(&mut t, "Downloading"));
    t.wait("cleaning up", |_| std::fs::read_dir(&here).unwrap().count() == 0);
}

#[cfg(unix)]
#[test]
fn one_login_is_enough_for_a_host() {
    let mut t = Test::new("one-login", "a.txt", "");
    t.use_plain_shell();
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    let logins = t.folder.canonicalize().unwrap().join("logins");
    let connect = |t: &mut Test| {
        t.keys("ctrl-alt-o");
        t.type_text(&format!("once:{}", logins.display()));
        t.keys("enter");
        t.wait("a folder", |t| t.browsing() && t.offered().iter().any(|n| n == "../"));
        t.keys("escape");
    };
    connect(&mut t);
    for _ in 0..2 {
        t.keys("ctrl-shift-`");
        t.wait("a remote shell", |t| t.screen().contains("Welcome to once"));
    }
    // Another folder, by choosing the host again, also while a file from there is open.
    let file = t.folder.canonicalize().unwrap().join("a.txt").display().to_string();
    t.keys("ctrl-alt-b");
    t.wait("the folder", |t| t.browsing());
    t.type_text(&file);
    t.keys("enter");
    t.wait("the file", |t| t.titles().len() == 2);
    connect(&mut t);
    assert_eq!(t.on_disk("logins"), "login\n");
    assert_eq!(t.terminals(), 2, "and the terminals stay");
    t.keys("ctrl-alt-d");
    t.wait("the end of the login", |t| t.work(|w, _| w.remote_host().is_none()));
    t.keys("ctrl-alt-o");
    t.type_text(&format!("once:{}", logins.display()));
    t.keys("enter");
    t.wait("the host again", |t| t.work(|w, _| w.remote_host().is_some()));
    assert_eq!(t.on_disk("logins"), "login\nlogin\n", "after disconnecting it is needed again");
}

#[cfg(unix)]
#[test]
fn a_login_outlasts_its_terminal() {
    let mut t = Test::new("login-stays", "a.txt", "");
    t.use_plain_shell();
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    let logins = t.folder.canonicalize().unwrap().join("logins");
    t.keys("ctrl-alt-o");
    t.type_text(&format!("jump:{}", logins.display()));
    t.keys("enter");
    t.wait("a folder", |t| t.browsing() && t.offered().iter().any(|n| n == "../"));
    t.keys("escape");
    assert_eq!(t.terminals(), 1, "it logged in there");
    for _ in 0..2 {
        t.wait("a remote shell", |t| t.screen().contains("Welcome to jump"));
        t.keys("ctrl-shift-w");
        t.wait("no terminal", |t| t.terminals() == 0);
        // It hangs up in the background.
        std::thread::sleep(std::time::Duration::from_millis(300));
        t.keys("ctrl-shift-`");
        t.wait("a new terminal", |t| t.terminals() == 1);
    }
    t.wait("a remote shell", |t| t.screen().contains("Welcome to jump"));
    assert_eq!(t.on_disk("logins").lines().count(), 1, "one login is enough");
}

#[cfg(unix)]
#[test]
fn saved_hosts() {
    let mut t = Test::new("hosts", "a.txt", "");
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::create_dir_all(&host).unwrap();
    std::fs::write(host.join("page.html"), "").unwrap();
    let file = t.folder.join("ssh.json");
    let ssh = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    let (workspace, saved) = (t.workspace.clone(), file.clone());
    t.cx.update(|cx| {
        workspace.update(cx, |w, _| {
            w.use_ssh(ssh, "/dev/null".into());
            w.use_hosts(saved, env!("CARGO_BIN_EXE_tintwell").into());
        })
    });

    // The menu opens the file, with an example to change.
    t.keys("ctrl-alt-h");
    assert!(t.text().contains("\"name\": \"Example\""), "{}", t.text());
    let login = t.folder.join("logged-in");
    let content = serde_json::json!({ "hosts": [{
        "name": "My server", "host": format!("vault:{}", login.display()), "user": "me",
        "folder": host, "password": "pass word",
    }] });
    std::fs::write(&file, content.to_string()).unwrap();
    t.keys("ctrl-k u ctrl-alt-o");
    assert_eq!(t.offered(), ["My server", "Add a host…", "Edit all hosts"]);
    t.screenshot();
    // No question is asked, and the saved folder opens.
    t.keys("enter");
    t.wait("the host's folder", |t| t.tree() == ["page.html"]);
    assert_eq!(t.notices(), [""; 0]);
    assert!(login.exists());
    t.keys("ctrl-alt-d");

    // Another host can be saved after connecting to it.
    t.keys("ctrl-alt-o");
    t.type_text("me@box");
    t.keys("enter");
    t.wait("the offer", |t| t.notices().iter().any(|n| n == "Save me@box for the next time?"));
    t.keys("escape");
    t.click_button();
    t.keys("ctrl-alt-o");
    assert_eq!(t.offered(), ["My server", "me@box", "Add a host…", "Edit all hosts"]);
    t.keys("escape");

    // A wrong password leads to the usual question instead of trying again.
    std::fs::remove_file(&login).unwrap();
    std::fs::write(&file, content.to_string().replace("pass word", "wrong")).unwrap();
    t.keys("ctrl-alt-d ctrl-alt-o enter");
    t.wait("the terminal", |t| t.notices().iter().any(|n| n.contains("Answer in the terminal")));
    // A mistake in the file is explained.
    std::fs::write(&file, "{ \"hosts\": [ }").unwrap();
    t.keys("ctrl-alt-o");
    assert!(t.notices().iter().any(|n| n.contains("line 1 column 14")), "{:?}", t.notices());
}

#[cfg(unix)]
#[test]
fn all_hosts_are_in_one_file() {
    let mut t = Test::new("one-file", "a.txt", "");
    let (file, config) = (t.folder.join("ssh.json"), t.folder.join("config"));
    let from_vs_code =
        "Host prod\n  HostName 10.0.0.5\n  User root\n  ProxyJump gate\nHost gate\n  Port 2200\n";
    std::fs::write(&config, from_vs_code).unwrap();
    let ssh = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    let (workspace, saved, used) = (t.workspace.clone(), file.clone(), config.clone());
    t.cx.update(|cx| {
        workspace.update(cx, |w, _| {
            w.use_ssh(ssh, used);
            w.use_hosts(saved, env!("CARGO_BIN_EXE_tintwell").into());
        })
    });
    let hosts = || -> serde_json::Value {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap()).unwrap()["hosts"].take()
    };
    let line = |t: &mut Test| {
        let line = t.position().0 as usize;
        t.text().lines().nth(line).unwrap().trim().to_owned()
    };

    // Those from the ssh configuration are in the file as soon as they are in the list.
    t.keys("ctrl-alt-o");
    assert_eq!(t.offered(), ["prod", "gate", "Add a host…", "Edit all hosts"]);
    let prod = serde_json::json!({ "name": "prod", "host": "10.0.0.5", "user": "root", "proxyJump": "gate" });
    let gate = serde_json::json!({ "name": "gate", "host": "gate", "port": 2200 });
    assert_eq!(hosts(), serde_json::json!([prod, gate]));
    t.screenshot();
    // Edit goes to the host in the file, and what is changed there counts.
    t.keys("down ctrl-e");
    assert_eq!(line(&mut t), "\"name\": \"gate\",");
    t.keys("end shift-home delete");
    t.type_text("\"name\": \"door\",");
    // Nothing is added to a file with unsaved changes.
    t.keys("ctrl-alt-a");
    assert!(t.notices().iter().any(|n| n.contains("Save the changes")), "{:?}", t.notices());
    assert_eq!(hosts().as_array().unwrap().len(), 2);
    t.keys("ctrl-s ctrl-alt-o");
    assert_eq!(t.offered(), ["prod", "door", "Add a host…", "Edit all hosts"], "gate does not come back");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), from_vs_code);

    // A new one is added to the same file, and the tab that is open already goes there.
    t.keys("up up enter");
    assert_eq!(line(&mut t), "\"name\": \"New host\",");
    assert_eq!(hosts()[2]["name"], "New host");
    t.keys("ctrl-alt-h");
    assert_eq!(t.titles(), ["a.txt", "ssh.json"]);
}

#[cfg(unix)]
#[test]
fn a_login_that_ends_says_why() {
    let mut t = Test::new("ssh-ends", "a.txt", "");
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    t.keys("ctrl-alt-o");
    t.type_text("locked:/no/such/file");
    t.keys("enter");
    t.wait("the question", |t| t.screen().contains("password:"));
    t.type_text("wrong");
    t.keys("enter");
    t.wait("the reason", |t| t.notices().iter().any(|n| n.contains("The login ended")));
    assert!(!t.notices().iter().any(|n| n.contains("wrong")), "what was typed is not repeated");
}

/// With a server whose key ssh does not know yet: `SSH_PROGRAM=path SSH_HOST=name cargo test ...`.
/// `SSH_PROGRAM` may be a script that adds options such as `-F`.
#[cfg(unix)]
#[test]
#[ignore = "needs an SSH server"]
fn a_real_ssh_server() {
    let mut t = Test::new("real-ssh", "a.txt", "");
    t.use_plain_shell();
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::create_dir_all(&host).unwrap();
    // Large, to go through ssh's buffers many times.
    let content = "Grüße 👋 \\ ' \" $HOME\n".repeat(200_000);
    std::fs::write(host.join("big file.txt"), &content).unwrap();
    let program = PathBuf::from(std::env::var("SSH_PROGRAM").unwrap());
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    t.keys("ctrl-alt-o");
    t.type_text(&std::env::var("SSH_HOST").unwrap());
    t.keys("enter");
    t.wait("the question about the new host", |t| t.screen().contains("(yes/no"));
    t.type_text("yes");
    t.keys("enter");
    t.wait("the home folder", |t| t.browsing());
    t.type_text(host.to_str().unwrap());
    t.keys("enter");
    t.wait("the folder", |t| t.browsing() && t.offered().iter().any(|n| n == "big file.txt"));
    t.type_text("big");
    let start = Instant::now();
    t.keys("enter");
    t.wait("the file", |t| t.text().len() == content.len());
    println!("opened {} MB in {:.2?}", content.len() >> 20, start.elapsed());
    assert!(t.text() == content);
    t.screenshot();
    let start = Instant::now();
    t.keys("x ctrl-s");
    t.wait("the save", |t| !t.titles().iter().any(|n| n.contains('•')));
    println!("saved in {:.2?}", start.elapsed());
    assert!(t.on_disk("host/big file.txt") == format!("x{content}"));
    t.keys("ctrl-shift-`");
    t.type_text("echo $SSH_CONNECTION");
    t.keys("enter");
    t.wait("the remote shell", |t| t.screen().contains("127.0.0.1 "));
    t.keys("ctrl-alt-d");
    t.wait("the remote shells to end", |t| t.terminals() == 0);
}

/// With a file of saved hosts, connects to the first one without any question:
/// `SSH_PROGRAM=path SSH_HOSTS=file cargo test ...`.
#[cfg(unix)]
#[test]
#[ignore = "needs an SSH server with a password"]
fn a_real_saved_password() {
    let mut t = Test::new("real-password", "a.txt", "");
    let program = PathBuf::from(std::env::var("SSH_PROGRAM").unwrap());
    let hosts = PathBuf::from(std::env::var("SSH_HOSTS").unwrap());
    let workspace = t.workspace.clone();
    t.cx.update(|cx| {
        workspace.update(cx, |w, _| {
            w.use_ssh(program, "/dev/null".into());
            w.use_hosts(hosts, env!("CARGO_BIN_EXE_tintwell").into());
        })
    });
    t.keys("ctrl-alt-o enter");
    t.wait("an answer", |t| t.browsing() || !t.notices().is_empty());
    assert_eq!(t.notices(), [""; 0]);
}

/// Logs in once with `SSH_ANSWER`, closes that terminal, and then opens terminals and folders, and the host again. Which logins
/// there really were is in the log of the server.
#[cfg(unix)]
#[test]
#[ignore = "needs an SSH server that asks"]
fn a_real_login_is_asked_for_once() {
    let mut t = Test::new("real-login", "a.txt", "");
    t.use_plain_shell();
    let program = PathBuf::from(std::env::var("SSH_PROGRAM").unwrap());
    let host = std::env::var("SSH_HOST").unwrap();
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    t.keys("ctrl-alt-o");
    t.type_text(&host);
    t.keys("enter");
    t.wait("a question", |t| t.screen().contains("(yes/no") || t.screen().contains("pass"));
    if t.screen().contains("(yes/no") {
        t.type_text("yes");
        t.keys("enter");
    }
    t.wait("the question", |t| t.screen().contains("pass"));
    t.type_text(&std::env::var("SSH_ANSWER").unwrap());
    t.keys("enter");
    t.wait("the home folder", |t| t.browsing());
    t.keys("escape");
    // The login stays without the terminal that it was made in, also behind a jump host.
    t.keys("ctrl-shift-`");
    t.keys("ctrl-shift-w ctrl-shift-w");
    t.wait("no terminal", |t| t.terminals() == 0);
    std::thread::sleep(std::time::Duration::from_millis(500));
    for number in 1..4 {
        t.keys("ctrl-shift-`");
        t.type_text("echo again-$((40+2))");
        t.keys("enter");
        t.wait("another remote shell", |t| t.screen().contains("again-42") || t.screen().contains("pass"));
        assert!(!t.screen().contains("pass"), "terminal {number} asks: {}", t.screen());
    }
    let terminals = t.terminals();
    t.keys("ctrl-alt-o");
    t.type_text(&host);
    t.keys("enter");
    t.wait("the folder again", |t| t.browsing() || t.terminals() > terminals);
    assert_eq!(t.terminals(), terminals, "it asks again: {}", t.screen());
}
