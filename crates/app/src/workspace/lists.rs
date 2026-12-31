//! Lists to choose from: files, commands, lines and languages.

use std::path::PathBuf;

use gpui::{Action, Context, Entity, Focusable, Window, prelude::*};

use super::{OpenPicker, Picking, Workspace};
use crate::{
    commands::*,
    file::LANGUAGES,
    icons,
    picker::{Picker, PickerEvent, PickerItem},
    ssh::join,
    theme::{self},
};

/// Enough for large projects, while a home folder does not take forever.
const FILE_LIMIT: usize = 50_000;

impl Workspace {
    /// Changes what an open list chooses, unless another one was opened in the meantime.
    pub(crate) fn set_picking(&mut self, view: &Entity<Picker>, picking: Picking) -> bool {
        let open = self.picker.as_mut().filter(|p| p.view == *view);
        open.map(|open| open.picking = picking).is_some()
    }

    pub fn picker(&self) -> Option<&Entity<Picker>> {
        self.picker.as_ref().map(|p| &p.view)
    }

    pub(crate) fn pick(
        &mut self,
        view: Entity<Picker>,
        picking: Picking,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = match self.take_picker(cx) {
            Some(open) => open.before,
            None => window.focused(cx),
        };
        window.focus(&view.focus_handle(cx), cx);
        let events = cx.subscribe_in(&view, window, |this, view, event, window, cx| {
            if this.address_event(view, event, window, cx) {
                return;
            }
            if let PickerEvent::Selected(index) = event {
                if let Some(OpenPicker { picking: Picking::Theme(_), .. }) = this.picker {
                    this.show_theme(theme::all().nth(*index), cx);
                }
                return;
            }
            let Some(open) = this.take_picker(cx) else { return };
            if let Some(before) = open.before {
                window.focus(&before, cx);
            }
            cx.notify();
            if let PickerEvent::Confirmed(index, text) = event {
                this.picked(open.picking, *index, text, window, cx);
            } else if let (PickerEvent::Edited(index), Picking::Host(hosts)) = (event, open.picking) {
                this.edit_hosts(hosts.get(*index).map(String::as_str), window, cx);
            }
        });
        self.picker = Some(OpenPicker { view, picking, before, _events: events });
        cx.notify();
    }

    fn picked(
        &mut self,
        picking: Picking,
        index: Option<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (picking, index) {
            (Picking::Command(mut actions), Some(index)) => self.run(actions.swap_remove(index), window, cx),
            (Picking::File(paths), Some(index)) => self.open_path(&paths[index], window, cx),
            (Picking::Changed(mut files), Some(index)) => {
                let (path, kind) = files.swap_remove(index);
                self.picked_changed(path, kind, window, cx)
            }
            (Picking::Language, Some(index)) => self.set_language(LANGUAGES[index], cx),
            (Picking::Indentation(ways), Some(index)) => self.set_indentation(ways[index], cx),
            (Picking::Theme(_), Some(index)) => self.choose_theme(theme::all().nth(index), cx),
            (Picking::NewFile(folder, ids), Some(index)) => {
                self.picked_new_file(folder, &ids[index], window, cx)
            }
            (Picking::Extension(ids), Some(index)) => self.picked_extension(ids, index, window, cx),
            (Picking::ExtensionStep(id, steps), Some(index)) => {
                self.picked_step(id, steps[index], window, cx)
            }
            (Picking::Model(mut models), Some(index)) => self.picked_model(models.swap_remove(index), cx),
            (Picking::Host(hosts), Some(index)) => match hosts.get(index) {
                Some(host) => self.connect(host, window, cx),
                None if index == hosts.len() => self.add_host(&AddHost, window, cx),
                None => self.edit_hosts(None, window, cx),
            },
            (Picking::Host(_), None) => self.connect(text, window, cx),
            (Picking::RemoteFile(folder, names), index) => {
                let name = index.map_or(text.trim(), |i| &names[i]);
                if !name.is_empty() {
                    self.open_remote(join(&folder, name), window, cx);
                }
            }
            (Picking::Address(address), index) => self.picked_address(*address, index, window, cx),
            (Picking::TreeName(naming), _) => self.tree_named(naming, text, window, cx),
            (Picking::TreeDelete(root, entry, ways), Some(index)) => {
                self.remove_in_tree(root, entry, ways[index], window, cx)
            }
            (Picking::CommandToChange(mut commands), Some(index)) => {
                self.ask_for_keys(commands.swap_remove(index), window, cx)
            }
            (Picking::Keys(command), index) => self.picked_keys(command, index, text, cx),
            (Picking::Instruction, _) => self.edit_with_ai(text.to_owned(), window, cx),
            (Picking::Line, _) => {
                let mut parts = text.split(':').map(|n| n.trim().parse::<usize>().unwrap_or(0));
                let line = parts.next().unwrap_or(0);
                let column = parts.next().unwrap_or(0);
                if let Some(viewer) = self.active_viewer() {
                    viewer.clone().update(cx, |v, cx| v.go_to_page(line.saturating_sub(1), cx));
                } else if line > 0 {
                    let (line, column) = (line - 1, column.saturating_sub(1));
                    self.editor().update(cx, |e, cx| {
                        e.update(cx, |e| {
                            e.go_to_line(line, column);
                            vec![]
                        })
                    });
                }
                window.focus(&self.editor().focus_handle(cx), cx);
            }
            (_, None) => {}
        }
    }

