//! Drives the editor's real window with the real extension, from adding it to removing it.
//! With `SCREENSHOTS=folder`, saves what each step shows. They press Linux shortcuts.
#![cfg(target_os = "linux")]

mod common;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use app::{file::FileOnDisk, viewer::Viewer, workspace::Workspace};
use extension::Store;
use gpui::{
    AnyWindowHandle, AppContext, Entity, HeadlessAppContext, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, point, px, size,
};

/// The height of the menu bar and the tabs.
const TOP: f32 = 56.;

struct Test {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    workspace: Entity<Workspace>,
    folder: PathBuf,
    shots: usize,
    name: &'static str,
}

impl Test {
    /// A window on `a.txt`, with the extension on offer but not added.
    fn new(name: &'static str) -> Test {
        let folder = std::env::temp_dir().join(format!("texteditor-pdf-{}-{name}", std::process::id()));
        let shipped = folder.join("shipped/pdf-reader");
        std::fs::create_dir_all(&shipped).unwrap();
        std::fs::write(folder.join("a.txt"), "text\n").unwrap();
        let program = Path::new(env!("CARGO_BIN_EXE_pdf-reader"));
        std::fs::copy(program, shipped.join("pdf-reader")).unwrap();
        std::fs::write(shipped.join("extension.json"), include_str!("../extension.json")).unwrap();
        let store = Store::new(folder.join("added"), folder.join("shipped"));
        let opened = FileOnDisk::open(&folder.join("a.txt")).unwrap();
        let root = folder.clone();

        let fonts = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new(app::theme::FONT));
        let mut cx =
            HeadlessAppContext::with_platform(fonts, Arc::new(()), gpui_platform::current_headless_renderer);
        cx.update(app::bind_keys);
        cx.allow_parking();
        let window = cx
            .open_window(size(px(900.), px(700.)), |window, cx| {
                cx.new(|cx| {
                    let mut workspace = Workspace::new(Some(opened), root, window, cx);
                    workspace.use_extensions(store, cx);
                    workspace
                })
            })
            .unwrap();
        let workspace = cx.update(|cx| window.entity(cx).unwrap());
        let mut test = Test { cx, window: window.into(), workspace, folder, shots: 0, name };
        test.draw();
        test
    }

    /// The same, with the extension added and this file open.
    fn with(name: &'static str, pdf: &[u8]) -> Test {
        let mut t = Test::new(name);
        t.store().add_shipped("pdf-reader").unwrap();
        std::fs::write(t.folder.join("file.pdf"), pdf).unwrap();
        t.open("file.pdf");
        t
    }

    fn store(&self) -> Store {
        Store::new(self.folder.join("added"), self.folder.join("shipped"))
    }

    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    }

    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Test) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(self) {
            let problem = self.view(|v| v.problem());
            assert!(Instant::now() < deadline, "timed out waiting for {what}: {problem:?}");
            std::thread::sleep(Duration::from_millis(10));
            self.cx.advance_clock(Duration::from_millis(10));
            self.draw();
        }
    }

    fn open(&mut self, name: &str) {
        let (workspace, path) = (self.workspace.clone(), self.folder.join(name));
        self.cx
            .update_window(self.window, |_, window, cx| {
                workspace.update(cx, |w, cx| w.open_path(&path, window, cx));
            })
            .unwrap();
        self.draw();
    }

    fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            let key = Keystroke::parse(key).unwrap();
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
            self.draw();
        }
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let key = Keystroke { key: c.to_string(), key_char: Some(c.to_string()), ..Default::default() };
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
        }
        self.draw();
    }

    fn event(&mut self, event: PlatformInput) {
        let _ = self.cx.update_window(self.window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
        self.draw();
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32), click_count: usize) {
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        let position = point(px(from.0), px(from.1));
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        }));
        let position = point(px(to.0), px(to.1));
        self.event(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(button),
            modifiers,
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
    }

    /// Clicks the first button in the picture, found by its color.
    fn click_button(&mut self) {
        let image = self.screenshot();
        let color = app::theme::button();
        let wanted = [color.r, color.g, color.b].map(|v| (v * 255.).round() as i32);
        let matches = |p: &image::Rgba<u8>| wanted.iter().zip(p.0).all(|(w, p)| (w - p as i32).abs() <= 2);
        let (x, y, _) = image.enumerate_pixels().find(|(_, _, p)| matches(p)).expect("a button");
        let scale = image.width() as f32 / 900.;
        let at = (x as f32 / scale + 6., y as f32 / scale + 6.);
        self.drag(at, at, 1);
    }

    fn work<T>(&mut self, look: impl FnOnce(&Workspace, &gpui::App) -> T) -> T {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| look(workspace.read(cx), cx))
    }

    fn view<T>(&mut self, look: impl FnOnce(&Viewer) -> T) -> Option<T> {
        self.work(|w, cx| w.viewer().map(|v| look(v.read(cx))))
    }

    fn page(&mut self) -> usize {
        self.view(Viewer::page).expect("a viewer") + 1
    }

    fn wait_for_pages(&mut self) {
        self.wait("the pages", |t| t.view(|v| v.is_shown() && v.pictures() > 0) == Some(true));
    }

    fn process(&mut self) -> u32 {
        self.view(Viewer::process_id).flatten().expect("a process")
    }

    fn notices(&mut self) -> Vec<String> {
        self.work(|w, _| w.notices().map(str::to_owned).collect())
    }

    fn offered(&mut self) -> Vec<String> {
        self.work(|w, cx| w.picker().expect("a list").read(cx).labels().map(str::to_owned).collect())
    }

    fn copied(&mut self) -> String {
        self.keys("ctrl-c");
        self.cx.update(|cx| cx.read_from_clipboard()).and_then(|c| c.text()).unwrap_or_default()
    }

    fn screenshot(&mut self) -> image::RgbaImage {
        self.draw();
        let image = self.cx.capture_screenshot(self.window).unwrap();
        if let Some(folder) = std::env::var_os("SCREENSHOTS") {
            self.shots += 1;
            image.save(PathBuf::from(folder).join(format!("{}-{}.png", self.name, self.shots))).unwrap();
        }
        image
    }

    fn count(&mut self, matches: impl Fn([u8; 4]) -> bool) -> usize {
        self.screenshot().pixels().filter(|p| matches(p.0)).count()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn is_running(process: u32) -> bool {
    Path::new(&format!("/proc/{process}")).exists()
}

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 240 && p[1] < 20 && p[2] < 20
}

