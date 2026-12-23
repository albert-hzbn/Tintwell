//! Tests of extensions, with their real programs.

use std::path::Path;

use app::viewer::Viewer;
use extension::Store;

use crate::Test;

/// What a test has to know about its extension.
///
/// ```ignore
/// const EXTENSION: Extension = Extension {
///     id: "pdf-reader",
///     program: env!("CARGO_BIN_EXE_pdf-reader"),
///     manifest: include_str!("../extension.json"),
/// };
/// ```
pub struct Extension {
    pub id: &'static str,
    pub program: &'static str,
    pub manifest: &'static str,
}

impl Extension {
    /// A window on `a.txt`, with the extension on offer but not added.
    pub fn offered(&self, name: &str) -> Test {
        self.start(name, "a.txt", b"text\n", false)
    }

    /// A window on `a.txt`, with the extension added.
    pub fn added(&self, name: &str) -> Test {
        self.start(name, "a.txt", b"text\n", true)
    }

    /// The same, and this file open in a second tab.
    pub fn with(&self, name: &str, file: &str, content: &[u8]) -> Test {
        let mut t = self.added(name);
        std::fs::write(t.folder.join(file), content).unwrap();
        t.open(file);
        t
    }

    /// The editor as it is after starting it with this file.
    pub fn start(&self, name: &str, file: &str, content: &[u8], is_added: bool) -> Test {
        let store = |folder: &Path| {
            let shipped = folder.join("shipped").join(self.id);
            std::fs::create_dir_all(&shipped).unwrap();
            std::fs::copy(self.program, shipped.join(self.id)).unwrap();
            std::fs::write(shipped.join("extension.json"), self.manifest).unwrap();
            let store = store(folder);
            if is_added {
                store.add_shipped(self.id).unwrap();
            }
            store
        };
        Test::open_window(name, file, content, 700., Some(&store))
    }
}

fn store(folder: &Path) -> Store {
    Store::new(folder.join("added"), folder.join("shipped"))
}

impl Test {
    pub fn store(&self) -> Store {
        store(&self.folder)
    }

    /// Looks at what the extension shows in the active tab.
    pub fn view<T>(&mut self, look: impl FnOnce(&Viewer) -> T) -> Option<T> {
        self.work(|w, cx| w.viewer().map(|v| look(v.read(cx))))
    }

    /// The page that is shown, from 1.
    pub fn page(&mut self) -> usize {
        self.view(Viewer::page).expect("a viewer") + 1
    }

    pub fn wait_for_pages(&mut self) {
        self.wait("the pages", |t| t.view(|v| v.is_shown() && v.pictures() > 0) == Some(true));
    }

    pub fn process(&mut self) -> u32 {
        self.view(Viewer::process_id).flatten().expect("a process")
    }
}

pub fn is_running(process: u32) -> bool {
    Path::new(&format!("/proc/{process}")).exists()
}
