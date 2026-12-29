//! The settings: using, changing and remembering them, and the dialog.

use std::path::PathBuf;

use editor::Indentation;
use gpui::{Context, Entity, Focusable, Window, prelude::*};

use super::{Picking, Workspace, notices::NoticeAction};
use crate::{
    commands::*,
    editor_view::EditorView,
    picker::{Picker, PickerItem},
    preferences::{self, Preferences, PreferencesEvent},
    problem::Severity,
    settings::{self, Settings},
    theme::{self, Theme},
    workspace::extensions::{Step, Then},
};

pub(super) const ZOOM_STEP: f32 = 1.1;

impl Settings {
    /// Lets the view of a file follow the settings.
    pub(super) fn apply_to(&self, view: &mut EditorView) {
        view.line_numbers = self.line_numbers;
        view.word_wrap = self.word_wrap;
        view.looks = self.looks;
        view.set_typing(self.close_pairs, self.indent_more);
        let own = Indentation::of(&view.editor().snapshot()).filter(|_| self.detect_indentation);
        match own {
            Some(Indentation::Tabs) => view.set_indentation(self.tab_size, true),
            Some(Indentation::Spaces(size)) => view.set_indentation(size, false),
            None => view.set_indentation(self.tab_size, self.use_tabs),
        }
    }
}

