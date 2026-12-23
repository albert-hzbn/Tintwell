//! Runs real extensions in VS Code's extension host. Needs Node and tools/exthost to have been
//! built; see README.md.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

use exthost::*;
use serde_json::{Value, json};
use text::{Author, Buffer, Change, Edit, Utf16Position};

const WAIT: Duration = Duration::from_secs(10);

struct Running {
    host: ExtensionHost,
    events: Receiver<Event>,
    data: PathBuf,
    buffers: HashMap<PathBuf, Buffer>,
}

const HERE: &str = env!("CARGO_MANIFEST_DIR");
const HELLO: &str = "tests/fixtures/hello";

fn start(name: &str, settings: Value) -> Running {
    start_with(name, settings, HELLO)
}

fn start_with(name: &str, settings: Value, extension: &str) -> Running {
    let here = Path::new(HERE);
    let script = here.join("../../vendor/exthost-dist/exthost.mjs");
    assert!(script.exists(), "build the extension host first: npm run build in tools/exthost");
    let data = std::env::temp_dir().join(format!("texteditor-test-{}-{name}", std::process::id()));
    let config = Config {
        node: "node".into(),
        script,
        data: data.clone(),
        workspace: Some(here.join("tests/fixtures")),
        extensions: vec![Extension::load(&here.join(extension)).unwrap()],
        settings: settings.as_object().unwrap().clone(),
    };
    let (host, events) = ExtensionHost::start(config).unwrap();
    Running { host, events, data, buffers: HashMap::new() }
}

impl Running {
    /// Waits for an event that `pick` accepts, skipping others.
    fn expect<T>(&self, what: &str, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT;
        while let Ok(event) = self.events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            if let Event::ExtensionFailed { id, error } = &event {
                panic!("{id} failed while waiting for {what}: {error}");
            }
            if let Some(found) = pick(event) {
                return found;
            }
        }
        let log = std::fs::read_to_string(self.data.join("stderr.log")).unwrap_or_default();
        panic!("no {what}; missing calls: {:?}; host log: {log}", self.host.missing());
    }

    fn diagnostics(&self) -> Vec<Diagnostic> {
        self.expect("diagnostics", |e| match e {
            Event::Diagnostics { diagnostics, .. } => Some(diagnostics),
            _ => None,
        })
    }

    fn open(&mut self, path: &Path, language: &str, text: &str) {
        let buffer = Buffer::new(text);
        self.host.open(path, language, buffer.snapshot());
        self.buffers.insert(path.into(), buffer);
    }

    fn change(&mut self, path: &Path, change: impl FnOnce(&mut Buffer) -> Vec<Change>) {
        let buffer = self.buffers.get_mut(path).unwrap();
        let changes = change(buffer);
        self.host.changed(path, buffer.snapshot(), &changes);
    }

    fn edit(&mut self, path: &Path, author: Author, edits: Vec<Edit>) {
        self.change(path, |b| b.edit(author, edits).unwrap());
    }

    fn undo(&mut self, path: &Path) {
        self.change(path, |b| b.undo().unwrap());
    }

    fn apply(&mut self, request: EditRequest) {
        if let Some(plan) = self.host.plan(&request) {
            for (path, edits) in plan {
                self.edit(&path, Author::Extension("extension".into()), edits);
            }
            request.accept();
        }
    }

    fn run(&self, command: &str, args: &[Value]) -> Result<Value, RpcError> {
        self.host.execute_command(command, args, WAIT)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if std::env::var_os("KEEP_TEST_DATA").is_none() {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }
}

fn at(line: usize, column: usize) -> Utf16Position {
    Utf16Position { line, column }
}

#[test]
fn a_command_shows_a_message_and_gets_the_answer() {
    let r = start("command", json!({ "hello.name": "Ada" }));
    let result = std::thread::scope(|scope| {
        let result = scope.spawn(|| r.host.execute_command("hello.greet", &[json!("Hi")], WAIT));
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if let Event::Message { severity, text, choice } = r.events.recv_timeout(left).unwrap() {
                assert_eq!((severity, text.as_str()), (Severity::Info, "Hi, Ada!"));
                assert_eq!(choice.buttons, ["Yes", "No"]);
                choice.press(1);
                break;
            }
        }
        result.join().unwrap().unwrap()
    });
    assert_eq!(result, json!({ "pressed": "No", "stored": "No", "version": protocol::VSCODE_VERSION }));
}

