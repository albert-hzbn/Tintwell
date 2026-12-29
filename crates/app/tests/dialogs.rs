//! Everything that asks something: file dialogs and questions about unsaved changes.

use std::path::{Path, PathBuf};

use app::{file::FileOnDisk, workspace::Workspace};
use gpui::{Entity, TestAppContext, VisualTestContext};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("tintwell-dialogs-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path.canonicalize().unwrap())
    }

    fn file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(name)).ok()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
    file: Option<&Path>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(app::bind_keys);
    let opened = file.map(|path| FileOnDisk::open(path).unwrap());
    let root = folder.0.clone();
    cx.add_window_view(|window, cx| Workspace::new(opened, root, window, cx))
}

/// Presses keys as written for Linux and Windows. macOS uses Cmd for nearly all of them.
fn press(cx: &mut VisualTestContext, keys: &str) {
    let keys =
        if cfg!(target_os = "macos") { keys.replace("ctrl-k s", "cmd-alt-s") } else { keys.to_owned() };
    let cmd = |key: &str| match key {
        "ctrl-r" => key.to_owned(),
        _ => key.replace("ctrl-", "cmd-"),
    };
    let mac = cfg!(target_os = "macos");
    let keys: Vec<_> = keys.split(' ').map(|k| if mac { cmd(k) } else { k.to_owned() }).collect();
    cx.simulate_keystrokes(&keys.join(" "));
}

fn titles(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |w, _| w.titles())
}

#[gpui::test]
fn opening_files(cx: &mut TestAppContext) {
    let folder = Folder::new("open");
    let (a, b) = (folder.file("a.txt", "a"), folder.file("b.rs", "b"));
    let (workspace, cx) = open(cx, &folder, None);
    press(cx, "ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![a.clone(), b.clone()]));
    cx.run_until_parked();
    assert_eq!(titles(&workspace, cx), ["a.txt", "b.rs"]);
    assert_eq!(workspace.read_with(cx, |w, _| w.language()), "rust");
    press(cx, "ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![a.clone(), folder.0.join("sub")]));
    cx.run_until_parked();
    assert_eq!(titles(&workspace, cx), ["a.txt", "b.rs", "sub"], "an open file is not opened twice");
    press(cx, "ctrl-r");
    let recent = |w: &Workspace, cx: &gpui::App| {
        w.picker().unwrap().read(cx).labels().map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(workspace.read_with(cx, recent), ["b.rs", "a.txt"]);
}

#[gpui::test]
fn choosing_a_folder(cx: &mut TestAppContext) {
    let folder = Folder::new("folder");
    let a = folder.file("a.txt", "a");
    std::fs::create_dir(folder.0.join("inner")).unwrap();
    let inner = folder.0.join("inner");
    folder.file("inner/b.txt", "b");
    let (workspace, cx) = open(cx, &folder, Some(&a));
    let tree = |w: &Workspace, cx: &gpui::App| w.file_tree().map(|t| t.read(cx).lines());
    assert_eq!(workspace.read_with(cx, tree), None);
    press(cx, "ctrl-k ctrl-o");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![inner.clone()])
    });
    cx.run_until_parked();
    assert_eq!(workspace.read_with(cx, tree).unwrap(), ["b.txt"]);
    assert_eq!(workspace.read_with(cx, |w, _| w.folder().to_owned()), inner);
    // Files saved for the first time appear.
    press(cx, "ctrl-n x ctrl-s");
    cx.simulate_new_path_selection(|dir| Some(dir.join("a new one")));
    cx.run_until_parked();
    assert_eq!(workspace.read_with(cx, tree).unwrap(), ["a new one", "b.txt"]);
    // Cancelling changes nothing.
    press(cx, "ctrl-k ctrl-o");
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(workspace.read_with(cx, |w, _| w.folder().to_owned()), inner);
}

