//! Drives the editor's real window with the real extension, and a stand-in for GitHub's program `gh`.
#![cfg(target_os = "linux")]

use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

use app::board::BoardView;
use testing::*;

const EXTENSION: Extension = Extension {
    id: "github",
    program: env!("CARGO_BIN_EXE_github"),
    manifest: include_str!("../extension.json"),
};

fn git(t: &Test, args: &str) {
    let mut git = Command::new("git");
    git.current_dir(&t.folder).args(["-c", "user.name=Me", "-c", "user.email=me@example.org"]);
    // The settings of whoever runs the tests are not theirs.
    git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null");
    let done = git.args(args.split(' ')).output().unwrap();
    assert!(done.status.success(), "{args}: {}", String::from_utf8_lossy(&done.stderr));
}

fn bin(t: &Test) -> PathBuf {
    t.folder.join("bin")
}

/// A window on a repository with a branch for each pull request, before the page about it is open.
fn repository(name: &str) -> Test {
    let mut t = EXTENSION.added(name);
    fs::create_dir_all(bin(&t)).unwrap();
    fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/gh"), bin(&t).join("gh")).unwrap();
    // The extension gets the same folders for programs as the editor, so its own start adds one.
    let program = t.folder.join("added/github/github");
    let script = format!(
        "#!/bin/sh\nPATH=\"{}:$PATH\" exec \"{}\"\n",
        bin(&t).display(),
        env!("CARGO_BIN_EXE_github")
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    git(&t, "init -q -b main");
    git(&t, "add a.txt");
    git(&t, "commit -q -m One");
    git(&t, "remote add origin git@github.com:them/thing.git");
    git(&t, "switch -q -c faster");
    fs::write(t.folder.join("a.txt"), "faster\n").unwrap();
    git(&t, "commit -q -a -m Two");
    git(&t, "switch -q main");
    let folder = t.folder.clone();
    t.change(|w, window, cx| w.open_path(&folder, window, cx));
    t.wait("the repository", |t| t.work(|w, _| w.git_status()).is_some_and(|s| s.starts_with("main")));
    t
}

fn open(name: &str) -> Test {
    let mut t = repository(name);
    t.keys("ctrl-k shift-r");
    wait(&mut t);
    t
}

fn look<T>(t: &mut Test, look: impl FnOnce(&BoardView) -> T) -> T {
    let board = t.view(|v| v.board().cloned()).flatten().expect("a page");
    t.cx.update(|cx| look(board.read(cx)))
}

fn wait(t: &mut Test) {
    t.wait("the page", |t| {
        let board = t.view(|v| v.board().cloned()).flatten();
        board.is_some_and(|board| t.cx.update(|cx| board.read(cx).is_ready()))
    });
    t.draw();
}

fn press(t: &mut Test, id: &str) {
    let board = t.view(|v| v.board().cloned()).flatten().expect("a page");
    t.cx.update(|cx| board.update(cx, |board, cx| board.press(id, cx)));
    wait(t);
}

fn write(t: &mut Test, field: &str, text: &str) {
    let input = look(t, |b| b.input(field).cloned()).unwrap_or_else(|| panic!("no field {field}"));
    t.cx.update(|cx| input.update(cx, |input, cx| input.set_text(text, cx)));
    t.draw();
}

fn page(t: &mut Test) -> String {
    look(t, |b| b.board().page.clone())
}

fn names(t: &mut Test) -> Vec<String> {
    look(t, BoardView::names)
}

fn note(t: &mut Test) -> (String, bool) {
    look(t, |b| b.board().note.clone()).map(|note| (note.text, note.is_problem)).unwrap_or_default()
}

/// What `gh` was asked last.
fn asked(t: &Test) -> String {
    fs::read_to_string(bin(t).join("asked")).unwrap().lines().last().unwrap_or_default().to_owned()
}

fn times(t: &Test, start: &str) -> usize {
    let all = fs::read_to_string(bin(t).join("asked")).unwrap();
    all.lines().filter(|line| line.starts_with(start)).count()
}

fn said(t: &Test) -> String {
    fs::read_to_string(bin(t).join("said")).unwrap_or_default()
}

#[test]
fn from_the_list_to_a_log_and_back_by_keyboard() {
    let mut t = open("github-keys");
    let title = t.titles().pop().unwrap();
    assert!(title.starts_with("GitHub: "), "{title}");
    assert_eq!(names(&mut t), ["Make it faster", "An idea"]);
    assert!(asked(&t).starts_with("pr list --repo=them/thing --state=all --search=is:open "));
    t.screenshot();
    // The first row is chosen.
    t.keys("enter");
    wait(&mut t);
    assert_eq!(page(&mut t), "pull 12");
    assert_eq!(
        names(&mut t),
        ["open: faster into main", "1 file is changed", "Checks", "test", "1 passed", "Conversation"]
            .into_iter()
            .chain([names(&mut t)[6].as_str()])
            .collect::<Vec<_>>()
    );
    assert!(names(&mut t)[6].starts_with("eve approved this"));
    t.screenshot();
    press(&mut t, "changes 12");
    assert_eq!(names(&mut t), ["a.txt"]);
    assert_eq!(look(&mut t, BoardView::lines), ["@@ -1 +1 @@", "-text", "+faster"]);
    t.screenshot();
    t.keys("escape");
    wait(&mut t);
    assert_eq!(page(&mut t), "pull 12");
    press(&mut t, "run 77");
    press(&mut t, "log 77");
    assert_eq!(look(&mut t, BoardView::lines), ["It broke"]);
    for before in ["run 77", "pull 12", "pulls"] {
        t.keys("backspace");
        wait(&mut t);
        assert_eq!(page(&mut t), before);
    }
    // There is nothing before the list.
    t.keys("escape");
    assert_eq!(page(&mut t), "pulls");
}

#[test]
fn searching_for_others() {
    let mut t = open("github-search");
    t.click_at(450., 170.);
    let input = look(&mut t, |b| b.input("search-pulls").cloned()).unwrap();
    let is_typing = |t: &mut Test| {
        let input = input.clone();
        t.change(move |_, window, cx| gpui::Focusable::focus_handle(&input, cx).is_focused(window))
    };
    if !is_typing(&mut t) {
        t.keys("up up up up up");
        t.keys("enter");
    }
    assert!(is_typing(&mut t));
    t.keys("ctrl-a");
    t.type_text("is:closed ");
    t.type_text("bug");
    t.keys("enter");
    wait(&mut t);
    assert!(asked(&t).contains("--search=is:closed bug --limit"), "{}", asked(&t));
    assert_eq!(names(&mut t), ["Nothing was found"]);
}

#[test]
fn a_comment_is_not_lost_and_not_sent_twice() {
    let mut t = open("github-comment");
    press(&mut t, "pull 12");
    press(&mut t, "comment-pull 12");
    assert_eq!(note(&mut t), ("Write something first".into(), true));
    write(&mut t, "comment 12", "Nice `work`\n\n--body=x");
    // It is there again after a look at something else.
    press(&mut t, "changes 12");
    press(&mut t, "back");
    // Closing asks first.
    t.keys("ctrl-w");
    assert!(t.work(|w, _| w.question().is_some()));
    t.keys("escape");
    // Saving says how to keep it, and does not close the tab.
    t.keys("ctrl-w enter");
    t.wait("the hint", |t| t.notices().iter().any(|n| n.starts_with("This cannot be saved as a file")));
    assert_eq!(page(&mut t), "pull 12");
    // Without a network it stays, and the reason is told.
    fs::write(bin(&t).join("no-network"), "").unwrap();
    press(&mut t, "comment-pull 12");
    assert_eq!(note(&mut t), ("error connecting to api.github.com".into(), true));
    let text = |t: &mut Test| {
        let input = look(t, |b| b.input("comment 12").cloned()).unwrap();
        t.cx.update(|cx| input.read(cx).text())
    };
    assert_eq!(text(&mut t), "Nice `work`\n\n--body=x");
    fs::remove_file(bin(&t).join("no-network")).unwrap();
    let before = times(&t, "pr comment");
    fs::write(bin(&t).join("slow"), "").unwrap();
    let board = t.view(|v| v.board().cloned()).flatten().unwrap();
    t.cx.update(|cx| {
        board.update(cx, |board, cx| {
            board.press("comment-pull 12", cx);
            board.press("comment-pull 12", cx);
        })
    });
    wait(&mut t);
    assert_eq!(times(&t, "pr comment") - before, 1);
    assert_eq!(asked(&t).split(' ').take(3).collect::<Vec<_>>(), ["pr", "view", "12"]);
    assert_eq!(said(&t), "Nice `work`\n\n--body=x");
    assert_eq!(note(&mut t), ("Your comment is on GitHub".into(), false));
    assert_eq!(text(&mut t), "");
    // Now nothing is left to ask about.
    t.keys("ctrl-w");
    t.wait("closing", |t| t.view(|_| ()).is_none());
}

#[test]
fn checking_out_shows_the_files_of_the_branch() {
    let mut t = repository("github-check-out");
    assert_eq!((t.titles()[0].as_str(), t.text().as_str()), ("a.txt", "text\n"));
    t.keys("ctrl-k shift-r");
    wait(&mut t);
    press(&mut t, "pull 12");
    press(&mut t, "check-out 12");
    assert!(look(&mut t, |b| b.question().is_some_and(|q| q.contains("branch of #12"))));
    t.screenshot();
    // Escape takes it back, and nothing was done.
    t.keys("escape");
    assert_eq!((page(&mut t).as_str(), times(&t, "pr checkout")), ("pull 12", 0));
    press(&mut t, "check-out 12");
    t.keys("enter");
    wait(&mut t);
    assert_eq!(note(&mut t), ("The folder is on the branch faster now".into(), false));
    t.wait("the branch", |t| t.work(|w, _| w.git_status()).is_some_and(|s| s.starts_with("faster")));
    t.wait("the text", |t| t.work(|w, cx| w.text_titled("a.txt", cx)).as_deref() == Some("faster\n"));
    let title = t.titles();
    assert!(title.contains(&"a.txt".to_owned()), "it is not marked as unsaved: {title:?}");
}

#[test]
fn a_new_pull_request_is_pushed_after_a_question() {
    let mut t = open("github-new-pull");
    press(&mut t, "new-pull");
    assert!(note(&mut t).0.contains("needs a branch of its own") && note(&mut t).1);
    assert_eq!(page(&mut t), "pulls");
    // What is pushed goes into a folder here.
    git(&t, "init -q --bare bin/there.git");
    let there = bin(&t).join("there.git");
    git(&t, &format!("config url.{}.pushInsteadOf git@github.com:them/thing.git", there.display()));
    git(&t, "switch -q faster");
    press(&mut t, "new-pull");
    write(&mut t, "pull-title faster", "--web and \"more\"");
    write(&mut t, "pull-body faster", "Because.");
    t.screenshot();
    press(&mut t, "create-pull");
    let question = look(&mut t, |b| b.question().map(str::to_owned)).unwrap();
    assert!(
        question.starts_with("Push faster to them/thing and open a pull request in them/thing"),
        "{question}"
    );
    assert_eq!(times(&t, "pr create"), 0);
    t.keys("enter");
    wait(&mut t);
    assert_eq!((page(&mut t).as_str(), note(&mut t).1), ("pull 13", false), "{:?}", note(&mut t));
    let all = fs::read_to_string(bin(&t).join("asked")).unwrap();
    let wanted =
        "pr create --repo=them/thing --head=faster --base=main --title=--web and \"more\" --body-file=-";
    assert!(all.lines().any(|line| line == wanted), "{all}");
    assert_eq!(said(&t), "Because.");
    assert!(there.join("refs/heads/faster").exists());
}

#[test]
fn issues_are_read_and_written() {
    let mut t = open("github-issues");
    press(&mut t, "issues");
    assert_eq!(names(&mut t), ["It breaks"]);
    press(&mut t, "new-issue");
    write(&mut t, "issue-title", "It breaks");
    write(&mut t, "issue-body", "Always.");
    press(&mut t, "create-issue");
    t.keys("enter");
    wait(&mut t);
    assert_eq!((page(&mut t).as_str(), said(&t).as_str()), ("issue 3", "Always."));
    // Back leads to the list and not to the empty form.
    t.keys("escape");
    wait(&mut t);
    assert_eq!(page(&mut t), "issues");
}

#[test]
fn without_a_login_it_says_what_to_do() {
    let mut t = repository("github-login");
    fs::write(bin(&t).join("no-login"), "").unwrap();
    t.keys("ctrl-k shift-r");
    wait(&mut t);
    assert!(note(&mut t).0.contains("Run \"gh auth login\" in the terminal"), "{:?}", note(&mut t));
    t.screenshot();
    fs::remove_file(bin(&t).join("no-login")).unwrap();
    // Only one thing can be pressed.
    t.keys("enter");
    wait(&mut t);
    assert_eq!(names(&mut t).len(), 2);
}

#[test]
fn it_is_offered_where_it_fits() {
    let mut t = EXTENSION.offered("github-offered");
    git(&t, "init -q -b main");
    let folder = t.folder.clone();
    t.change(|w, window, cx| w.open_path(&folder, window, cx));
    t.wait("the repository", |t| t.work(|w, _| w.git_status()).is_some());
    t.keys("ctrl-k shift-r");
    t.wait("a reason", |t| t.notices() == ["This repository is not published anywhere yet"]);
    git(&t, "remote add origin https://gitlab.com/them/thing");
    t.keys("ctrl-k shift-r");
    t.wait("another", |t| t.notices().iter().any(|n| n == "No extension is for repositories on gitlab.com"));
    git(&t, "remote add github https://github.com/them/thing");
    t.keys("ctrl-k shift-r");
    t.wait("the offer", |t| t.notices().iter().any(|n| n.ends_with("opens with the extension GitHub")));
}

/// Only reads. Needs `gh` with a login.
#[test]
#[ignore = "needs the network and a login of gh"]
fn the_real_github() {
    let mut t = EXTENSION.added("github-real");
    git(&t, "init -q -b main");
    git(&t, "remote add origin https://github.com/cli/cli.git");
    let folder = t.folder.clone();
    t.change(|w, window, cx| w.open_path(&folder, window, cx));
    t.wait("the repository", |t| t.work(|w, _| w.git_status()).is_some());
    t.keys("ctrl-k shift-r");
    wait(&mut t);
    assert!(names(&mut t).len() > 5, "{:?}", note(&mut t));
    t.screenshot();
    t.keys("enter");
    wait(&mut t);
    assert!(page(&mut t).starts_with("pull "), "{:?}", note(&mut t));
    t.screenshot();
    let number = page(&mut t).replace("pull ", "");
    press(&mut t, &format!("changes {number}"));
    assert!(!look(&mut t, BoardView::lines).is_empty(), "{:?}", note(&mut t));
    t.screenshot();
    press(&mut t, "issues");
    t.keys("enter");
    wait(&mut t);
    assert!(page(&mut t).starts_with("issue "), "{:?}", note(&mut t));
    press(&mut t, "runs");
    t.screenshot();
    t.keys("enter");
    wait(&mut t);
    assert!(page(&mut t).starts_with("run "), "{:?}", note(&mut t));
    t.screenshot();
}
