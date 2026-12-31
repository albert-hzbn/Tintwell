//! Closing tabs and the window, without losing what was not saved.

use std::path::{Path, PathBuf};

use futures::channel::oneshot;
use gpui::{Context, Entity, Focusable, Task, Window, prelude::*};
use text::Buffer;

use super::{Place, Tab, TabId, Workspace, extensions::Viewed, short_folder};
use crate::{
    commands::*,
    unsaved::{Answer, Unsaved, UnsavedFile},
};

impl Workspace {
    pub(super) fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(vec![self.tab().id], window, cx);
    }

    pub(super) fn close_all_tabs(&mut self, _: &CloseAllTabs, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(self.tabs.iter().map(|t| t.id).collect(), window, cx);
    }

    /// Closes the tabs for which this is true, given their places in the row.
    pub(super) fn close_where(
        &mut self,
        closes: impl Fn(usize, &Tab) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = self.tabs.iter().enumerate().filter(|(i, tab)| closes(*i, tab)).map(|(_, tab)| tab.id);
        self.close_tabs(ids.collect(), window, cx);
    }

    pub(super) fn close_tabs(&mut self, ids: Vec<TabId>, window: &mut Window, cx: &mut Context<Self>) {
        let allowed = self.confirm_losing(ids.clone(), false, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if allowed.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    ids.into_iter().for_each(|id| this.remove_tab(id, window, cx));
                });
            }
        })
        .detach();
    }

    pub(super) fn remove_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index(id) else { return };
        if self.tabs.len() == 1 {
            self.add_tab(Place::New, Buffer::new(""), window, cx);
        }
        let before = self.tab_id();
        // In a split view, the neighbor gets the space.
        self.layout.remove(id);
        let tab = self.tabs.remove(index);
        if let Some(viewer) = &tab.viewer {
            if let Place::Viewed(Viewed { home: Some(home), .. }) = &tab.file
                && viewer.read(cx).is_program()
            {
                self.send_last(home.clone(), cx);
            }
            viewer.update(cx, |v, cx| {
                v.close(cx);
                v.rest(window, cx);
            });
        }
        self.closed.extend(tab.path().map(PathBuf::from));
        self.note_unsaved(cx);
        let next = self.index(before).or_else(|| self.layout.panes().iter().find_map(|id| self.index(*id)));
        self.active = index.min(self.tabs.len() - 1);
        self.activate(next.unwrap_or(self.active), window, cx);
    }

    pub(super) fn reopen_closed_tab(
        &mut self,
        _: &ReopenClosedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.closed.pop() {
            self.open_path(&path, window, cx);
        }
    }

    pub(crate) fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_quit(window, cx) {
            window.remove_window();
        }
    }

    /// Allows closing the window at once if nothing would be lost. Otherwise asks what to do with
    /// the changes, and closes the window afterwards unless something should stay open.
    pub(super) fn may_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let all: Vec<_> = self.tabs.iter().map(|t| t.id).collect();
        if let Some(written) = self.when_written(&all, cx) {
            cx.spawn_in(window, async move |this, cx| {
                written.await;
                let _ = this.update_in(cx, |this, window, cx| this.quit(&Quit, window, cx));
            })
            .detach();
            return false;
        }
        if self.tabs.iter().all(|t| !t.dirty.1) {
            self.end_session(cx);
            self.forget_unsaved();
            return true;
        }
        let allowed = self.confirm_losing(self.tabs.iter().map(|t| t.id).collect(), true, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if allowed.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.end_session(cx);
                    this.forget_unsaved();
                    window.remove_window()
                });
            }
        })
        .detach();
        false
    }

    /// Asks what to do with unsaved changes in these tabs. The result is `false` if anything
    /// should stay open.
    fn confirm_losing(
        &mut self,
        ids: Vec<TabId>,
        quitting: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        if let Some(written) = self.when_written(&ids, cx) {
            return cx.spawn_in(window, async move |this, cx| {
                written.await;
                let allowed =
                    this.update_in(cx, |this, window, cx| this.confirm_losing(ids, quitting, window, cx));
                match allowed {
                    Ok(allowed) => allowed.await,
                    Err(_) => false,
                }
            });
        }
        let is_dirty = |id: &TabId| self.index(*id).is_some_and(|i| self.tabs[i].dirty.1);
        let dirty: Vec<_> = ids.into_iter().filter(is_dirty).collect();
        if dirty.is_empty() {
            return Task::ready(true);
        }
        if std::mem::replace(&mut self.closing, true) {
            return Task::ready(false);
        }
        let answer = self.ask_about_unsaved(&dirty, quitting, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.unwrap_or(Answer::Cancel);
            let _ = this.update_in(cx, |this, window, cx| this.close_question(window, cx));
            let mut allowed = matches!(answer, Answer::Save | Answer::Discard);
            for id in dirty.iter().filter(|_| answer == Answer::Save) {
                let saved = this.update_in(cx, |this, window, cx| {
                    // Shows what the question about a place to save is about.
                    if let Some(index) = this.index(*id)
                        && matches!(this.tabs[index].file, Place::New)
                    {
                        this.activate(index, window, cx);
                    }
                    this.save_tab(*id, window, cx)
                });
                allowed = match saved {
                    Ok(saved) => saved.await,
                    Err(_) => false,
                };
                if !allowed {
                    break;
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.closing = false;
                if let Answer::Show(at) = answer
                    && let Some(index) = this.index(dirty[at])
                {
                    this.activate(index, window, cx);
                    cx.notify();
                }
            });
            allowed
        })
    }

    fn ask_about_unsaved(
        &mut self,
        ids: &[TabId],
        quitting: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Answer> {
        let files = ids.iter().filter_map(|id| self.index(*id)).map(|index| {
            let tab = &self.tabs[index];
            let folder = |path: &Path| path.parent().map(|p| p.display().to_string()).unwrap_or_default();
            let place = match &tab.file {
                Place::New => "Not saved anywhere yet".to_owned(),
                Place::Local(file) => short_folder(&file.path),
                Place::Remote(file) => format!("{} on a remote host", folder(Path::new(&file.path))),
                Place::Viewed(Viewed { remote: Some((_, path)), .. }) => {
                    format!("{} on a remote host", folder(Path::new(path)))
                }
                Place::Viewed(viewed) => short_folder(&viewed.path),
                Place::Changes(path) => short_folder(path),
            };
            UnsavedFile { name: tab.title.clone().into(), place: place.into() }
        });
        let files = files.collect();
        let mut answered = None;
        let view = cx.new(|cx| {
            let (view, answer) = Unsaved::new(files, quitting, cx);
            answered = Some(answer);
            view
        });
        // Lists and menus would be in the way.
        self.menu = None;
        let before = match self.take_picker(cx) {
            Some(open) => open.before,
            None => window.focused(cx),
        };
        window.focus(&view.focus_handle(cx), cx);
        // The window may be behind others when the desktop asks it to close.
        window.activate_window();
        self.question = Some((view, before));
        cx.notify();
        answered.expect("set while creating the view")
    }

    fn close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, before)) = self.question.take() {
            window.focus(&before.unwrap_or_else(|| self.editor().focus_handle(cx)), cx);
            cx.notify();
        }
    }

    /// The question about unsaved changes, while it is asked.
    pub fn question(&self) -> Option<&Entity<Unsaved>> {
        self.question.as_ref().map(|(view, _)| view)
    }
}
