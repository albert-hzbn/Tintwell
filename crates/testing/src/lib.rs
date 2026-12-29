//! Drives the editor's real window without a display: real key bindings, fonts and rendering, and for
//! extensions the real program.
//!
//! ```ignore
//! let mut t = Test::new("name", "a.txt", "text\n");
//! t.keys("x ctrl-s");
//! assert_eq!(t.on_disk("a.txt"), "xtext\n");
//! ```
//!
//! With `SCREENSHOTS=folder`, every `t.screenshot()` is saved there as `NAME-1.png` and so on, to be looked
//! at. The keys are those of Linux.

mod extensions;
mod input;
mod looking;
mod model;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use app::{file::FileOnDisk, workspace::Workspace};
use extension::Store;
use gpui::{AnyWindowHandle, AppContext, Context, Entity, HeadlessAppContext, Window, px, size};

pub use extensions::{Extension, is_running};
pub use model::model_server;

/// The height of the menu bar and the tabs.
pub const TOP: f32 = 68.;
/// The height above a text, which has the path of its file over it.
pub const TEXT: f32 = TOP + 26.;
pub const WIDTH: f32 = 900.;

/// Longer than anything takes on a busy computer. Tests end as soon as what they wait for is there.
const PATIENCE: Duration = Duration::from_secs(60);

/// A window on a folder of its own, which goes away with it.
pub struct Test {
    pub cx: HeadlessAppContext,
    pub window: AnyWindowHandle,
    pub workspace: Entity<Workspace>,
    pub folder: PathBuf,
    /// What its pictures are called.
    pub name: String,
    shots: usize,
}

impl Test {
    /// The editor on one text file, without extensions.
    pub fn new(name: &str, file: &str, content: &str) -> Test {
        Test::open_window(name, file, content.as_bytes(), 500., None)
    }

    /// `store` makes the extensions, given the folder.
    fn open_window(
        name: &str,
        file: &str,
        content: &[u8],
        height: f32,
        store: Option<&dyn Fn(&Path) -> Store>,
    ) -> Test {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("tintwell-test-{}-{number}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file), content).unwrap();
        let store = store.map(|store| store(&folder));
        let opened = FileOnDisk::open(&folder.join(file)).unwrap();
        let root = folder.clone();

        let fonts = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new(app::theme::FONT));
        let mut cx =
            HeadlessAppContext::with_platform(fonts, Arc::new(()), gpui_platform::current_headless_renderer);
        cx.update(app::bind_keys);
        // Shells, hosts and extensions answer from other threads.
        cx.allow_parking();
        let window = cx
            .open_window(size(px(WIDTH), px(height)), |window, cx| {
                cx.new(|cx| {
                    let mut workspace = Workspace::new(Some(opened), root, window, cx);
                    if let Some(store) = store {
                        workspace.use_extensions(store, window, cx);
                    }
                    workspace
                })
            })
            .unwrap();
        let workspace = cx.update(|cx| window.entity(cx).unwrap());
        let mut test = Test { cx, window: window.into(), workspace, folder, shots: 0, name: name.to_owned() };
        test.draw();
        test
    }

    /// Lets everything finish that does not wait for something outside, and draws the window.
    pub fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    }

    /// Waits for something outside, such as a program or a host.
    pub fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Test) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            if Instant::now() > deadline {
                let (problem, notices) = (self.view(|v| v.problem()).flatten(), self.notices());
                panic!("timed out waiting for {what}. Problem: {problem:?}, notices: {notices:?}");
            }
            std::thread::sleep(Duration::from_millis(10));
            // Timers in tests do not follow the real clock.
            self.cx.advance_clock(Duration::from_millis(10));
            self.draw();
        }
    }

    /// Changes something that no key does.
    pub fn change<T>(
        &mut self,
        change: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> T,
    ) -> T {
        let workspace = self.workspace.clone();
        self.cx
            .update_window(self.window, |_, window, cx| workspace.update(cx, |w, cx| change(w, window, cx)))
            .unwrap()
    }

    /// Opens a file of the test's folder.
    pub fn open(&mut self, name: &str) {
        let path = self.folder.join(name);
        self.change(|w, window, cx| w.open_path(&path, window, cx));
        self.draw();
    }

    pub fn on_disk(&self, file: &str) -> String {
        std::fs::read_to_string(self.folder.join(file)).unwrap()
    }

    /// Uses a plain shell, whatever the account running the tests has.
    pub fn use_plain_shell(&mut self) {
        let shell = ["/usr/bin/env", "PS1=$ ", "/bin/sh"].map(String::from).to_vec();
        self.change(|w, _, _| w.set_shell(Some(shell)));
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
