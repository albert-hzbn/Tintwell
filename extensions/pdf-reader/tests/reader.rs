//! Talks to the program in the way the editor does.

mod common;

use std::{path::Path, sync::mpsc, time::Duration};

use extension::{Answer, Ask, Manifest, Page, Process};

struct Reader(Process);

impl Reader {
    fn new() -> Reader {
        Reader(Process::start(Path::new(env!("CARGO_BIN_EXE_pdf-reader"))).unwrap())
    }

    fn ask(&self, document: u64, ask: Ask) -> Answer {
        let (sender, answer) = mpsc::channel();
        self.0.ask(document, ask, move |answer| drop(sender.send(answer)));
        answer.recv_timeout(Duration::from_secs(60)).expect("there is always an answer")
    }

    fn open(&self, document: u64, path: &Path, password: &str) -> Answer {
        self.ask(
            document,
            Ask::Open { path: path.into(), password: password.into(), beside: None, top: None },
        )
    }
}

fn file(name: &str, content: &[u8]) -> std::path::PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = folder.join(format!("{}-{name}", std::process::id()));
    std::fs::write(&path, content).unwrap();
    path
}

fn reason(answer: Answer) -> String {
    if let Answer::Failed { reason } = answer { reason } else { panic!("{answer:?}") }
}

#[test]
fn pages_are_drawn_and_have_text() {
    let path = file("two.pdf", &common::pdf(&[&["Hello world", "Second line"], &["Office"]]));
    let reader = Reader::new();
    let page = Page { width: 400., height: 500. };
    assert_eq!(
        reader.open(1, &path, ""),
        Answer::Opened {
            pages: vec![page; 2],
            picture: false,
            frames: vec![],
            video: None,
            solid: None,
            form: None,
            notebook: false,
            program: false,
            board: false,
        }
    );
    std::fs::remove_file(path).unwrap(); // It has been read.

    let Answer::Drawn { width, height, pixels } =
        reader.ask(1, Ask::Draw { page: 0, width: 801, height: 1000 })
    else {
        panic!("no picture")
    };
    assert_eq!((width, height), (801, 1000));
    let pixel = |x: u32, y: u32| &pixels[((y * width + x) * 4) as usize..][..4];
    assert_eq!(pixel(10, 10), [255, 255, 255, 255]);
    assert_eq!(pixel(720, 80), [0, 0, 255, 255], "red, with blue first");
    let dark = |y: std::ops::Range<u32>| y.flat_map(|y| (0..600).map(move |x| (x, y)));
    let count = dark(50..90).filter(|(x, y)| pixel(*x, *y)[0] < 100).count();
    assert!(count > 500, "the first line is missing: {count}");

    let Answer::Text(text) = reader.ask(1, Ask::Text { page: 0 }) else { panic!("no text") };
    assert_eq!(text.text, "Hello world\nSecond line");
    let [left, top, right, bottom] = text.boxes[0];
    assert!((left - 50.).abs() < 1. && right > 60. && right < 70. && top < 30. && bottom > 40., "{text:?}");
    assert_eq!(reason(reader.ask(1, Ask::Text { page: 2 })), "there is no such page");
}

#[test]
fn bad_files_and_passwords() {
    let reader = Reader::new();
    let bad = file("bad.pdf", b"not a pdf at all");
    assert!(reason(reader.open(1, &bad, "")).contains("not a PDF file"));
    assert!(reason(reader.open(2, Path::new("/no/such.pdf"), "")).contains("No such file"));
    let locked = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/locked.pdf");
    assert_eq!(reader.open(3, &locked, ""), Answer::NeedsPassword);
    assert_eq!(reader.open(4, &locked, "wrong"), Answer::NeedsPassword);
    assert!(matches!(reader.open(5, &locked, "secret"), Answer::Opened { .. }));
    let Answer::Text(text) = reader.ask(5, Ask::Text { page: 0 }) else { panic!("no text") };
    assert_eq!(text.text, "Locked words");
    reader.0.close(5);
    assert_eq!(reason(reader.ask(5, Ask::Text { page: 0 })), "the file is not open");
    std::fs::remove_file(bad).unwrap();
}

/// Damaged files must not end the program, since it may be showing others.
#[test]
fn damaged_files_do_no_harm() {
    let good = common::pdf(&[&["Hello world"], &["More"]]);
    let reader = Reader::new();
    let path = file("damaged.pdf", &good);
    let mut random = 1u32;
    for document in 0..150 {
        let mut content = good.clone();
        for _ in 0..6 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = (random >> 8) as usize % content.len();
            content[at] = (random >> 4) as u8;
        }
        content.truncate(content.len() - document as usize % 40 * 10);
        std::fs::write(&path, content).unwrap();
        if let Answer::Opened { pages, .. } = reader.open(document, &path, "") {
            for page in 0..pages.len() {
                reader.ask(document, Ask::Draw { page, width: 100, height: 100 });
                reader.ask(document, Ask::Text { page });
            }
        }
        reader.0.close(document);
    }
    assert!(!reader.0.has_ended());
    std::fs::write(&path, good).unwrap();
    assert!(matches!(reader.open(999, &path, ""), Answer::Opened { .. }));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_manifest_fits_the_program() {
    let text = include_str!("../extension.json");
    let manifest: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(manifest["program"], env!("CARGO_PKG_NAME"));
    assert_eq!(manifest["protocol"], extension::PROTOCOL);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("manifest-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("extension.json"), text).unwrap();
    std::fs::write(folder.join(format!("pdf-reader{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
    assert!(Manifest::read(&folder).unwrap().opens(Path::new("A.PDF")));
    std::fs::remove_dir_all(folder).unwrap();
}