#[test]
fn edits_reach_extensions_exactly() {
    let mut r = start("edits", json!({}));
    let file = std::env::temp_dir().join("exact.txt");
    r.open(&file, "plaintext", "a😀 TODO\nsecond\n");
    let found = r.diagnostics();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].start, found[0].end), (at(0, 4), at(0, 8)));
    assert_eq!(found[0].severity, Severity::Warning);

    // Several edits at once, after a character that takes two UTF-16 units.
    let edits = vec![Edit::new(0..1, "xyz\n"), Edit::insert(5, "é"), Edit::new(11..17, "TODO two")];
    r.edit(&file, Author::User, edits);
    let mine = r.buffers[&file].text();
    let theirs = r.run("hello.read", &[]).unwrap();
    assert_eq!(theirs[0]["text"], json!(mine));
    assert_eq!(theirs[0]["version"], 2);
    assert_eq!(theirs[0]["file"], json!(file));
    assert_eq!(r.diagnostics().len(), 2);

    r.undo(&file);
    assert_eq!(r.run("hello.read", &[]).unwrap()[0]["text"], "a😀 TODO\nsecond\n");
    r.host.close(&file);
    assert_eq!(r.run("hello.read", &[]).unwrap(), json!([]));
}

/// Runs a command that asks for edits, and carries them out.
fn run_with_edits(r: &mut Running, command: &str, before: impl FnOnce(&mut Running)) -> Value {
    let args = vec![command.into(), json!([]).into()];
    let call =
        r.host.connection().call(protocol::ext_host::EXT_HOST_COMMANDS, "$executeContributedCommand", args);
    let request = r.expect("an edit", |e| if let Event::Edit(e) = e { Some(e) } else { None });
    before(r);
    r.apply(request);
    call.wait(WAIT).unwrap().json().clone()
}

#[test]
fn extensions_can_edit_and_are_named_as_author() {
    let mut r = start("extension-edits", json!({}));
    let file = std::env::temp_dir().join("edited.txt");
    let other = std::env::temp_dir().join("other.txt");
    r.open(&other, "plaintext", "😀 b\n");
    r.open(&file, "plaintext", "one two\n");
    r.run("hello.read", &[]).unwrap();
    assert_eq!(run_with_edits(&mut r, "hello.edit", |_| ()), json!([true, "ONE two\n"]));
    let author = &r.buffers[&file].provenance()[0].author;
    assert_eq!(*author, Author::Extension("extension".into()));

    // The user types before the edit arrives: it must not land in the wrong place.
    let typed = |r: &mut Running| r.edit(&file, Author::User, vec![Edit::insert(0, "hey ")]);
    assert_eq!(run_with_edits(&mut r, "hello.edit", typed), json!([false, "hey ONE two\n"]));

    assert_eq!(run_with_edits(&mut r, "hello.editAll", |_| ()), true);
    assert_eq!(r.buffers[&other].text(), "😀 B\n");
    assert_eq!(r.buffers[&file].text(), "HEY ONE TWO\n");
}

#[test]
fn many_random_edits_stay_in_sync() {
    let mut r = start("random", json!({}));
    let file = std::env::temp_dir().join("random.txt");
    r.open(&file, "plaintext", "one\ntwo 😀\nthree\n");
    let mut seed = 42u64;
    let mut below = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for _ in 0..500 {
        let text = r.buffers[&file].text();
        let mut point = || (0..=below(text.len() + 1)).rev().find(|i| text.is_char_boundary(*i)).unwrap();
        let (a, b) = (point(), point());
        let end = a.max(b).min(a.min(b) + 6);
        let range = a.min(b)..(0..=end).rev().find(|i| text.is_char_boundary(*i)).unwrap();
        let new = ["", "x", "\n", "é😀", "word word\nword"][below(5)];
        r.edit(&file, Author::User, vec![Edit::new(range, new)]);
    }
    let buffer = &r.buffers[&file];
    let theirs = r.run("hello.read", &[]).unwrap();
    assert_eq!(theirs[0]["text"], json!(buffer.text()));
    assert_eq!(theirs[0]["version"], buffer.version() + 1);
}

#[test]
fn hover_comes_from_the_extension() {
    let mut r = start("hover", json!({}));
    let file = std::env::temp_dir().join("hover.txt");
    r.open(&file, "plaintext", "some words TODO\n");
    // Commands run after activation, so the provider is registered by the time this returns.
    r.run("hello.read", &[]).unwrap();
    let hover = |r: &Running| {
        r.host.ask(("$registerHoverProvider", "$provideHover"), &file, at(0, 6), Value::Null, WAIT)
    };
    assert_eq!(hover(&r)[0]["contents"][0]["value"], "word: words");
}

#[test]
fn extensions_can_use_files() {
    let r = start("files", json!({}));
    let folder = r.data.join("work");
    let result = r.run("hello.files", &[json!(folder)]).unwrap();
    assert_eq!(
        result,
        json!({
            "read": "héllo",
            "size": 6,
            "names": [["a.txt", 1], ["b.txt", 1], ["sub", 2]],
            "missing": "FileNotFound",
            "overwrite": "FileExists",
            "trash": "Unavailable",
            "unknown": "Unavailable",
        })
    );
    assert!(folder.join("a.txt").exists(), "a refused trash request must not delete");
}

