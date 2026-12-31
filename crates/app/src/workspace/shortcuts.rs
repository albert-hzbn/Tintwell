//! Changing the shortcuts of commands, from a list or in the file with them.

use std::path::PathBuf;

use gpui::{AppContext, Context, Window};
use serde_json::{Map, Value, json};

use super::{Picking, Workspace, notices::NoticeAction};
use crate::{
    commands::{ChangeShortcut, OpenShortcutsFile, shortcut_text},
    picker::{Picker, PickerItem},
    problem::Severity,
    settings,
    shortcuts::{self, Command, commands},
};

impl Workspace {
    /// Takes shortcuts from this file, and keeps them there.
    pub fn use_shortcuts(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        match settings::read(&file) {
            Ok(json) => self.apply_shortcuts(&json, cx),
            Err(error) => {
                let text = format!("Cannot read {}: {error}", file.display());
                self.notify(Severity::Warning, text, NoticeAction::None, cx);
            }
        }
        self.shortcuts_file = Some(file);
    }

    fn apply_shortcuts(&mut self, json: &Map<String, Value>, cx: &mut Context<Self>) {
        let (own, problems) = shortcuts::read(json);
        shortcuts::use_own(own, cx);
        if !problems.is_empty() {
            self.notify(Severity::Warning, problems.join(" "), NoticeAction::None, cx);
        }
        cx.refresh_windows();
    }

    /// Reads them again if this is their file, which was saved.
    pub(super) fn shortcuts_saved(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let file = self.shortcuts_file.clone();
        if let Some(file) = file.filter(|file| file.canonicalize().is_ok_and(|file| file == path)) {
            self.use_shortcuts(file, cx);
        }
    }

    pub(super) fn open_shortcuts_file(
        &mut self,
        _: &OpenShortcutsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.shortcuts_file.clone() else { return };
        if !file.exists() {
            // An example that changes nothing.
            let usual = commands().into_iter().find(|command| command.name == "Save All");
            let example = usual.map(|usual| (usual.label(), json!(shortcut_text(&usual.keys))));
            if let Err(error) = settings::store(&file, &example.into_iter().collect()) {
                let text = format!("Cannot write {}: {error}", file.display());
                return self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        }
        self.open_path(&file, window, cx);
    }

    /// Asks which command should get another shortcut.
    pub(super) fn change_shortcut(
        &mut self,
        _: &ChangeShortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let commands = commands();
        let items = commands.iter().map(|command| {
            let keys = shortcuts::chosen(command).iter().map(|keys| shortcut_text(keys)).collect::<Vec<_>>();
            PickerItem::new(command.label(), keys.join(", "))
        });
        let items = items.collect();
        let hint = "The command that gets another shortcut";
        let view = cx.new(|cx| Picker::new(hint, "No such command", items, cx));
        self.pick(view, Picking::CommandToChange(commands), window, cx);
    }

    /// Asks for the new shortcut of a command.
    pub(super) fn ask_for_keys(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let usual = match shortcut_text(&command.keys) {
            keys if keys.is_empty() => "none".to_owned(),
            keys => keys,
        };
        let items = vec![
            PickerItem::new("As usual", usual),
            PickerItem::new("No shortcut", "the menu still has the command"),
        ];
        let hint = format!("New keys for \"{}\", such as Ctrl+Alt+S", command.label());
        let view = cx.new(|cx| Picker::new(&hint, "Press Enter to use these keys", items, cx));
        self.pick(view, Picking::Keys(command), window, cx);
    }

    /// Remembers the shortcut that was typed for a command, or chosen from the list.
    pub(super) fn picked_keys(
        &mut self,
        command: Command,
        index: Option<usize>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.shortcuts_file.clone() else { return };
        let keys = match (shortcuts::parse(text), index) {
            (Ok(keys), _) => Some(json!(shortcut_text(&keys))),
            (Err(_), Some(0)) => None,
            (Err(_), Some(_)) => Some(json!("")),
            (Err(error), None) => {
                return self.notify(Severity::Error, format!("{error}."), NoticeAction::None, cx);
            }
        };
        let changed = settings::read(&file).and_then(|mut json| {
            // It may be there without its menu, or in other letters.
            json.retain(|name, _| !shortcuts::is_name_of(name, &command));
            let before = json.clone();
            json.extend(keys.map(|keys| (command.label(), keys)));
            let (_, problems) = shortcuts::read(&json);
            let known = shortcuts::read(&before).1;
            match problems.into_iter().find(|problem| !known.contains(problem)) {
                // What cannot work is not remembered.
                Some(problem) => Err(std::io::Error::other(problem)),
                None => settings::store(&file, &json).map(|()| json),
            }
        });
        match changed {
            Ok(json) => self.apply_shortcuts(&json, cx),
            Err(error) => {
                let text = format!("The shortcut stays as it is. {error}");
                self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        }
    }
}
