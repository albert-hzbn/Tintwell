//! Text that was not saved when the editor crashed. A crash is played by copying what a window has kept, since
//! nothing locks the copy.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use testing::Test;

fn recover(t: &mut Test, folder: &Path) {
    let folder = folder.to_owned();
    t.change(|w, window, cx| w.recover_unsaved(folder, window, cx));
    t.draw();
}

fn pause(t: &mut Test) {
    // Once for what is new, and once to find that there is nothing more.
    for _ in 0..3 {
        t.cx.advance_clock(Duration::from_millis(1100));
        t.draw();
    }
}

/// The texts that are kept in a folder.
fn kept(folder: &Path) -> Vec<PathBuf> {
    let windows = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = windows.flat_map(|window| fs::read_dir(window.path()).into_iter().flatten().flatten());
    files.map(|file| file.path()).filter(|path| path.extension().is_some_and(|end| end == "txt")).collect()
}

/// What is left in `folder` if the computer stops now, in a folder of its own.
fn crash(folder: &Path, name: &str) -> PathBuf {
    let copy = folder.with_file_name(name);
    for text in kept(folder) {
        let window = copy.join("window");
        fs::create_dir_all(&window).unwrap();
        fs::copy(&text, window.join(text.file_name().unwrap())).unwrap();
    }
    copy
}

#[test]
fn unsaved_text_comes_back_after_a_crash() {
    let mut t = Test::new("crash", "a.txt", "one\ntwo\n");
    let folder = t.folder.join("unsaved");
    recover(&mut t, &folder);
    assert!(!folder.exists(), "there is nothing to keep yet");
    t.keys("down x ctrl-n n e w enter ä");
    pause(&mut t);
    let copy = crash(&folder, "copy");
    assert_eq!(kept(&copy).len(), 2);

    let mut next = Test::new("crash-next", "c.txt", "");
    next.keys("ctrl-w");
    recover(&mut next, &copy);
    assert_eq!(next.titles(), ["a.txt •", "Untitled-2 •"]);
    assert_eq!(next.notices(), ["Unsaved text is back: a.txt, Untitled-2."]);
    assert_eq!(next.text(), "new\nä");
    next.keys("ctrl-pageup");
    assert_eq!((next.text().as_str(), next.position()), ("one\nxtwo\n", (1, 1)));
    // The old copies stay until there are new ones.
    pause(&mut next);
    assert_eq!(kept(&copy).len(), 2);
    assert!(!copy.join("window").exists());
    // Undoing leads to what is on the disk, and then nothing has to be kept.
    next.keys("ctrl-z");
    assert_eq!(next.titles()[0], "a.txt");
    pause(&mut next);
    assert_eq!(kept(&copy).len(), 1);
}

#[test]
fn nothing_is_kept_that_was_saved_or_given_up() {
    let mut t = Test::new("crash-saved", "a.txt", "one\n");
    let folder = t.folder.join("unsaved");
    recover(&mut t, &folder);
    t.keys("x ctrl-n y");
    pause(&mut t);
    assert_eq!(kept(&folder).len(), 2);
    t.keys("ctrl-pageup ctrl-s");
    t.wait("saving", |t| t.titles()[0] == "a.txt");
    pause(&mut t);
    assert_eq!(kept(&folder).len(), 1);
    // Another window of the same user leaves them alone.
    let mut other = Test::new("crash-other", "b.txt", "");
    recover(&mut other, &folder);
    assert_eq!((other.titles(), other.notices().len()), (vec!["b.txt".to_owned()], 0));
    t.keys("ctrl-pagedown ctrl-w");
    let question = t.work(|w, _| w.question().is_some());
    assert!(question);
    t.keys("ctrl-d");
    pause(&mut t);
    assert_eq!((t.titles(), kept(&folder).len()), (vec!["a.txt".to_owned()], 0));
    t.keys("ctrl-n z");
    pause(&mut t);
    assert_eq!(kept(&folder).len(), 1);
    t.keys("ctrl-q");
    t.quick_keys("ctrl-d");
    t.cx.run_until_parked();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "it was said that it can go");
}

#[test]
fn a_file_that_changed_since_the_crash_is_not_overwritten() {
    let mut t = Test::new("crash-changed", "a.txt", "one\n");
    let folder = t.folder.join("unsaved");
    fs::write(t.folder.join("gone.txt"), "gone\n").unwrap();
    recover(&mut t, &folder);
    t.keys("x");
    t.open("gone.txt");
    t.keys("y");
    pause(&mut t);
    let copy = crash(&folder, "copy");
    fs::write(t.folder.join("a.txt"), "another program\n").unwrap();
    fs::remove_file(t.folder.join("gone.txt")).unwrap();

    let mut next = Test::new("crash-changed-next", "c.txt", "");
    next.keys("ctrl-w");
    recover(&mut next, &copy);
    assert_eq!(next.titles(), ["a.txt •", "gone.txt •"]);
    let notice = next.notices().remove(0);
    assert!(notice.contains("a.txt was changed by another program"), "{notice}");
    next.keys("ctrl-pageup ctrl-s");
    next.wait("the answer", |t| t.notices().iter().any(|notice| notice.contains("not saved")));
    assert_eq!((next.text().as_str(), t.on_disk("a.txt").as_str()), ("xone\n", "another program\n"));
}

#[test]
fn what_was_kept_joins_the_files_that_are_open_already() {
    let mut t = Test::new("crash-open", "a.txt", "one\n");
    let folder = t.folder.join("unsaved");
    recover(&mut t, &folder);
    t.keys("x");
    pause(&mut t);
    let (copy, again) = (crash(&folder, "copy"), crash(&folder, "again"));
    let path = t.folder.join("a.txt");
    let mut next = Test::new("crash-open-next", "c.txt", "c\n");
    next.change(|w, window, cx| w.open_path(&path, window, cx));
    recover(&mut next, &copy);
    assert_eq!((next.titles(), next.text()), (vec!["c.txt".into(), "a.txt •".into()], "xone\n".into()));
    // Somebody typed there already, so that text stays, and the other one gets its own tab.
    next.keys("z");
    recover(&mut next, &again);
    assert_eq!(next.titles(), ["c.txt", "a.txt •", "a.txt •"]);
    assert_eq!(next.text(), "xzone\n");
}
