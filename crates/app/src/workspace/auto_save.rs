//! Saving without being asked to, if the settings want that.

use std::time::Duration;

use gpui::{Context, Window};

use super::{Place, TabId, Workspace};
use crate::{
    commands::ToggleAutoSave,
    settings::{AutoSave, Settings},
};

/// After the last change.
const DELAY: Duration = Duration::from_secs(1);

impl Workspace {
    pub(super) fn toggle_auto_save(&mut self, _: &ToggleAutoSave, _: &mut Window, cx: &mut Context<Self>) {
        let auto_save = match self.settings.auto_save {
            AutoSave::Off => AutoSave::AfterDelay,
            _ => AutoSave::Off,
        };
        self.change_settings(Settings { auto_save, ..self.settings.clone() }, cx);
    }

    /// A text changed. It is saved after a pause.
    pub(super) fn save_soon(&mut self, id: TabId, cx: &mut Context<Self>) {
        let is_saved = self.index(id).is_none_or(|index| !self.tabs[index].dirty.1);
        if self.settings.auto_save != AutoSave::AfterDelay || is_saved {
            return;
        }
        // The one that waited before goes away, and all texts are saved together.
        self.saving_soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.settings.auto_save == AutoSave::AfterDelay {
                    this.save_quietly(cx);
                }
            });
        }));
    }

    pub(super) fn save_when_leaving(&mut self, cx: &mut Context<Self>) {
        if self.settings.auto_save == AutoSave::WhenLeaving {
            self.save_quietly(cx);
        }
    }

    /// Saves what has a place on this computer and can be saved without a question. The text is not cleaned
    /// up, since somebody is still writing it.
    fn save_quietly(&mut self, cx: &mut Context<Self>) {
        // An edit by a model waits for Keep or Undo.
        let waits = self.is_reviewing().then(|| self.tab_id());
        let settings = [&self.settings_file, &self.shortcuts_file].into_iter().flatten();
        let settings: Vec<_> = settings.filter_map(|file| file.canonicalize().ok()).collect();
        let ready = self.tabs.iter().filter(|tab| {
            // Half of a setting must not count.
            let is_text = matches!(&tab.file, Place::Local(file) if !settings.contains(&file.path));
            is_text && tab.dirty.1 && !tab.cannot_save && waits != Some(tab.id)
        });
        for id in ready.map(|tab| tab.id).collect::<Vec<_>>() {
            self.write(id, false, cx).detach();
        }
    }
}
