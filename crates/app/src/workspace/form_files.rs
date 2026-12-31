//! Keeps the form of an extension and the tabs with the texts of its files together.

use std::path::{Path, PathBuf};

use extension::form::Fill;
use gpui::{AppContext, Context, Window};
use text::Buffer;

use crate::{
    commands::NewFromExtension,
    file::FileOnDisk,
    picker::{Picker, PickerItem},
    problem::Severity,
    ssh::{Opened, folder_of, join},
    workspace::extensions::Viewed,
    workspace::split::Side,
    workspace::{NoticeAction, Picking, Place, TabId, Workspace},
};

/// Where a new file goes.
pub(crate) enum NewIn {
    Here(PathBuf),
    /// On the connected host.
    Host(String),
}

/// The part of a text that is another one afterwards, in bytes, and what comes there.
pub(crate) fn difference<'a>(old: &str, new: &'a str) -> (std::ops::Range<usize>, &'a str) {
    let same = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let start =
        (0..=same).rev().find(|at| old.is_char_boundary(*at) && new.is_char_boundary(*at)).unwrap_or(0);
    let most = old.len().min(new.len()) - start;
    let same = old.bytes().rev().zip(new.bytes().rev()).take(most).take_while(|(a, b)| a == b).count();
    let fits =
        |back: &usize| old.is_char_boundary(old.len() - back) && new.is_char_boundary(new.len() - back);
    let end = (0..=same).rev().find(fits).unwrap_or(0);
    (start..old.len() - end, &new[start..new.len() - end])
}

impl Workspace {
    /// The tab with the text of a file in the same folder as the one of a form.
    fn text_beside(&self, viewed: &Viewed, name: &str) -> Option<TabId> {
        let is_it = |place: &Place| match (place, &viewed.remote) {
            (Place::Local(file), None) => file.path == viewed.path.with_file_name(name),
            (Place::Remote(file), Some((host, path))) => {
                file.connection.host == *host && file.path == join(folder_of(path), name)
            }
            _ => false,
        };
        self.find_text(is_it)
    }

    /// The tabs with the texts of a form. None for all other tabs.
    pub(crate) fn texts_of_form(&self, id: TabId, cx: &gpui::App) -> Vec<TabId> {
        let Some((viewed, viewer)) = self.viewed(id) else { return vec![] };
        let names = viewer.read(cx).form_files().iter();
        names.filter_map(|name| self.text_beside(viewed, name)).collect()
    }

    /// Adds the texts to a question of a form.
    pub(crate) fn fill_form(&mut self, id: TabId, fill: &Fill, window: &mut Window, cx: &mut Context<Self>) {
        self.show_texts(id, window, cx);
        let Some((viewed, viewer)) = self.viewed(id) else { return };
        let names = viewer.read(cx).form_files().to_vec();
        let texts = names.into_iter().filter_map(|name| {
            let text = self.text_of(self.text_beside(viewed, &name)?, cx)?;
            Some((name, text))
        });
        let fill = Fill { texts: texts.collect(), ..fill.clone() };
        viewer.clone().update(cx, |viewer, cx| viewer.fill(fill, cx));
    }

    /// Shows the texts of a form beside it, when it is new.
    fn show_texts(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((viewed, viewer)) = self.viewed(id) else { return };
        if !viewer.clone().update(cx, |viewer, _| viewer.is_first_look()) {
            return;
        }
        let names = viewer.read(cx).form_files().to_vec();
        let mut found = vec![];
        for name in names {
            match self.text_beside(viewed, &name) {
                Some(tab) => found.push(Ok(tab)),
                None if viewed.remote.is_none() => {
                    let opened = FileOnDisk::open(&viewed.path.with_file_name(&name));
                    found.extend(opened.ok().filter(|(file, _)| file.path.exists()).map(Err));
                }
                None => {}
            }
        }
        let active = self.tab_id();
        for text in found {
            let tab = match text {
                Ok(tab) => tab,
                Err((file, text)) => self.open_behind(Place::Local(file), &text, window, cx),
            };
            if self.pane_count() == 1 && self.is_on_screen(id) {
                self.drop_tab(tab, id, Side::Right, window, cx);
                self.widen_first();
            }
        }
        self.activate_tab(active, window, cx);
    }

