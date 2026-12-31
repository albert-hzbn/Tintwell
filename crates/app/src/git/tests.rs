//! Repositories that are made for the test, read with the real `git`.

use super::*;

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let folder = std::env::temp_dir().join(format!("tintwell-git-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let place = Place(folder.canonicalize().unwrap());
        place.git("init -q -b main");
        place
    }

    fn git(&self, args: &str) {
        let settings = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        let done = command(&self.0).args(settings).args(args.split(' ')).output().unwrap();
        assert!(done.status.success(), "{args}: {}", String::from_utf8_lossy(&done.stderr));
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn commit(&self) {
        self.git("add -A");
        self.git("commit -q -m all");
    }

    fn kind(&self, name: &str) -> Option<Kind> {
        Repository::read(&self.0).unwrap().change(&self.0.join(name)).map(|change| change.kind)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn files_are_known_by_how_they_changed() {
    let place = Place::new("kinds");
    place.write(".gitignore", "ignored\n");
    let long = "a text that is long enough to be recognized\n".repeat(5);
    for name in ["same", "changed", "gone", "sub/ä b.txt"] {
        place.write(name, "one\n");
    }
    place.write("old name", &long);
    place.commit();
    place.write("changed", "two\n");
    place.write("sub/ä b.txt", "two\n");
    place.write("new/deep/file", "");
    place.write("ignored", "");
    place.write("added", "");
    place.git("add added");
    fs::remove_file(place.0.join("gone")).unwrap();
    fs::rename(place.0.join("old name"), place.0.join("new name")).unwrap();
    place.git("add --all -- *name");
    let expected = [
        ("same", None),
        ("changed", Some(Kind::Changed)),
        ("sub/ä b.txt", Some(Kind::Changed)),
        ("gone", Some(Kind::Deleted)),
        ("new", Some(Kind::New)),
        ("new/deep/file", Some(Kind::New)),
        ("ignored", None),
        ("added", Some(Kind::Added)),
        ("new name", Some(Kind::Renamed)),
        ("old name", None),
    ];
    for (name, kind) in expected {
        assert_eq!(place.kind(name), kind, "{name}");
    }
    // From a folder inside, everything is known too.
    let repository = Repository::read(&place.0.join("sub")).unwrap();
    assert_eq!((&repository.top, &*repository.branch), (&place.0, "main"));
    let renamed = repository.change(&place.0.join("new name")).unwrap();
    assert_eq!(renamed.from, Some(place.0.join("old name")));
    let before = committed(&place.0.join("new name"), renamed.from.as_deref()).unwrap();
    assert_eq!(before.text(), long);
}

#[test]
fn a_file_is_read_as_it_was_in_the_last_commit() {
    let place = Place::new("committed");
    assert_eq!(Repository::read(&place.0).unwrap().branch, "main", "also before the first commit");
    place.write("sub/a.txt", "\u{feff}one\r\n");
    fs::write(place.0.join("bytes"), [0xff, 0]).unwrap();
    place.write("later", "");
    assert!(committed(&place.0.join("sub/a.txt"), None).is_none());
    place.git("add sub bytes");
    place.git("commit -q -m first");
    place.write("sub/a.txt", "two\n");
    place.git("add -A");
    assert_eq!(committed(&place.0.join("sub/a.txt"), None).unwrap().text(), "one\r\n");
    assert!(committed(&place.0.join("bytes"), None).is_none(), "not text");
    assert!(committed(&place.0.join("later"), None).is_none(), "not in the commit");
    fs::remove_dir_all(place.0.join("sub")).unwrap();
    assert_eq!(committed(&place.0.join("sub/a.txt"), None).unwrap().text(), "one\r\n");
    assert!(committed(Path::new("/"), None).is_none());
}

#[test]
fn a_commit_is_noticed() {
    let place = Place::new("stamp");
    place.write("a", "");
    let before = Repository::read(&place.0).unwrap();
    assert_eq!(before.stamp_now(), before.stamp);
    place.commit();
    assert_ne!(before.stamp_now(), before.stamp);
    place.git("checkout -q --detach");
    assert_eq!(Repository::read(&place.0).unwrap().branch.len(), 8, "the start of the commit");
}

#[cfg(unix)]
#[test]
fn a_repository_cannot_run_programs() {
    let place = Place::new("harmless");
    place.write("a", "one\n");
    place.write(".gitattributes", "* filter=evil\n");
    place.commit();
    let trace = place.0.join(".git/trace");
    let program = format!("touch '{}'; cat", trace.display());
    for name in ["filter.evil.clean", "filter.evil.smudge", "filter.evil.process", "core.fsmonitor"] {
        assert!(command(&place.0).args(["config", name, &program]).status().unwrap().success());
    }
    place.git("config filter.evil.required true");
    // As long as before, so that Git has to look into it.
    place.write("a", "two\n");
    // This shows that the program would be run.
    let plain = Command::new("git").current_dir(&place.0).arg("status").output().unwrap();
    assert!(trace.exists(), "{plain:?}");
    fs::remove_file(&trace).unwrap();
    place.write("a", "six\n");
    assert_eq!(place.kind("a"), Some(Kind::Changed));
    assert_eq!(committed(&place.0.join("a"), None).unwrap().text(), "one\n");
    assert!(!trace.exists());
}

#[test]
fn strange_answers_do_no_harm() {
    let answers: [&[u8]; 6] = [b"", b"1", b"1 .M", b"2 R", b"\0\0u x\0", b"? \0# branch.head"];
    for answer in answers {
        parse(answer, Path::new("/top"));
    }
}

#[test]
fn hosts_are_found_in_all_kinds_of_addresses() {
    let place = Place::new("hosts");
    assert!(hosts(&place.0).is_empty());
    for (name, address) in [
        ("a", "https://me:key@GitHub.com/a/b.git"),
        ("b", "git@github.com:a/b"),
        ("c", "ssh://git@example.org:2222/a/b"),
        ("d", "/home/me/b"),
        ("e", "../b"),
    ] {
        place.git(&format!("remote add {name} {address}"));
    }
    assert_eq!(hosts(&place.0), ["example.org", "github.com"]);
}
