//! Finding text in all files of the folder, and going to what was found.

use gpui::{Context, Entity, Focusable, Subscription, Window, prelude::*};

use super::{Place, Workspace};
use crate::{
    commands::FindInFiles,
    search::{Hit, Job},
    search_panel::{SearchEvent, SearchPanel},
};

pub(crate) struct Searching {
    panel: Entity<SearchPanel>,
    /// It is where the file tree would be.
    pub visible: bool,
    _events: Subscription,
}

impl Searching {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let panel = cx.new(SearchPanel::new);
        let events = cx.subscribe_in(&panel, window, |this, _, event, window, cx| match event {
            SearchEvent::Wanted => this.search_files(cx),
            SearchEvent::Open(path, hit) => {
                let (wanted, hit) = (path.clone(), hit.clone());
                let then = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                    if this.active_path() == Some(wanted.as_path()) && this.active_viewer().is_none() {
                        this.go_to_hit(&hit, cx);
                    }
                    window.focus(&this.focus_handle(cx), cx);
                };
                this.open_path_then(path, then, window, cx);
            }
            SearchEvent::Close => {
                this.searching.visible = false;
                window.focus(&this.focus_handle(cx), cx);
                cx.notify();
            }
        });
        Searching { panel, visible: false, _events: events }
    }
}

impl Workspace {
    /// The panel with what was found, while it is shown.
    pub fn search_panel(&self) -> Option<&Entity<SearchPanel>> {
        self.searching.visible.then_some(&self.searching.panel)
    }

    pub(super) fn find_in_files(&mut self, _: &FindInFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.searching.visible = true;
        // A selected word is probably what is wanted.
        let editor = self.editor().read(cx).editor();
        let selected = editor.newest().range();
        let text = editor.snapshot();
        let wanted = (1..200).contains(&selected.len()).then(|| text.rope().byte_slice(selected).to_string());
        let wanted = wanted.filter(|text| !text.contains('\n') && self.active_viewer().is_none());
        self.searching.panel.update(cx, |panel, cx| panel.start(wanted, cx));
        window.focus(&self.searching.panel.focus_handle(cx), cx);
        cx.notify();
    }

    fn search_files(&mut self, cx: &mut Context<Self>) {
        let panel = self.searching.panel.clone();
        if self.connection().is_some() {
            let text = "This works only for folders on this computer so far. In a terminal on the host, \
                        try grep -rn TEXT .";
            return panel.update(cx, |panel, cx| panel.cannot(text, cx));
        }
        let changed = self.tabs.iter().filter(|tab| tab.dirty.1);
        let open = changed.filter_map(|tab| match &tab.file {
            Place::Local(file) => Some((file.path.clone(), tab.editor.read(cx).editor().snapshot())),
            _ => None,
        });
        let (open, folder, hidden) = (open.collect(), self.folder.clone(), self.settings.hidden_files);
        panel.update(cx, |panel, cx| panel.search(|query| Job { folder, query, hidden, open }, cx));
    }

    /// Selects what was found. If the text has changed since, goes at least to the line.
    fn go_to_hit(&mut self, hit: &Hit, cx: &mut Context<Self>) {
        self.editor().update(cx, |view, cx| {
            let text = view.editor().snapshot();
            let line = hit.line.min(text.rope().len_lines() - 1);
            let start = text.rope().line_to_byte(line);
            let content = text.rope().line(line).to_string();
            let columns = if content.get(hit.columns.clone()).is_some() { hit.columns.clone() } else { 0..0 };
            view.show(start + columns.start..start + columns.end, cx);
        });
    }
}