fn is_yellow(p: [u8; 4]) -> bool {
    p[0] > 240 && p[1] > 200 && p[2] < 190
}

#[test]
fn adding_using_and_removing_it() {
    let mut t = Test::new("life");
    std::fs::write(t.folder.join("file.pdf"), common::pdf(&[&["Hello"]])).unwrap();
    t.open("file.pdf");
    assert_eq!(t.notices(), ["file.pdf opens with the extension PDF Reader"]);
    assert!(t.view(|_| ()).is_none());
    // One click adds the extension and opens the file.
    t.click_button();
    t.wait("the file", |t| t.view(|_| ()).is_some());
    t.wait_for_pages();
    assert!(t.count(is_red) > 1000, "the page is not on screen");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "file.pdf"]);
    let process = t.process();
    assert!(is_running(process));

    // Removing it takes a second step. The tab stays and says what is missing.
    t.keys("ctrl-shift-x");
    assert!(t.offered()[0].starts_with("PDF Reader"), "{:?}", t.offered());
    t.screenshot();
    t.keys("enter");
    assert_eq!(t.offered(), ["Remove PDF Reader", "Keep it as it is"]);
    t.keys("enter");
    assert!(!is_running(process));
    assert_eq!(t.view(|v| v.problem()).unwrap().unwrap(), "PDF Reader is needed to show this file.");
    assert!(!t.store().get("pdf-reader").unwrap().is_usable());

    // And back again, from the list.
    t.keys("ctrl-shift-x enter");
    t.wait_for_pages();
    let process = t.process();
    // Without a tab that needs it, it does not run.
    t.keys("ctrl-w");
    assert!(!is_running(process));
    t.keys("ctrl-shift-t");
    t.wait_for_pages();
    assert_ne!(t.process(), process);
}