#[cfg(unix)]
#[gpui::test]
fn downloading_from_a_host(cx: &mut TestAppContext) {
    // Downloads have a thread of their own, which wakes the window.
    cx.executor().allow_parking();
    let folder = Folder::new("download");
    for inner in ["host/run", "here"] {
        std::fs::create_dir_all(folder.0.join(inner)).unwrap();
    }
    folder.file("host/run/OUTCAR", "energy");
    folder.file("here/OUTCAR", "mine");
    let (workspace, cx) = open(cx, &folder, None);
    let ssh = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    workspace.update(cx, |w, _| w.use_ssh(ssh, "/dev/null".into()));
    // Timers in tests do not follow the real clock.
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..5 {
            cx.executor().advance_clock(std::time::Duration::from_millis(500));
            cx.run_until_parked();
        }
    };
    let notices = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |w, _| w.notices().map(str::to_owned).collect::<Vec<_>>())
    };
    press(cx, "ctrl-alt-g");
    assert!(workspace.read_with(cx, |w, _| w.picker().is_none()), "there is no host yet");
    press(cx, "ctrl-alt-o");
    cx.simulate_input("box");
    press(cx, "enter");
    settle(cx);
    press(cx, "escape");

    // A file by its address.
    let here = folder.0.join("here");
    let choose = |cx: &mut VisualTestContext| {
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files);
            Some(vec![here.clone()])
        });
        let before = notices(cx).len();
        let start = std::time::Instant::now();
        while !notices(cx).iter().skip(before).any(|n| n.contains("downloaded")) {
            assert!(start.elapsed().as_secs() < 20, "it takes too long: {:?}", notices(cx));
            std::thread::sleep(std::time::Duration::from_millis(10));
            settle(cx);
        }
    };
    press(cx, "ctrl-alt-g");
    cx.simulate_input(&format!("{}/host/run/OUT", folder.0.display()));
    settle(cx);
    press(cx, "enter");
    choose(cx);
    assert_eq!(folder.read("here/OUTCAR").unwrap(), "mine", "nothing is replaced");
    assert_eq!(folder.read("here/OUTCAR copy").unwrap(), "energy");
    assert!(notices(cx).last().unwrap().starts_with("OUTCAR copy was downloaded to"), "{:?}", notices(cx));

    // A folder in the tree.
    press(cx, "ctrl-alt-b");
    cx.simulate_input(&format!("{}/host/", folder.0.display()));
    settle(cx);
    press(cx, "enter");
    settle(cx);
    press(cx, "down alt-shift-d");
    choose(cx);
    assert_eq!(folder.read("here/run/OUTCAR").unwrap(), "energy", "{:?}", notices(cx));
}

#[gpui::test]
fn saving_in_a_new_place(cx: &mut TestAppContext) {
    let folder = Folder::new("save-as");
    let a = folder.file("a.txt", "a");
    let (workspace, cx) = open(cx, &folder, Some(&a));
    press(cx, "ctrl-n x ctrl-s");
    cx.simulate_new_path_selection(|_| Some(a.clone()));
    cx.run_until_parked();
    assert_eq!(folder.read("a.txt").unwrap(), "a", "the other tab's file must stay as it is");
    assert!(workspace.read_with(cx, |w, _| w.notices().any(|n| n.contains("another tab"))));

    press(cx, "ctrl-s");
    cx.simulate_new_path_selection(|dir| Some(dir.join("new.py")));
    cx.run_until_parked();
    assert_eq!(folder.read("new.py").unwrap(), "x");
    assert_eq!(titles(&workspace, cx), ["a.txt", "new.py"]);
    assert_eq!(workspace.read_with(cx, |w, _| w.language()), "python");

    press(cx, "y ctrl-shift-s");
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(titles(&workspace, cx), ["a.txt", "new.py \u{2022}"], "cancelling changes nothing");
    press(cx, "ctrl-s");
    assert_eq!(folder.read("new.py").unwrap(), "xy");
}

