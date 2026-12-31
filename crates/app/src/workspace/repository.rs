//! The page about the repository of the folder on the host where it is published, such as GitHub. An extension
//! shows it.

use std::path::Path;

use gpui::{AppContext, Context, Window};

use super::{Place, TabId, Workspace, notices::NoticeAction, saving::difference};
use crate::{commands::ShowRepository, file::FileOnDisk, git, problem::Severity};

impl Workspace {
    /// Shows the pull requests, issues and so on of the repository that the folder is in.
    pub(super) fn show_repository(
        &mut self,
        _: &ShowRepository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(top) = self.git.repository.as_ref().map(|repository| repository.top.clone()) else {
            let text = "This folder is not in a Git repository";
            return self.notify(Severity::Info, text, NoticeAction::None, cx);
        };
        let wanted = top.clone();
        let asking = cx.background_spawn(async move { git::hosts(&wanted) });
        cx.spawn_in(window, async move |this, cx| {
            let hosts = asking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(known) = this.extensions.store.for_repository(&hosts) {
                    return this.view_file(&known, &top, window, cx);
                }
                let text = match hosts.is_empty() {
                    true => "This repository is not published anywhere yet".to_owned(),
                    false => format!("No extension is for repositories on {}", hosts.join(" or ")),
                };
                this.notify(Severity::Info, text, NoticeAction::None, cx);
            });
        })
        .detach();
    }

    /// Says how to keep what was typed on a page, which has no file.
    pub(super) fn cannot_save_page(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.shown_with(id).is_some_and(|(_, viewer)| viewer.read(cx).board().is_some()) {
            return;
        }
        let text = "This cannot be saved as a file. Send it with the button below it, or copy it";
        self.notify(Severity::Info, text, NoticeAction::None, cx);
    }

    /// Something was done to the files of the folder, such as going to another branch.
    pub(super) fn files_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_git(cx);
        self.sidebar.tree.update(cx, |tree, cx| {
            if tree.is_local() {
                tree.refresh(cx);
            }
        });
        let texts: Vec<_> = self.tabs.iter().filter(|tab| !tab.dirty.1 && tab.saving.is_none()).collect();
        let texts = texts.into_iter().filter_map(|tab| match &tab.file {
            Place::Local(file) => Some((tab.id, file.clone())),
            _ => None,
        });
        for (id, file) in texts.collect::<Vec<_>>() {
            self.read_again(id, file, cx);
        }
    }

    /// Reads a file that has no unsaved changes again, if it has changed. This can be undone.
    fn read_again(&mut self, id: TabId, file: FileOnDisk, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        let old = self.tabs[index].editor.read(cx).editor().snapshot();
        let version = old.version();
        let reading = cx.background_spawn(async move {
            let path: &Path = &file.path;
            // The text of one that is gone stays, since it may be wanted.
            let now = FileOnDisk::at(path).ok().filter(|_| path.exists())?;
            if now.is_as_known(&file.known()) {
                return None;
            }
            let (file, text) = FileOnDisk::open(path).ok()?;
            Some((Place::Local(file), difference(&old, &text)))
        });
        cx.spawn(async move |this, cx| {
            if let Some(read) = reading.await {
                let _ = this.update(cx, |this, cx| {
                    let editor = this.index(id).map(|index| this.tabs[index].editor.clone());
                    // Somebody who typed meanwhile is asked when saving.
                    if editor.is_some_and(|e| e.read(cx).editor().buffer().version() == version) {
                        this.take_reverted(id, version, Ok(read), cx);
                    }
                });
            }
        })
        .detach();
    }
}