#[test]
fn moving_through_a_long_file() {
    let pages = vec![&["Page"][..]; 300];
    let mut t = Test::with("long", &common::pdf(&pages));
    t.wait_for_pages();
    assert_eq!((t.page(), t.view(Viewer::page_count)), (1, Some(300)));
    t.keys("end");
    assert_eq!(t.page(), 300);
    t.keys("home pagedown pagedown");
    assert!(t.page() > 1);
    t.keys("ctrl-g 1 5 0 enter");
    assert_eq!(t.page(), 150);
    t.wait("its picture", |t| t.count(is_red) > 1000);
    for _ in 0..20 {
        t.event(PlatformInput::Scroll(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Lines(point(0., -30.)),
            ..Default::default()
        }));
    }
    assert!(t.page() > 160, "{}", t.page());
    t.keys("ctrl-= ctrl-= ctrl-= ctrl-0 ctrl-- ctrl--");
    t.wait("the pictures", |t| t.count(is_red) > 1000);
    assert!(t.view(Viewer::pictures).unwrap() <= 6, "only pages near the view are kept");
    // Another tab needs the memory more.
    t.keys("ctrl-pagedown");
    assert!(t.view(|_| ()).is_none());
    t.keys("ctrl-pagedown");
    assert_eq!(t.view(|v| v.problem()), Some(None));
}

#[test]
fn finding_and_copying_text() {
    let mut t =
        Test::with("text", &common::pdf(&[&["Hello wide world", "world"], &["Nothing"], &["A world more"]]));
    t.wait_for_pages();
    // The page fits its largest size, 5/3 pixels per point, in the middle of the window.
    let left = (900. - 400. * 5. / 3.) / 2.;
    let at = |x: f32, y: f32| (left + x * 5. / 3., TOP + (12. + y) * 5. / 3.);
    t.drag(at(75., 36.), at(75., 36.), 2);
    t.wait("the text", |t| t.view(Viewer::is_reading_text) == Some(false));
    assert_eq!(t.copied(), "Hello");
    t.drag(at(20., 36.), at(142., 36.), 1);
    assert_eq!(t.copied(), "Hello wide");
    t.screenshot();
    t.keys("ctrl-a");
    assert_eq!(t.copied(), "Hello wide world\nworld\nNothing\nA world more");

    t.keys("escape ctrl-f");
    t.type_text("world");
    assert_eq!(t.work(|w, _| w.match_count()), 3);
    assert!(t.count(is_yellow) > 300, "the match is not marked");
    t.keys("enter enter");
    assert_eq!(t.page(), 3);
    t.keys("enter");
    assert_eq!(t.page(), 1);
    t.keys("escape");
    assert_eq!(t.copied(), "world");
}

#[test]
fn nothing_changes_the_file() {
    let content = common::pdf(&[&["Hello world"]]);
    let mut t = Test::with("read-only", &content);
    t.wait_for_pages();
    t.keys("ctrl-a");
    t.wait("the text", |t| t.view(Viewer::is_reading_text) == Some(false));
    // Typing, deleting, line commands, comments, replacing, saving and pasting.
    t.keys(
        "x backspace ctrl-v ctrl-shift-k ctrl-/ ctrl-] ctrl-h w o r l d ctrl-alt-enter escape ctrl-z ctrl-s",
    );
    t.keys("ctrl-shift-s ctrl-k s ctrl-i");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "file.pdf"]);
    assert_eq!(std::fs::read(t.folder.join("file.pdf")).unwrap(), content);
    t.keys("ctrl-a");
    assert_eq!(t.copied(), "Hello world");

    // A new version from another program shows with Revert.
    std::fs::write(t.folder.join("file.pdf"), common::pdf(&[&["New"], &["Two"]])).unwrap();
    t.keys("ctrl-k u");
    t.wait("the new version", |t| t.view(Viewer::page_count) == Some(2));
}

