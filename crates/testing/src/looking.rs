//! What the window shows.

use std::path::PathBuf;

use app::workspace::Workspace;

use crate::Test;

impl Test {
    /// Looks at anything in the window.
    pub fn work<T>(&mut self, look: impl FnOnce(&Workspace, &gpui::App) -> T) -> T {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| look(workspace.read(cx), cx))
    }

    pub fn notices(&mut self) -> Vec<String> {
        self.work(|w, _| w.notices().map(str::to_owned).collect())
    }

    /// The titles of the tabs, with `•` behind those that are not saved.
    pub fn titles(&mut self) -> Vec<String> {
        self.work(|w, _| w.titles())
    }

    /// The text of the active tab.
    pub fn text(&mut self) -> String {
        self.work(|w, cx| w.editor().read(cx).editor().buffer().text())
    }

    pub fn selected(&mut self) -> String {
        self.work(|w, cx| {
            let editor = w.editor().read(cx).editor();
            editor.buffer().text()[editor.newest().range()].to_owned()
        })
    }

    /// The line and column of the cursor, from 0.
    pub fn position(&mut self) -> (u32, u32) {
        let position = self.work(|w, cx| w.editor().read(cx).editor().position());
        (position.line as u32, position.column as u32)
    }

    pub fn first_line(&mut self) -> usize {
        self.work(|w, cx| w.editor().read(cx).first_visible_line())
    }

    /// The open menu, and the entry that is chosen in it.
    pub fn menu(&mut self) -> Option<(&'static str, Option<&'static str>)> {
        self.work(|w, _| w.open_menu())
    }

    /// What the open list offers.
    pub fn offered(&mut self) -> Vec<String> {
        self.work(|w, cx| w.picker().expect("a list").read(cx).labels().map(str::to_owned).collect())
    }

    /// Whether a list is open and filled.
    pub fn browsing(&mut self) -> bool {
        self.work(|w, cx| w.picker().is_some_and(|p| p.read(cx).labels().next().is_some()))
    }

    /// What the file tree shows, if it is open, with two spaces for each level.
    pub fn tree(&mut self) -> Vec<String> {
        self.work(|w, cx| w.file_tree().map_or(vec![], |t| t.read(cx).lines()))
    }

    /// What is on the screen of the terminal.
    pub fn screen(&mut self) -> String {
        self.work(|w, cx| w.terminal().map_or(String::new(), |t| t.read(cx).screen_text()))
    }

    pub fn terminals(&mut self) -> usize {
        self.work(|w, _| w.terminal_count())
    }

    pub fn clipboard(&mut self) -> String {
        self.cx.update(|cx| cx.read_from_clipboard()).and_then(|c| c.text()).unwrap_or_default()
    }

    /// Puts a text on the clipboard, as another program would.
    pub fn set_clipboard(&mut self, text: &str) {
        self.cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned())));
    }

    /// Copies, and returns the clipboard.
    pub fn copied(&mut self) -> String {
        self.keys("ctrl-c");
        self.clipboard()
    }

    /// A picture of the window, twice as large as its pixels.
    pub fn screenshot(&mut self) -> image::RgbaImage {
        self.draw();
        let image = self.cx.capture_screenshot(self.window).unwrap();
        if let Some(folder) = std::env::var_os("SCREENSHOTS") {
            self.shots += 1;
            image.save(PathBuf::from(folder).join(format!("{}-{}.png", self.name, self.shots))).unwrap();
        }
        image
    }

    /// How many pixels of a picture are like this.
    pub fn count(&mut self, matches: impl Fn([u8; 4]) -> bool) -> usize {
        self.screenshot().pixels().filter(|p| matches(p.0)).count()
    }
}