    /// Closes the list. A theme that was only tried out goes away with it.
    pub(super) fn take_picker(&mut self, cx: &mut Context<Self>) -> Option<OpenPicker> {
        let open = self.picker.take()?;
        if let Picking::Theme(before) = open.picking {
            self.show_theme(Some(before), cx);
        }
        Some(open)
    }

    pub(super) fn pick_command(&mut self, placeholder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = vec![];
        let mut actions = vec![];
        for menu in menus() {
            for entry in menu.entries {
                if let Entry::Command { name, keys, action, .. } = entry
                    && self.is_enabled(action.as_ref(), cx)
                {
                    let label = format!("{}: {}", menu.name, name.trim_end_matches('…'));
                    items.push(PickerItem::new(label, shortcut_text(&keys)));
                    actions.push(action);
                }
            }
        }
        let view = cx.new(|cx| Picker::new(placeholder, "No such command", items, cx));
        self.pick(view, Picking::Command(actions), window, cx);
    }

    fn pick_file(
        &mut self,
        placeholder: &str,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.file_items(&paths);
        let view = cx.new(|cx| Picker::new(placeholder, "No such file", items, cx));
        self.pick(view, Picking::File(paths), window, cx);
    }

    fn file_items(&self, paths: &[PathBuf]) -> Vec<PickerItem> {
        let label = |path: &PathBuf| {
            let short = path.strip_prefix(&self.folder).ok().filter(|p| !p.as_os_str().is_empty());
            let short = short.unwrap_or(path);
            let (drawing, color) = icons::of_recent(path);
            PickerItem::new(short.to_string_lossy().into_owned(), "").with_icon(drawing, color)
        };
        paths.iter().map(label).collect()
    }

    pub(super) fn open_recent(&mut self, _: &OpenRecent, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.tab().path();
        let paths = self.recent.iter().filter(|p| Some(p.as_path()) != current).cloned().collect();
        self.pick_file("Open a recent file or folder", paths, window, cx);
    }

    pub(super) fn go_to_file(&mut self, _: &GoToFile, window: &mut Window, cx: &mut Context<Self>) {
        if self.connection().is_some() {
            return self.go_to_remote_file(window, cx);
        }
        let placeholder = format!("Open a file in {}", self.folder.display());
        let view = cx.new(|cx| Picker::new(&placeholder, "Looking for files…", vec![], cx));
        self.pick(view.clone(), Picking::File(vec![]), window, cx);
        let folder = self.folder.clone();
        let found = cx.background_spawn(async move {
            let entries = ignore::WalkBuilder::new(&folder).build().flatten();
            let files = entries.filter(|e| e.file_type().is_some_and(|t| t.is_file()));
            let mut paths: Vec<_> = files.map(|e| e.into_path()).take(FILE_LIMIT).collect();
            paths.sort();
            paths
        });
        cx.spawn(async move |this, cx| {
            let paths = found.await;
            let _ = this.update(cx, |this, cx| {
                let items = this.file_items(&paths);
                if this.set_picking(&view, Picking::File(paths)) {
                    view.update(cx, |v, cx| v.set_items(items, "No such file", cx));
                }
            });
        })
        .detach();
    }

    pub(super) fn go_to_line(&mut self, _: &GoToLine, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_enabled(&GoToLine, cx) {
            return;
        }
        let count = self.editor().read(cx).editor().snapshot().rope().len_lines();
        let hint = match self.active_viewer() {
            Some(viewer) => format!("Page from 1 to {}", viewer.read(cx).page_count().max(1)),
            None => format!("Line from 1 to {count}, and optionally a column, such as 10:5"),
        };
        let view = cx.new(|cx| Picker::new(&hint, "", vec![], cx));
        self.pick(view, Picking::Line, window, cx);
    }

    pub(super) fn change_language(
        &mut self,
        _: &ChangeLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_viewer().is_some() {
            return;
        }
        let current = self.tab().language;
        let detail = |l: &str| if l == current { "current" } else { "" };
        let items = LANGUAGES.iter().map(|l| PickerItem::new(*l, detail(l))).collect();
        let view = cx.new(|cx| Picker::new("Choose a language", "No such language", items, cx));
        self.pick(view, Picking::Language, window, cx);
    }

    /// Runs a command as if its shortcut was pressed, where the focus is or else in the text.
    pub(crate) fn run(&mut self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_action_available(action.as_ref(), cx) {
            window.focus(&self.editor().focus_handle(cx), cx);
        }
        window.dispatch_action(action, cx);
    }
}