    /// Puts new texts into the tabs of their files, and opens those that have none beside the form.
    pub(crate) fn form_filled(
        &mut self,
        id: TabId,
        files: &[(String, String)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (name, text) in files {
            let Some((viewed, _)) = self.viewed(id) else { return };
            if let Some(tab) = self.text_beside(viewed, name) {
                self.put_text(tab, text, cx);
            } else if let Some((_, path)) = &viewed.remote {
                self.open_remote_beside(id, join(folder_of(path), name), text.clone(), window, cx);
            } else {
                let path = viewed.path.with_file_name(name);
                let opened = match path.exists() {
                    true => FileOnDisk::open(&path),
                    false => FileOnDisk::at(&path).map(|file| (file, String::new())),
                };
                match opened {
                    Ok((file, old)) => self.show_beside(id, Place::Local(file), &old, text, window, cx),
                    Err(error) => {
                        let text = format!("Cannot open {}: {error}", path.display());
                        self.notify(Severity::Error, text, NoticeAction::None, cx);
                    }
                }
            }
        }
    }

    fn open_remote_beside(
        &mut self,
        id: TabId,
        path: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection() else { return };
        let wanted = path.clone();
        let opening = cx.background_spawn(async move { connection.open(&wanted) });
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok(Opened::File(file, old)) => {
                    this.show_beside(id, Place::Remote(file), &old, &text, window, cx);
                }
                Ok(Opened::Folder(_)) => {}
                Err(error) => {
                    let text = format!("Cannot open {path}: {error}");
                    this.notify(Severity::Error, text, NoticeAction::None, cx);
                }
            });
        })
        .detach();
    }

    /// Opens a text on the right of its form, or as another tab where such a text is already.
    fn show_beside(
        &mut self,
        form: TabId,
        file: Place,
        old: &str,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.tab_id();
        let is_alone = self.pane_count() == 1;
        let tab = self.open_behind(file, old, window, cx);
        self.put_text(tab, new, cx);
        self.go_to_start(tab, cx);
        if is_alone && self.is_on_screen(form) {
            self.drop_tab(tab, form, Side::Right, window, cx);
            self.widen_first();
        }
        self.activate_tab(active, window, cx);
    }

    fn put_text(&mut self, tab: TabId, text: &str, cx: &mut Context<Self>) {
        let Some(old) = self.text_of(tab, cx).filter(|old| old != text) else { return };
        let (range, new) = difference(&old, text);
        self.replace_in(tab, range, new, cx);
    }

    /// Tells the forms that the user has changed a text by hand.
    pub(crate) fn text_changed(&mut self, tab: TabId, cx: &mut Context<Self>) {
        for id in self.viewed_tabs(None) {
            let Some((viewed, viewer)) = self.viewed(id) else { continue };
            let Some(form) = viewer.read(cx).form().cloned() else { continue };
            let names = viewer.read(cx).form_files();
            if names.iter().any(|name| self.text_beside(viewed, name) == Some(tab)) {
                form.update(cx, |form, cx| form.ask_again(cx));
            }
        }
    }

    /// The folder of the active file, or the open one.
    fn folder_for_new(&self, cx: &gpui::App) -> NewIn {
        let here = |path: &Path| NewIn::Here(path.parent().unwrap_or(path).to_owned());
        match self.active_place() {
            Place::Local(file) => here(&file.path),
            Place::Changes(path) => here(path),
            Place::Viewed(Viewed { is_folder: true, path, .. }) => NewIn::Here(path.clone()),
            Place::Viewed(Viewed { remote: None, path, .. }) => here(path),
            Place::Remote(file) => NewIn::Host(folder_of(&file.path).to_owned()),
            Place::Viewed(Viewed { remote: Some((_, path)), .. }) => NewIn::Host(folder_of(path).to_owned()),
            Place::New if self.is_tree_local(cx) => NewIn::Here(self.folder.clone()),
            Place::New => NewIn::Host(self.remote_folder().to_owned()),
        }
    }

    /// Lists the files that extensions can start.
    pub(crate) fn new_from_extension(
        &mut self,
        _: &NewFromExtension,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut items = vec![];
        let mut ids = vec![];
        for known in self.known_extensions() {
            for (index, new) in known.manifest().into_iter().flat_map(|m| m.creates.iter().enumerate()) {
                items.push(PickerItem::new(new.name.clone(), format!("{}, with {}", new.file, known.name())));
                ids.push((known.id.clone(), index));
            }
        }
        let folder = self.folder_for_new(cx);
        let hint = match &folder {
            NewIn::Here(folder) => format!("New in {}", folder.display()),
            NewIn::Host(folder) => format!("New on the host in {folder}"),
        };
        let view = cx.new(|cx| Picker::new(&hint, "No extension can start a file", items, cx));
        self.pick(view, Picking::NewFile(folder, ids), window, cx);
    }

    /// Starts a text that an extension helps to change, under a name that is not used yet.
    fn new_text(&mut self, folder: NewIn, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let folder = match folder {
            NewIn::Here(folder) => folder,
            NewIn::Host(folder) => return self.open_remote(join(&folder, name), window, cx),
        };
        let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
        let names = (1..1000).map(|number| format!("{stem}{number}.{ending}"));
        let path = std::iter::once(name.to_owned()).chain(names).map(|name| folder.join(name));
        let Some(path) = path.into_iter().find(|path| !path.exists()) else { return };
        match FileOnDisk::at(&path) {
            Ok(file) => self.show_opened(Place::Local(file), Buffer::new(""), window, cx),
            Err(error) => {
                let text = format!("Cannot start {}: {error}", path.display());
                self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        }
    }

    pub(crate) fn picked_new_file(
        &mut self,
        folder: NewIn,
        (id, index): &(String, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = self.known_extensions().into_iter().find(|known| known.id == *id);
        let new = known.as_ref().and_then(|known| known.manifest()?.creates.get(*index).cloned());
        if let (Some(known), Some(new)) = (known, new) {
            if known.manifest().is_some_and(|manifest| manifest.edits(Path::new(&new.file))) {
                return self.new_text(folder, &new.file, window, cx);
            }
            match (folder, self.connection()) {
                (NewIn::Here(folder), _) => self.view_file(&known, &folder.join(new.file), window, cx),
                (NewIn::Host(folder), Some(connection)) => {
                    self.view_remote(known, connection, join(&folder, &new.file), true, window, cx);
                }
                (NewIn::Host(_), None) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn only_what_differs_is_replaced() {
        for (old, new, range, part) in [
            ("ENCUT = 520\nNSW = 0\n", "ENCUT = 400\nNSW = 0\n", 8..10, "40"),
            ("", "new", 0..0, "new"),
            ("aaa", "aa", 2..3, ""),
            ("é", "è", 0..2, "è"),
            ("same", "same", 4..4, ""),
        ] {
            assert_eq!(difference(old, new), (range.clone(), part), "{old}");
            let mut text = old.to_owned();
            text.replace_range(range, part);
            assert_eq!(text, new);
        }
    }
}
