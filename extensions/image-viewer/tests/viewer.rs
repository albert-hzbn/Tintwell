//! Talks to the program in the way the editor does. Other programs made the files in `fixtures`.

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use extension::{Answer, Ask, Process};

struct Viewer(Process, AtomicU64);

/// What the viewer says about a file: its size and the times of its frames.
type Opened = (u64, (u32, u32), Vec<u32>);

impl Viewer {
    fn new() -> Viewer {
        let process = Process::start(Path::new(env!("CARGO_BIN_EXE_image-viewer"))).unwrap();
        Viewer(process, AtomicU64::new(0))
    }

    fn ask(&self, document: u64, ask: Ask) -> Answer {
        let (sender, answer) = mpsc::channel();
        self.0.ask(document, ask, move |answer| drop(sender.send(answer)));
        answer.recv_timeout(Duration::from_secs(60)).expect("there is always an answer")
    }

    fn open(&self, path: &Path) -> Result<Opened, String> {
        let document = self.1.fetch_add(1, Ordering::Relaxed);
        match self
            .ask(document, Ask::Open { path: path.into(), password: String::new(), beside: None, top: None })
        {
            Answer::Opened { pages, picture: true, frames, video: None, .. } => {
                Ok((document, (pages[0].width as u32, pages[0].height as u32), frames))
            }
            Answer::Failed { reason } => Err(reason),
            answer => panic!("{answer:?}"),
        }
    }

    fn draw(&self, document: u64, page: usize, size: (u32, u32)) -> Picture {
        match self.ask(document, Ask::Draw { page, width: size.0, height: size.1 }) {
            Answer::Drawn { width, height, pixels } if (width, height) == size => Picture(width, pixels),
            answer => panic!("{answer:?}"),
        }
    }
}

struct Picture(u32, Vec<u8>);

impl Picture {
    /// Red, green and blue.
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let pixel = &self.1[((y * self.0 + x) * 4) as usize..][..4];
        assert_eq!(pixel[3], 255);
        [pixel[2], pixel[1], pixel[0]]
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn file(name: &str, content: &[u8]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = folder.join(format!("{}-{name}", std::process::id()));
    std::fs::write(&path, content).unwrap();
    path
}

fn is_near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 12)
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255; 3];

#[test]
fn every_kind_shows_the_right_picture() {
    let viewer = Viewer::new();
    let kinds = ["avif", "bmp", "gif", "heic", "jpg", "jxl", "png", "qoi", "tga", "tif", "webp"];
    let mut files: Vec<_> = kinds.iter().map(|kind| fixture(&format!("a.{kind}"))).collect();
    let quarters =
        |x: usize, y: usize| [[255u8, 0, 0], [0, 255, 0], [0, 0, 255], [255; 3]][x / 60 + y / 40 * 2];
    let mut plain = b"P6 120 80 255\n".to_vec();
    (0..80).for_each(|y| (0..120).for_each(|x| plain.extend(quarters(x, y))));
    files.push(file("a.ppm", &plain));
    files.push(file("drawing.svg", drawing("").as_bytes()));
    // The name may be wrong.
    files.push(file("really-png.jpg", &std::fs::read(fixture("a.png")).unwrap()));
    files.push(fixture("cmyk.jpg"));
    for path in files {
        let (id, size, frames) = viewer.open(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        assert_eq!((size, frames.len()), ((120, 80), 0), "{path:?}");
        for (width, height) in [(120, 80), (60, 40), (150, 100), (960, 640)] {
            let picture = viewer.draw(id, 0, (width, height));
            for (x, y, color) in [(1, 1, RED), (3, 1, GREEN), (1, 3, BLUE), (3, 3, WHITE)] {
                let found = picture.at(width * x / 4, height * y / 4);
                assert!(is_near(found, color), "{path:?} at {width}: {found:?} instead of {color:?}");
            }
        }
    }
}

fn drawing(more: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><path d="M0 0h60v40H0z" fill="red"/>
        <path d="M60 0h60v40H60z" fill="#0f0"/><path d="M0 40h60v40H0z" fill="#00f"/>
        <path d="M60 40h60v40H60z" fill="#fff"/>{more}</svg>"##
    )
}

#[test]
fn special_pictures() {
    let viewer = Viewer::new();
    for name in ["a.ico", "a.cur"] {
        let (id, size, _) = viewer.open(&fixture(name)).unwrap();
        assert_eq!(size, (64, 64), "the largest one counts");
        assert_eq!(viewer.draw(id, 0, size).at(5, 5), RED);
    }
    // Squares show through what is transparent.
    for name in ["alpha.png", "alpha.webp", "alpha.avif", "alpha.jxl"] {
        let (id, size, _) = viewer.open(&fixture(name)).unwrap();
        let picture = viewer.draw(id, 0, size);
        assert_eq!((picture.at(20, 20), picture.at(28, 20)), (WHITE, [216; 3]), "{name}");
        assert!(is_near(picture.at(90, 20), GREEN), "{name}");
    }
    let (id, size, _) = viewer.open(&fixture("turned.jpg")).unwrap();
    assert_eq!(size, (80, 120), "the camera was held upright");
    let picture = viewer.draw(id, 0, size);
    assert!(is_near(picture.at(20, 30), BLUE) && is_near(picture.at(60, 30), RED));

    let (id, size, _) = viewer.open(&fixture("deep.png")).unwrap();
    assert_eq!(viewer.draw(id, 0, size).at(5, 5), [156; 3], "16 bits");
    let (id, size, _) = viewer.open(&fixture("gray.jxl")).unwrap();
    assert!(is_near(viewer.draw(id, 0, size).at(20, 20), WHITE));

    // Enlarged pixels stay sharp.
    let (id, _, _) = viewer.open(&fixture("a.png")).unwrap();
    let large = viewer.draw(id, 0, (1200, 800));
    assert_eq!((large.at(599, 9), large.at(600, 9)), (RED, GREEN));
}