impl Workspace {
    pub(super) fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        match self.active_viewer() {
            Some(viewer) => viewer.clone().update(cx, |v, cx| v.zoom_by(factor as f64, cx)),
            None => self.set_zoom(self.zoom * factor, cx),
        }
    }

    pub(super) fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.4, 5.);
        for tab in &self.tabs {
            tab.editor.update(cx, |e, cx| e.set_zoom(self.zoom, cx));
        }
        self.zoom_panels(cx);
        cx.notify();
    }

    pub(crate) fn toggle_hidden_files(&mut self, cx: &mut Context<Self>) {
        self.toggle(|s| &mut s.hidden_files, cx);
    }

    pub(crate) fn shows_hidden_files(&self) -> bool {
        self.settings.hidden_files
    }

    /// Changes one setting that is on or off.
    pub(super) fn toggle(&mut self, setting: fn(&mut Settings) -> &mut bool, cx: &mut Context<Self>) {
        let mut new = self.settings.clone();
        *setting(&mut new) ^= true;
        self.change_settings(new, cx);
    }

    /// Uses other settings from now on, and remembers them.
    pub(super) fn change_settings(&mut self, new: Settings, cx: &mut Context<Self>) {
        let changes = new.changes(&self.settings);
        self.apply_settings(new, cx);
        if !changes.is_empty() {
            self.remember(changes, cx);
        }
    }

    fn apply_settings(&mut self, new: Settings, cx: &mut Context<Self>) {
        theme::set_fonts(new.fonts.clone(), cx);
        for tab in &self.tabs {
            tab.editor.update(cx, |e, _| new.apply_to(e));
            if let Some(notebook) = tab.viewer.as_ref().and_then(|v| v.read(cx).notebook().cloned()) {
                notebook.update(cx, |n, cx| {
                    n.set_typing(new.close_pairs, new.indent_more, cx);
                    if new.word_wrap != self.settings.word_wrap || new.fonts != self.settings.fonts {
                        n.set_word_wrap(new.word_wrap, cx);
                    }
                });
            }
        }
        self.sidebar.tree.update(cx, |tree, cx| tree.set_hidden(new.hidden_files, cx));
        self.settings = new;
        cx.refresh_windows();
    }

    pub(crate) fn remember(&mut self, changes: Vec<(&str, serde_json::Value)>, cx: &mut Context<Self>) {
        let Some(file) = &self.settings_file else { return };
        if let Err(error) = settings::write(file, changes) {
            let text = format!("The settings will not be remembered: {error}");
            self.notify(Severity::Warning, text, NoticeAction::None, cx);
        }
    }

    /// The settings dialog, while it is on screen.
    pub fn preferences(&self) -> Option<&Entity<Preferences>> {
        self.preferences.as_ref().map(|(view, ..)| view)
    }

    pub(super) fn show_settings(&mut self, _: &ShowSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.is_some() {
            return;
        }
        // A list that is still open is only trying something out.
        if let Some(before) = self.take_picker(cx).and_then(|p| p.before) {
            window.focus(&before, cx);
        }
        let (settings, extensions) = (self.settings.clone(), self.listed_extensions());
        let view = cx.new(|cx| Preferences::new(settings, extensions, cx));
        let before = window.focused(cx);
        window.focus(&view.focus_handle(cx), cx);
        let events = cx.subscribe_in(&view, window, |this, _, event: &PreferencesEvent, window, cx| {
            this.preferences_event(event.clone(), window, cx)
        });
        self.preferences = Some((view, before, events));
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, before, _)) = self.preferences.take() {
            window.focus(&before.unwrap_or_else(|| self.editor().focus_handle(cx)), cx);
            cx.notify();
        }
    }

    fn preferences_event(&mut self, event: PreferencesEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PreferencesEvent::Changed(settings) => self.change_settings(settings, cx),
            PreferencesEvent::ThemeChosen(theme) => self.choose_theme(Some(theme), cx),
            PreferencesEvent::Add(id) => self.add_extension(id, Then::Nothing, window, cx),
            PreferencesEvent::AddFromFolder => self.ask_for_extension(window, cx),
            PreferencesEvent::Remove(id) => self.picked_step(id, Step::Remove, window, cx),
            PreferencesEvent::Close => self.close_settings(window, cx),
            PreferencesEvent::Show(place) => {
                self.close_settings(window, cx);
                match place {
                    preferences::Place::Hosts => self.edit_hosts(None, window, cx),
                    preferences::Place::Ai => self.open_ai_settings(&OpenAiSettings, window, cx),
                    preferences::Place::Shortcuts => {
                        self.pick_command("Search commands and shortcuts", window, cx)
                    }
                    preferences::Place::SettingsFile => self.open_settings_file(window, cx),
                }
            }
        }
    }

    fn open_settings_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.settings_file.clone() else { return };
        if !file.exists() {
            self.remember(vec![], cx);
        }
        self.open_path(&file, window, cx);
        // A tab from before may not have what was changed since.
        if self.tab().path().is_some_and(|path| Some(path) == file.canonicalize().ok().as_deref())
            && !self.is_dirty()
        {
            self.revert(&Revert, window, cx);
        }
    }

    /// Offers ways to indent the text of the active tab.
    pub(super) fn change_indentation(
        &mut self,
        _: &ChangeIndentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_viewer().is_some() {
            return;
        }
        let editor = self.editor().read(cx).editor();
        let current = (editor.tab_size, editor.uses_tabs);
        let ways: Vec<_> = [false, true].iter().flat_map(|tabs| [2, 3, 4, 8].map(|n| (n, *tabs))).collect();
        let item = |way: &(usize, bool)| {
            let name = if way.1 { "Tabs" } else { "Spaces" };
            let detail = if *way == current { "current" } else { "" };
            PickerItem::new(format!("{name}: {}", way.0), detail)
        };
        let items = ways.iter().map(item).collect();
        let index = ways.iter().position(|way| *way == current).unwrap_or(0);
        let hint = "How the Tab key indents this file";
        let view = cx.new(|cx| Picker::new(hint, "No such way", items, cx));
        view.update(cx, |view, _| view.select(index));
        self.pick(view, Picking::Indentation(ways), window, cx);
    }

    pub(super) fn set_indentation(&mut self, (size, tabs): (usize, bool), cx: &mut Context<Self>) {
        self.editor().update(cx, |view, cx| {
            view.set_indentation(size, tabs);
            cx.notify();
        });
        cx.notify();
    }

    pub(super) fn show_theme(&self, theme: Option<&'static Theme>, cx: &mut Context<Self>) {
        if let Some(theme) = theme {
            theme::set_current(theme);
            cx.refresh_windows();
        }
    }

    pub(super) fn choose_theme(&mut self, theme: Option<&'static Theme>, cx: &mut Context<Self>) {
        let Some(theme) = theme else { return };
        self.show_theme(Some(theme), cx);
        self.remember(vec![(settings::THEME, theme.id.into())], cx);
    }

    /// Reads settings from this file, and keeps them there.
    pub fn use_settings(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        match settings::read(&file) {
            Ok(settings) => {
                let id = settings.get(settings::THEME).and_then(|v| v.as_str());
                self.show_theme(id.and_then(theme::find), cx);
                self.apply_settings(Settings::from_json(&settings), cx);
                let pythons = settings.get(settings::PYTHONS).and_then(|all| all.as_object());
                self.pythons = pythons.cloned().unwrap_or_default();
            }
            Err(error) => {
                let text = format!("Cannot read {}: {error}", file.display());
                self.notify(Severity::Warning, text, NoticeAction::None, cx);
            }
        }
        self.settings_file = Some(file);
    }

    pub(super) fn pick_theme(&mut self, _: &ChooseTheme, window: &mut Window, cx: &mut Context<Self>) {
        // A list of themes that is still open is only trying one out.
        if let Some(before) = self.take_picker(cx).and_then(|p| p.before) {
            window.focus(&before, cx);
        }
        let current = theme::current();
        let kind = |t: &Theme| match (t.high, t.light) {
            (true, _) => "high contrast",
            (_, true) => "light",
            _ => "dark",
        };
        let items = theme::all().map(|t| PickerItem::new(t.label, kind(t))).collect();
        let index = theme::all().position(|t| t.id == current.id).unwrap_or(0);
        let view = cx.new(|cx| Picker::new("Choose a color theme", "No such theme", items, cx));
        view.update(cx, |view, _| view.select(index));
        self.pick(view, Picking::Theme(current), window, cx);
    }
}