#[test]
fn a_password_and_a_crash() {
    let mut t = Test::with("password", include_bytes!("fixtures/locked.pdf"));
    t.wait("the question", |t| t.view(|v| v.problem()).flatten().is_some());
    assert_eq!(t.view(|v| v.problem()).unwrap().unwrap(), "This file needs a password.");
    t.type_text("wrong");
    t.keys("enter");
    t.wait("the answer", |t| t.view(|v| v.problem()).flatten().is_some_and(|p| p.contains("not the")));
    t.screenshot();
    t.keys("ctrl-a");
    t.type_text("secret");
    t.keys("enter");
    t.wait_for_pages();

    // The editor goes on without it, and starts it again on request.
    let process = t.process();
    std::process::Command::new("kill").args(["-9", &process.to_string()]).status().unwrap();
    t.keys("ctrl-= ctrl-=");
    t.wait("the message", |t| t.view(|v| v.problem()).flatten().is_some_and(|p| p.contains("stopped")));
    t.click_button();
    t.wait_for_pages();
    assert_ne!(t.process(), process);
}

#[test]
fn a_file_that_is_no_pdf() {
    let mut t = Test::with("broken", b"hello");
    t.wait("the reason", |t| t.view(|v| v.problem()).flatten().is_some());
    let problem = t.view(|v| v.problem()).unwrap().unwrap();
    assert!(problem.contains("not a PDF file"), "{problem}");
    t.screenshot();
    t.keys("ctrl-w");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt"]);
}

/// Files on a host are copied here to be shown, and the copy goes away with the tab.
#[test]
fn a_file_on_a_host() {
    let mut t = Test::with("host", &common::pdf(&[&["From afar"]]));
    t.wait_for_pages();
    t.keys("ctrl-w");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/app/tests/fixtures/ssh");
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.use_ssh(fixture, "/dev/null".into())));
    t.keys("ctrl-alt-o");
    t.type_text("box");
    t.keys("enter");
    t.wait("the host's files", |t| t.work(|w, _| w.picker().is_some()));
    let path = t.folder.join("file.pdf").canonicalize().unwrap();
    t.type_text(path.to_str().unwrap());
    t.keys("enter");
    t.wait("the file", |t| t.view(|_| ()).is_some());
    t.wait_for_pages();
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "file.pdf"]);
    t.keys("ctrl-w");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt"]);
}

/// Shows any file: `PDF=path SCREENSHOTS=folder cargo test ... -- --ignored --nocapture`.
#[test]
#[ignore = "needs a file"]
fn a_real_file() {
    let content = std::fs::read(std::env::var("PDF").unwrap()).unwrap();
    let start = Instant::now();
    let mut t = Test::with("real", &content);
    t.wait_for_pages();
    println!("first page after {:?}", start.elapsed());
    t.keys("pagedown pagedown pagedown");
    t.screenshot();
    let start = Instant::now();
    t.keys("ctrl-f t h e");
    t.wait("the text", |t| t.view(Viewer::is_reading_text) == Some(false));
    let count = t.work(|w, _| w.match_count());
    println!("text of {:?} pages after {:?}, {count} matches", t.view(Viewer::page_count), start.elapsed());
    t.screenshot();
    t.keys("end");
    t.wait("the last page", |t| t.view(Viewer::pictures).unwrap() > 0);
    t.screenshot();
}
