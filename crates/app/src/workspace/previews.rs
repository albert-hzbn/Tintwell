//! Which extensions can show the active text in another way, and showing it with one of them.

use std::path::{Path, PathBuf};

use gpui::{Context, Window};

use crate::{
    commands::OpenPreview,
    problem::Severity,
    workspace::{NoticeAction, Place, Workspace, name},
};

/// What the button says for each extension that can show the active text, and its id. The best one is first.
type Offers = Vec<(String, String)>;

impl Workspace {
    /// The path of the active text, here or on a host.
    fn path_of_text(&self) -> Option<PathBuf> {
        match self.active_place() {
            Place::Local(file) => Some(file.path.clone()),
            Place::Remote(file) => Some(file.path.clone().into()),
            Place::New | Place::Viewed(_) | Place::Changes(_) => None,
        }
    }

    /// How the active text begins, which is enough to know what it is for.
    fn start_of_text(&self, cx: &gpui::App) -> String {
        const BYTES: usize = 1 << 13;
        let mut start = String::new();
        for chunk in self.editor().read(cx).editor().buffer().snapshot().rope().chunks() {
            if start.len() >= BYTES {
                break;
            }
            start.push_str(chunk);
        }
        start
    }

    /// The buttons that show the active text with an extension.
    pub(crate) fn preview_offers(&self, cx: &gpui::App) -> Offers {
        if self.has_helper() {
            return vec![("Show as Text".into(), String::new())];
        }
        let Some(path) = self.path_of_text() else { return vec![] };
        let previews = &self.extensions.previews;
        if let Some(manifest) = previews.iter().find(|manifest| manifest.edits(&path)) {
            return vec![(format!("Open with {}", manifest.name), manifest.id.clone())];
        }
        let start = self.start_of_text(cx);
        let mut fits: Vec<_> = previews.iter().filter(|manifest| manifest.previews(&path, &start)).collect();
        fits.sort_by_key(|manifest| std::cmp::Reverse(manifest.rank(&start)));
        let label = |label: &str| if label.is_empty() { "Preview" } else { label }.to_owned();
        fits.into_iter().map(|manifest| (label(&manifest.preview_label), manifest.id.clone())).collect()
    }

    /// Shows the file of the active text as the best extension for it draws it, in another tab.
    pub(super) fn open_preview(&mut self, _: &OpenPreview, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_with(None, window, cx);
    }

    /// Shows a file or a web page that a program in a tab leads to, such as its manual.
    pub(crate) fn show_elsewhere(&mut self, what: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = Path::new(what.strip_prefix("file://").unwrap_or(what));
        if what.starts_with("https://") || what.starts_with("http://") {
            cx.open_url(what);
        } else if path.is_absolute() && path.is_file() {
            self.open_path(path, window, cx);
        }
    }

    /// The same with one extension, or with the best one.
    pub(crate) fn preview_with(&mut self, wanted: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.tab_id();
        if self.has_helper() {
            return self.set_helper(id, None, window, cx);
        }
        if self.helper_for(id).is_some() {
            return self.find_helper(id, true, window, cx);
        }
        let Some(path) = self.path_of_text() else { return };
        let start = self.start_of_text(cx);
        let mut all = self.extensions.store.for_preview(&path, &start).into_iter();
        let Some(known) = all.find(|known| wanted.is_none_or(|wanted| known.id == wanted)) else {
            let text = format!("No extension has a preview for {}", name(&path));
            return self.notify(Severity::Info, text, NoticeAction::None, cx);
        };
        match (matches!(self.active_place(), Place::Remote(_)), self.connection()) {
            (false, _) => self.view_file(&known, Path::new(&path), window, cx),
            (true, Some(connection)) => {
                let path = path.to_string_lossy().into_owned();
                self.view_remote(known, connection, path, false, window, cx);
            }
            (true, None) => {}
        }
    }
}