/// The question on screen and the files in it.
fn question(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<(String, Vec<String>)> {
    workspace.read_with(cx, |w, cx| {
        let view = w.question()?.read(cx);
        Some((view.question(), view.files().map(str::to_owned).collect()))
    })
}

#[gpui::test]
fn closing_asks_about_unsaved_changes(cx: &mut TestAppContext) {
    let folder = Folder::new("close");
    let a = folder.file("a.txt", "");
    let b = folder.file("b.txt", "");
    let (workspace, cx) = open(cx, &folder, Some(&a));
    press(cx, "1 ctrl-w");
    assert_eq!(question(&workspace, cx).unwrap(), ("Save changes to a.txt?".into(), vec!["a.txt".into()]));
    press(cx, "x ctrl-n ctrl-w escape");
    assert_eq!(question(&workspace, cx), None);
    assert_eq!(titles(&workspace, cx), ["a.txt \u{2022}"], "nothing else works during the question");
    press(cx, "2");
    assert_eq!(workspace.read_with(cx, |w, cx| w.editor().read(cx).text()), "12", "typing goes on");

    workspace.update_in(cx, |w, window, cx| w.open_path(&b, window, cx));
    press(cx, "3 ctrl-w ctrl-d");
    assert_eq!((titles(&workspace, cx).len(), folder.read("b.txt").unwrap()), (1, "".into()));
    press(cx, "ctrl-w enter");
    assert_eq!(titles(&workspace, cx), ["Untitled-1"]);
    assert_eq!(folder.read("a.txt").unwrap(), "12");
}

#[gpui::test]
fn one_question_for_all_files(cx: &mut TestAppContext) {
    let folder = Folder::new("all");
    let (a, b, c) = (folder.file("a.txt", ""), folder.file("b.txt", ""), folder.file("c.txt", ""));
    let (workspace, cx) = open(cx, &folder, Some(&a));
    press(cx, "1");
    for path in [&b, &c] {
        workspace.update_in(cx, |w, window, cx| w.open_path(path, window, cx));
    }
    press(cx, "3 ctrl-q");
    let expected = ("Save changes to 2 files?".to_owned(), vec!["a.txt".to_owned(), "c.txt".to_owned()]);
    assert_eq!(question(&workspace, cx).unwrap(), expected);
    // From Save to the left is Cancel.
    press(cx, "left enter");
    assert_eq!((question(&workspace, cx), cx.windows().len()), (None, 1));

    std::fs::write(&c, "changed by another program").unwrap();
    press(cx, "ctrl-q enter");
    assert_eq!(cx.windows().len(), 1, "a file that could not be saved keeps the window open");
    assert_eq!(titles(&workspace, cx), ["a.txt", "b.txt", "c.txt \u{2022}"]);
    // Going around leads to Don't Save.
    press(cx, "ctrl-q tab enter");
    assert_eq!(cx.windows().len(), 0);
    assert_eq!((folder.read("a.txt").unwrap(), folder.read("b.txt").unwrap()), ("1".into(), "".into()));
    assert_eq!(folder.read("c.txt").unwrap(), "changed by another program");
}

#[gpui::test]
fn exit_waits_for_the_answers(cx: &mut TestAppContext) {
    let folder = Folder::new("exit");
    let (_workspace, cx) = open(cx, &folder, None);
    press(cx, "x ctrl-q enter");
    assert_eq!(cx.windows().len(), 1);
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1, "without a place to save, the window stays");
    press(cx, "ctrl-q enter");
    cx.simulate_new_path_selection(|dir| Some(dir.join("saved.txt")));
    cx.run_until_parked();
    assert_eq!(folder.read("saved.txt").unwrap(), "x");
    assert_eq!(cx.windows().len(), 0);
}

#[gpui::test]
fn exit_waits_for_a_file_that_is_being_written(cx: &mut TestAppContext) {
    let folder = Folder::new("exit-writing");
    let (a, b) = (folder.file("a.txt", ""), folder.file("b.txt", ""));
    let keys = if cfg!(target_os = "macos") { ["x", "cmd-s", "cmd-q"] } else { ["x", "ctrl-s", "ctrl-q"] };
    // Nothing in the background is done between the keys.
    let quickly = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            for key in keys {
                window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
            }
        });
        cx.run_until_parked();
    };
    let mut other = cx.clone();
    let (_workspace, first) = open(cx, &folder, Some(&a));
    quickly(first);
    assert_eq!((folder.read("a.txt").unwrap().as_str(), first.windows().len()), ("x", 0));

    // If the file cannot be written, the window stays and asks.
    let (workspace, second) = open(&mut other, &folder, Some(&b));
    folder.file("b.txt", "by another program");
    quickly(second);
    assert_eq!(second.windows().len(), 1);
    assert!(question(&workspace, second).is_some());
    assert_eq!(folder.read("b.txt").unwrap(), "by another program");
}

#[gpui::test]
fn save_all_and_revert(cx: &mut TestAppContext) {
    let folder = Folder::new("save-all");
    let (a, b) = (folder.file("a.txt", "a"), folder.file("b.txt", "b"));
    let (workspace, cx) = open(cx, &folder, Some(&a));
    press(cx, "1");
    workspace.update_in(cx, |w, window, cx| w.open_path(&b, window, cx));
    press(cx, "2 ctrl-k s");
    cx.run_until_parked();
    assert_eq!((folder.read("a.txt").unwrap(), folder.read("b.txt").unwrap()), ("1a".into(), "2b".into()));

    let text = |cx: &mut VisualTestContext| workspace.read_with(cx, |w, cx| w.editor().read(cx).text());
    folder.file("b.txt", "2é, by others");
    press(cx, "3 ctrl-k u");
    assert_eq!(text(cx), "2é, by others");
    assert_eq!(titles(&workspace, cx), ["a.txt", "b.txt"]);
    press(cx, "ctrl-z");
    assert_eq!(text(cx), "23b", "reverting can be undone");
}