#[test]
fn drawings() {
    let viewer = Viewer::new();
    // A drawing cannot show other files, even if it knows where they are.
    let other = format!(r#"<image href="{}" width="120" height="80"/>"#, fixture("alpha.png").display());
    let text = r#"<text x="5" y="70" font-size="40">Hello</text>"#;
    let (id, _, _) = viewer.open(&file("other.svg", drawing(&other).as_bytes())).unwrap();
    let picture = viewer.draw(id, 0, (120, 80));
    assert_eq!((picture.at(90, 60), picture.at(20, 20)), (WHITE, RED));
    let (id, _, _) = viewer.open(&file("text.svg", drawing(text).as_bytes())).unwrap();
    // Drawn anew in every size, so that edges are sharp.
    let picture = viewer.draw(id, 0, (1200, 800));
    assert_eq!((picture.at(599, 9), picture.at(600, 9)), (RED, GREEN));
    let is_black = |(x, y)| picture.at(x, y) == [0; 3];
    let black = (400..800).flat_map(|y| (0..600).map(move |x| (x, y))).filter(|at| is_black(*at)).count();
    // Without any fonts, there is nothing to see.
    assert!(black > 5000 || !Path::new("/usr/share/fonts").exists(), "no text: {black}");
}

#[test]
fn moving_pictures() {
    let viewer = Viewer::new();
    for name in ["moving.gif", "moving.png", "moving.webp"] {
        let (id, size, stays) = viewer.open(&fixture(name)).unwrap();
        assert_eq!((size, stays.as_slice()), ((50, 40), &[100, 200, 300][..]), "{name}");
        for (frame, color) in [(0, RED), (1, GREEN), (2, BLUE), (0, RED), (2, BLUE), (1, GREEN)] {
            assert_eq!(viewer.draw(id, frame, size).at(25, 20), color, "{name}, frame {frame}");
        }
        let beyond = viewer.ask(id, Ask::Draw { page: 3, width: 50, height: 40 });
        assert_eq!(beyond, Answer::failed("there is no such page"));
    }
}

#[test]
fn damaged_files() {
    let viewer = Viewer::new();
    let refused = |name: &str, content: &[u8]| viewer.open(&file(name, content)).unwrap_err();
    assert_eq!(refused("empty.png", b""), "the file is empty");
    assert!(refused("text.png", b"just a text").contains("not an image"));
    assert!(viewer.open(Path::new("/no/such.png")).unwrap_err().contains("No such file"));
    // 60,000 pixels in both directions would take 14 GB.
    let mut huge = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
    huge.extend([60_000i32.to_le_bytes(); 2].concat());
    huge.extend(b"\x01\0\x18\0");
    huge.extend([0; 24]);
    assert!(refused("huge.bmp", &huge).contains("too many"));

    // Whatever is in a file, there is an answer, and the program goes on.
    let (mut random, mut shown, start) = (7u32, 0, Instant::now());
    let mut next = move || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) as usize
    };
    let mut names: Vec<_> = std::fs::read_dir(fixture("")).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    for path in names {
        let whole = std::fs::read(&path).unwrap();
        for round in 0..24 {
            let mut content = whole.clone();
            if round % 3 == 0 {
                content.truncate(next() % whole.len());
            } else {
                (0..1 + round / 4).for_each(|_| content[next() % whole.len()] = next() as u8);
            }
            let name = format!("damaged-{}", path.file_name().unwrap().display());
            if let Ok((id, _, frames)) = viewer.open(&file(&name, &content)) {
                shown += 1;
                let page = frames.len().saturating_sub(1);
                viewer.ask(id, Ask::Draw { page, width: 60, height: 40 });
                viewer.0.close(id);
            }
        }
    }
    println!("{shown} damaged files were shown, {:?}", start.elapsed());
    assert!(!viewer.0.has_ended() && viewer.open(&fixture("a.png")).is_ok());
}

/// Times real files: `IMAGES=folder cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "needs files"]
fn real_files() {
    let mut paths: Vec<_> = std::fs::read_dir(std::env::var("IMAGES").unwrap()).unwrap().collect();
    paths.sort_by_key(|e| e.as_ref().unwrap().path());
    for path in paths {
        let (path, viewer, start) = (path.unwrap().path(), Viewer::new(), Instant::now());
        let opened = viewer.open(&path);
        let opening = start.elapsed();
        let Ok((id, (width, height), frames)) = opened else {
            println!("{path:?}: {opened:?}");
            continue;
        };
        let start = Instant::now();
        viewer.draw(id, 0, (900, (900 * height / width).max(1)));
        println!(
            "{path:?}: {width} × {height}, {} frames, {opening:?} + {:?}",
            frames.len(),
            start.elapsed()
        );
    }
}
