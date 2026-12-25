//! Talks to the program in the way the editor does. Another program made the files in `fixtures`: a moving
//! test picture with 25 pictures a second and a tone, for 2 seconds.

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use extension::{Answer, Ask, Process, Video};

struct Player(Process, AtomicU64);

#[derive(Debug)]
struct Shown {
    size: (u32, u32),
    at: u32,
    playing: bool,
    again: Option<u32>,
    pixels: Vec<u8>,
}

impl Player {
    fn new() -> Player {
        let process = Process::start(Path::new(env!("CARGO_BIN_EXE_video-player"))).unwrap();
        Player(process, AtomicU64::new(0))
    }

    fn ask(&self, document: u64, ask: Ask) -> Answer {
        let (sender, answer) = mpsc::channel();
        self.0.ask(document, ask, move |answer| drop(sender.send(answer)));
        answer.recv_timeout(Duration::from_secs(60)).expect("there is always an answer")
    }

    fn open(&self, path: &Path) -> Result<(u64, (u32, u32), Video), String> {
        let document = self.1.fetch_add(1, Ordering::Relaxed);
        match self
            .ask(document, Ask::Open { path: path.into(), password: String::new(), beside: None, top: None })
        {
            Answer::Opened { pages, picture: true, video: Some(video), .. } => {
                Ok((document, (pages[0].width as u32, pages[0].height as u32), video))
            }
            Answer::Failed { reason } => Err(reason),
            answer => panic!("{answer:?}"),
        }
    }

    fn watch(&self, document: u64, size: (u32, u32)) -> Shown {
        self.look(document, size, false)
    }

    fn look(&self, document: u64, (width, height): (u32, u32), again: bool) -> Shown {
        match self.ask(document, Ask::Watch { width, height, again }) {
            Answer::Shown { width, height, at, playing, again, pixels } => {
                Shown { size: (width, height), at, playing, again, pixels }
            }
            answer => panic!("{answer:?}"),
        }
    }

    fn tell(&self, document: u64, ask: Ask) {
        assert_eq!(self.ask(document, ask), Answer::Done);
    }

