//! Drives the editor's real window with a real extension. The tests of each extension include this file,
//! and say which one it is in `EXTENSION`: its id, its program and its manifest.
//! With `SCREENSHOTS=folder`, saves what each step shows. They press Linux shortcuts.
#![allow(dead_code)]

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
pub const TOP: f32 = 68.;

pub struct Test {
    pub cx: HeadlessAppContext,
    pub window: AnyWindowHandle,
    pub workspace: Entity<Workspace>,
    pub folder: PathBuf,
    shots: usize,
    name: &'static str,
}

impl Test {
    /// A window on `a.txt`, with the extension on offer but not added.
    pub fn new(name: &'static str) -> Test {
        Test::start(name, "a.txt", "text\n", false)
    }

    /// The editor as it is after starting it with this file.
    pub fn start(name: &'static str, file: &str, content: &str, is_added: bool) -> Test {
        let (id, program, manifest) = crate::EXTENSION;
        let folder = std::env::temp_dir().join(format!(
            "tintwell-{}-{}-{name}",
            crate::EXTENSION.0,
            std::process::id()
        ));
        let shipped = folder.join("shipped").join(id);
        std::fs::create_dir_all(&shipped).unwrap();
        std::fs::write(folder.join(file), content).unwrap();
        std::fs::copy(program, shipped.join(id)).unwrap();
        std::fs::write(shipped.join("extension.json"), manifest).unwrap();
        let store = Store::new(folder.join("added"), folder.join("shipped"));
        if is_added {
            store.add_shipped(id).unwrap();
        }
        let opened = FileOnDisk::open(&folder.join(file)).unwrap();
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
                    workspace.use_extensions(store, window, cx);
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
    pub fn with(name: &'static str, file: &str, content: &[u8]) -> Test {
        let mut t = Test::new(name);
        t.store().add_shipped(crate::EXTENSION.0).unwrap();
        std::fs::write(t.folder.join(file), content).unwrap();
        t.open(file);
        t
    }

    pub fn store(&self) -> Store {
        Store::new(self.folder.join("added"), self.folder.join("shipped"))
    }

    pub fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    }

    pub fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Test) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(self) {
            let problem = self.view(|v| v.problem());
            assert!(Instant::now() < deadline, "timed out waiting for {what}: {problem:?}");
            std::thread::sleep(Duration::from_millis(10));
            self.cx.advance_clock(Duration::from_millis(10));
            self.draw();
        }
    }

    pub fn open(&mut self, name: &str) {
        let (workspace, path) = (self.workspace.clone(), self.folder.join(name));
        self.cx
            .update_window(self.window, |_, window, cx| {
                workspace.update(cx, |w, cx| w.open_path(&path, window, cx));
            })
            .unwrap();
        self.draw();
    }

    pub fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            let key = Keystroke::parse(key).unwrap();
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
            self.draw();
        }
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let key = Keystroke { key: c.to_string(), key_char: Some(c.to_string()), ..Default::default() };
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
        }
        self.draw();
    }

    pub fn event(&mut self, event: PlatformInput) {
        let _ = self.cx.update_window(self.window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
        self.draw();
    }

    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32), click_count: usize) {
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

    pub fn wheel(&mut self, at: (f32, f32), by: f32, with_control: bool) {
        self.event(PlatformInput::Scroll(ScrollEvent {
            position: point(px(at.0), px(at.1)),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            modifiers: Modifiers { control: with_control, ..Default::default() },
            ..Default::default()
        }));
    }

    /// Clicks the first button in the picture, found by its color.
    pub fn click_button(&mut self) {
        let image = self.screenshot();
        let color = app::theme::button();
        let wanted = [color.r, color.g, color.b].map(|v| (v * 255.).round() as i32);
        let matches = |p: &image::Rgba<u8>| wanted.iter().zip(p.0).all(|(w, p)| (w - p as i32).abs() <= 2);
        let (x, y, _) = image.enumerate_pixels().find(|(_, _, p)| matches(p)).expect("a button");
        let scale = image.width() as f32 / 900.;
        let at = (x as f32 / scale + 6., y as f32 / scale + 6.);
        self.drag(at, at, 1);
    }

    pub fn work<T>(&mut self, look: impl FnOnce(&Workspace, &gpui::App) -> T) -> T {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| look(workspace.read(cx), cx))
    }

    pub fn view<T>(&mut self, look: impl FnOnce(&Viewer) -> T) -> Option<T> {
        self.work(|w, cx| w.viewer().map(|v| look(v.read(cx))))
    }

    pub fn page(&mut self) -> usize {
        self.view(Viewer::page).expect("a viewer") + 1
    }

    pub fn wait_for_pages(&mut self) {
        self.wait("the pages", |t| t.view(|v| v.is_shown() && v.pictures() > 0) == Some(true));
    }

    pub fn process(&mut self) -> u32 {
        self.view(Viewer::process_id).flatten().expect("a process")
    }

    pub fn notices(&mut self) -> Vec<String> {
        self.work(|w, _| w.notices().map(str::to_owned).collect())
    }

    pub fn offered(&mut self) -> Vec<String> {
        self.work(|w, cx| w.picker().expect("a list").read(cx).labels().map(str::to_owned).collect())
    }

    pub fn copied(&mut self) -> String {
        self.keys("ctrl-c");
        self.cx.update(|cx| cx.read_from_clipboard()).and_then(|c| c.text()).unwrap_or_default()
    }

    pub fn screenshot(&mut self) -> image::RgbaImage {
        self.draw();
        let image = self.cx.capture_screenshot(self.window).unwrap();
        if let Some(folder) = std::env::var_os("SCREENSHOTS") {
            self.shots += 1;
            image.save(PathBuf::from(folder).join(format!("{}-{}.png", self.name, self.shots))).unwrap();
        }
        image
    }

    pub fn count(&mut self, matches: impl Fn([u8; 4]) -> bool) -> usize {
        self.screenshot().pixels().filter(|p| matches(p.0)).count()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub fn is_running(process: u32) -> bool {
    Path::new(&format!("/proc/{process}")).exists()
}