#[test]
fn errors_and_gaps_are_reported() {
    let r = start("errors", json!({}));
    let error = r.run("hello.fail", &[]).unwrap_err();
    assert!(error.to_string().contains("deliberate failure"), "{error}");
    assert!(r.run("hello.nothing", &[]).is_err());
    let error = r.run("hello.unsupported", &[]).unwrap_err();
    assert!(error.to_string().contains("not supported yet"), "{error}");
    // The misspelling is VS Code's own.
    assert_eq!(r.host.missing().get("MainThreadDiaglogs.$showOpenDialog"), Some(&1));
}

#[test]
fn a_busy_extension_does_not_block_editing() {
    let mut r = start("busy", json!({}));
    let file = std::env::temp_dir().join("busy.txt");
    r.open(&file, "plaintext", "");
    r.run("hello.read", &[]).unwrap();

    let spin = r.host.execute_command("hello.spin", &[json!(2000)], Duration::from_millis(100));
    assert_eq!(spin, Err(RpcError::TimedOut));
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    for i in 0..5000 {
        let before = Instant::now();
        r.edit(&file, Author::User, vec![Edit::insert(i, "x")]);
        slowest = slowest.max(before.elapsed());
    }
    let total = start.elapsed();
    println!("5000 edits while the host was hung: {total:?}, slowest {slowest:?}");
    assert!(total < Duration::from_millis(1500), "the host was still spinning: {total:?}");
    // It catches up afterwards.
    assert_eq!(r.run("hello.read", &[]).unwrap()[0]["text"], json!("x".repeat(5000)));
}

#[test]
fn a_crash_is_reported_and_loses_no_text() {
    let mut r = start("crash", json!({}));
    let file = std::env::temp_dir().join("crash.txt");
    r.open(&file, "plaintext", "kept");
    assert_eq!(r.run("hello.crash", &[]), Err(RpcError::Closed));
    r.expect("close", |e| matches!(e, Event::Closed).then_some(()));
    r.edit(&file, Author::User, vec![Edit::insert(4, "!")]);
    assert_eq!(r.buffers[&file].text(), "kept!");
    assert_eq!(r.run("hello.read", &[]), Err(RpcError::Closed));
}

#[test]
fn stopping_ends_the_process() {
    let r = start("stop", json!({}));
    let id = r.host.process_id();
    let start = Instant::now();
    drop(r);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(!Path::new(&format!("/proc/{id}")).exists());
}

/// VS Code's own JSON extension, unmodified apart from telemetry. It runs a language server in a
/// further process, so this covers a real LSP client from start to finish.
#[test]
fn vscodes_json_extension_works() {
    let file = std::env::temp_dir().join("settings-under-test.json");
    let schema = json!({
        "type": "object",
        "properties": {
            "port": { "type": "number", "description": "Where to listen" },
            "host": { "type": "string" },
        },
    });
    let settings = json!({
        "json.validate.enable": true,
        "json.schemaDownload.enable": false,
        "json.schemas": [{ "fileMatch": ["settings-under-test.json"], "schema": schema }],
    });
    let extension = "../../vendor/exthost-dist/extensions/json-language-features";
    let mut r = start_with("json", settings, extension);
    r.open(&file, "json", "{\n  \"port\": \"x\",\n}\n");

    let mut found = vec![];
    while found.len() < 2 {
        found = r.diagnostics();
    }
    found.sort_by_key(|d| d.start);
    println!("{found:#?}");
    assert_eq!(found[0].start, at(1, 10));
    assert!(found[0].message.contains("Expected \"number\""));
    assert!(found[1].message.contains("Trailing comma"));

    r.edit(&file, Author::User, vec![Edit::new(12..16, "80")]);
    while !found.is_empty() {
        found = r.diagnostics();
    }
    assert_eq!(r.buffers[&file].text(), "{\n  \"port\": 80\n}\n");

    let hover = ("$registerHoverProvider", "$provideHover");
    let hover = r.host.ask(hover, &file, at(1, 4), Value::Null, WAIT);
    assert!(hover[0].to_string().contains("Where to listen"), "{hover:?}");

    let completion = ("$registerCompletionsProvider", "$provideCompletionItems");
    r.edit(&file, Author::User, vec![Edit::insert(14, ", ")]);
    let items = r.host.ask(completion, &file, at(1, 14), json!({ "triggerKind": 0 }), WAIT);
    assert!(items[0].to_string().contains("host"), "{items:?}");
    // Schemas on disk are reloaded when they change, which needs file watching.
    let missing: Vec<_> = r.host.missing().into_keys().collect();
    assert_eq!(missing, ["MainThreadFileSystemEventService.$watch"]);
}