    /// Goes to a time and waits for its picture.
    fn go(&self, document: u64, to: u32, size: (u32, u32)) -> Shown {
        self.tell(document, Ask::Seek { to });
        let mut last = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let shown = self.watch(document, size);
            let is_ready = shown.again.is_none();
            if !shown.pixels.is_empty() || last.is_none() {
                last = Some(shown);
            }
            if is_ready {
                return last.unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no picture for {to} in document {document}");
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// The picture for 1.2 seconds, before it was made into a video.
fn expected() -> image::RgbImage {
    image::open(fixture("picture30.png")).unwrap().to_rgb8()
}

/// How different two pictures are on average, from 0 to 255.
fn difference(pixels: &[u8], expected: &image::RgbImage) -> f64 {
    assert_eq!(pixels.len(), expected.pixels().len() * 4);
    let pairs = pixels.chunks(4).zip(expected.pixels());
    let sum: u64 =
        pairs.map(|(is, wanted)| (0..3).map(|i| is[2 - i].abs_diff(wanted.0[i]) as u64).sum::<u64>()).sum();
    sum as f64 / expected.pixels().len() as f64 / 3.
}

#[test]
fn every_kind_of_video() {
    let player = Player::new();
    let expected = expected();
    for name in
        ["h264.mp4", "h264.mkv", "pieces.mp4", "silent.mov", "h265.mp4", "vp8.webm", "vp9.webm", "av1.mkv"]
    {
        let (document, size, video) = player.open(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(size, (160, 120), "{name}");
        assert!(video.duration.abs_diff(2000) < 80, "{name}: {video:?}");
        assert_eq!(video.has_sound, name != "silent.mov");
        // It waits at its first picture.
        let first = player.watch(document, size);
        assert!(first.size == size && first.at == 0 && !first.playing && first.again.is_none(), "{name}");
        let start = difference(&first.pixels, &expected);
        // The same picture is not sent twice, but in another size it is.
        assert!(player.watch(document, size).pixels.is_empty());
        assert_eq!(player.look(document, size, true).pixels, first.pixels);
        assert_eq!(player.watch(document, (80, 60)).pixels.len(), 80 * 60 * 4);
        // Forward and back, between two pictures that need none before them.
        for from in [1960, 0] {
            player.go(document, from, size);
            let shown = player.go(document, 1210, size);
            assert_eq!(shown.at, 1210, "{name}");
            let now = difference(&shown.pixels, &expected);
            assert!(now < 9. && now < start / 2., "{name}: {now}, at the start {start}");
        }
        player.0.close(document);
    }
}

#[test]
fn playing_pausing_and_the_end() {
    let player = Player::new();
    for name in ["h264.mp4", "silent.mov"] {
        let (document, size, _) = player.open(&fixture(name)).unwrap();
        player.tell(document, Ask::Volume { percent: 0 });
        player.tell(document, Ask::Play { on: true });
        let start = Instant::now();
        let mut pictures = 0;
        let mut last = 0;
        while last < 1000 {
            let shown = player.watch(document, size);
            assert!(shown.playing && shown.at + 20 >= last, "{} after {last}", shown.at);
            pictures += !shown.pixels.is_empty() as usize;
            last = shown.at;
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(shown.again.unwrap() as u64));
        }
        let took = start.elapsed().as_secs_f64();
        // Pictures wait for the sound, and the speakers of CI computers with macOS may start late.
        let most = if cfg!(target_os = "linux") { 1.8 } else { 4. };
        assert!((0.9..most).contains(&took), "{name}: a second took {took}");
        // All 25 would be best, but a busy computer without real speakers leaves some out.
        assert!((8..=27).contains(&pictures), "{name}: {pictures} pictures");
        player.tell(document, Ask::Play { on: false });
        let stopped = player.watch(document, size);
        std::thread::sleep(Duration::from_millis(200));
        let later = player.watch(document, size);
        assert!(!later.playing && later.at == stopped.at && later.again.is_none(), "{stopped:?} {later:?}");
        // It stops at the end, and starts over from there.
        player.go(document, 1900, size);
        player.tell(document, Ask::Play { on: true });
        while player.watch(document, size).playing {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(player.watch(document, size).at > 1900);
        player.tell(document, Ask::Play { on: true });
        std::thread::sleep(Duration::from_millis(100));
        let again = player.watch(document, size);
        assert!(again.playing && again.at < 1000, "{name}: {}", again.at);
        player.0.close(document);
    }
}

#[test]
fn videos_from_phones_stand_upright() {
    let player = Player::new();
    let (document, size, _) = player.open(&fixture("turned.mp4")).unwrap();
    assert_eq!(size, (120, 160));
    let shown = player.go(document, 1210, size);
    let upright = image::imageops::rotate270(&expected());
    let now = difference(&shown.pixels, &upright);
    assert!(now < 9., "{now}");
}

#[test]
fn files_that_cannot_be_played() {
    let player = Player::new();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = folder.join(format!("{}-damaged", std::process::id()));
    let reason = player.open(&fixture("other.mp4")).unwrap_err();
    assert!(reason.contains("not supported") || reason.contains("no pictures of a kind"), "{reason}");
    for content in
        [&b""[..], b"text", &[0x1a, 0x45, 0xdf, 0xa3, 1, 2, 3], b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom"]
    {
        std::fs::write(&path, content).unwrap();
        assert!(!player.open(&path).unwrap_err().is_empty());
    }
    // Parts that are cut off or changed must not end the program, whatever they show.
    let names = ["h264.mp4", "h264.mkv", "pieces.mp4", "h265.mp4", "vp8.webm", "vp9.webm", "av1.mkv"];
    let mut opened = 0;
    for name in names {
        let whole = std::fs::read(fixture(name)).unwrap();
        let mut files = vec![whole[..whole.len() / 2].to_vec(), whole[..whole.len() * 9 / 10].to_vec()];
        for step in [97, 1009, 5003] {
            let mut changed = whole.clone();
            changed.iter_mut().skip(step).step_by(step).for_each(|byte| *byte ^= 0x55);
            files.push(changed);
        }
        for content in files {
            std::fs::write(&path, content).unwrap();
            let Ok((document, size, _)) = player.open(&path) else { continue };
            opened += 1;
            println!(
                "document {document} is {name}, {} bytes, {size:?}",
                std::fs::metadata(&path).unwrap().len()
            );
            if size.0 <= 4096 && size.1 <= 4096 {
                for to in [1500, 200, 1990] {
                    player.go(document, to, (160, 120));
                }
            }
            player.0.close(document);
        }
    }
    assert!(opened > 3, "{opened}");
    std::fs::remove_file(&path).unwrap();
    assert!(player.open(&fixture("h264.mp4")).is_ok());
}
