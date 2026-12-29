//! Choosing a file or folder on a host by its address, with what is there offered while it is typed.

use std::{collections::HashMap, sync::Arc, time::Duration};

use futures::channel::oneshot;
use gpui::{AppContext, Context, Entity, Focusable, Task, Window};

use super::{OpenPicker, Picking, Workspace};
use crate::{
    icons,
    picker::{Picker, PickerEvent, PickerItem},
    ssh::{Connection, SshError, folder_of, join},
    theme,
    tree::is_hidden,
};

/// A pause in typing, after which a host is asked about the next folder.
const PAUSE: Duration = Duration::from_millis(120);

/// What the address is for.
pub(crate) enum Purpose {
    Open,
    Download,
    /// Gets the path for a text.
    Save(oneshot::Sender<String>),
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// The folder that is shown.
    Here,
    Up,
    Folder(String),
    File(String),
    /// Save with the name that was typed.
    New(String),
}

/// The real path of a folder and the names in it, or why they are not known.
type Looked = Result<(String, Vec<String>), String>;

/// The address in an open list, and what is known about the folders on the way.
pub(crate) struct Address {
    purpose: Purpose,
    connection: Arc<Connection>,
    /// Where addresses start that do not say it.
    base: String,
    typed: String,
    known: HashMap<String, Looked>,
    rows: Vec<Row>,
    /// The folder that the host is asked about.
    looking: Option<(String, Task<()>)>,
    /// The folder was chosen and not typed, so nothing more will come.
    is_chosen: bool,
}

impl Address {
    /// The folder of the address, and the start of a name in it.
    fn place(&self) -> (String, String) {
        place(&self.base, &self.typed)
    }

    fn real_folder(&self) -> String {
        let folder = self.place().0;
        match self.known.get(&folder) {
            Some(Ok((real, _))) => real.clone(),
            _ => folder,
        }
    }
}

fn place(base: &str, typed: &str) -> (String, String) {
    let typed = typed.trim();
    match typed.rsplit_once('/') {
        _ if typed == "~" => ("~".into(), String::new()),
        Some(("", name)) => ("/".into(), name.into()),
        Some((folder, name)) => (join(base, folder), name.into()),
        None => (base.into(), typed.into()),
    }
}

/// An address that starts again inside of another one, as when one is pasted behind what is there.
fn restarted(typed: &str) -> Option<&str> {
    let root = typed.rfind("//").map(|at| at + 1);
    let home = typed.rfind("/~/").map(|at| at + 1);
    root.max(home).map(|at| &typed[at..])
}

fn with_slash(folder: &str) -> String {
    format!("{}/", folder.trim_end_matches('/'))
}

/// What fits the start of a name: the same name first, then those that start with it, then those that have it.
fn matching(names: &[String], wanted: &str, shows_hidden: bool) -> Vec<Row> {
    let lower = wanted.to_lowercase();
    let rank = |name: &str| {
        let (bare, small) = (name.trim_end_matches('/'), name.to_lowercase());
        match () {
            _ if bare == wanted => Some(0),
            _ if small.starts_with(&lower) => Some(1),
            _ => small.contains(&lower).then_some(2),
        }
    };
    let names = names.iter().filter(|name| shows_hidden || wanted.starts_with('.') || !is_hidden(name));
    let mut found: Vec<_> = names.filter_map(|name| Some((rank(name)?, name))).collect();
    // Keeps the order of the names otherwise, with folders first.
    found.sort_by_key(|(rank, _)| *rank);
    let row = |name: &String| match name.strip_suffix('/') {
        Some(folder) => Row::Folder(folder.into()),
        None => Row::File(name.clone()),
    };
    found.into_iter().map(|(_, name)| row(name)).collect()
}

fn rows(purpose: &Purpose, looked: Option<&Looked>, wanted: &str, shows_hidden: bool) -> Vec<Row> {
    let mut rows = vec![];
    let is_save = matches!(purpose, Purpose::Save(_));
    let names = match looked {
        Some(Ok((folder, names))) => {
            if wanted.is_empty() && !is_save {
                rows.push(Row::Here);
            }
            if folder != "/" && (wanted.is_empty() || wanted == "..") {
                rows.push(Row::Up);
            }
            matching(names, wanted, shows_hidden)
        }
        _ => vec![],
    };
    let is_folder = names.first() == Some(&Row::Folder(wanted.into()));
    if is_save && !is_folder && !["", ".", ".."].contains(&wanted) {
        rows.push(Row::New(wanted.into()));
    }
    rows.extend(names);
    rows
}

impl Workspace {
    /// Shows a folder of the host. Does nothing while working on this computer.
    pub(crate) fn browse(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_for_address(folder, Purpose::Open, window, cx);
    }

    fn ask_for_address(
        &mut self,
        folder: String,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(connection) = self.connection() {
            self.ask_on(connection, folder, purpose, window, cx);
        }
    }

    /// Asks for something to download from the host.
    pub(crate) fn choose_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_for_address(self.remote_folder().to_owned(), Purpose::Download, window, cx);
    }

    /// Asks where on a host to save. Closing the list drops the sender.
    pub(crate) fn ask_where_on_host(
        &mut self,
        connection: Arc<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<String> {
        let (sender, receiver) = oneshot::channel();
        self.ask_on(connection, self.remote_folder().to_owned(), Purpose::Save(sender), window, cx);
        receiver
    }

    fn ask_on(
        &mut self,
        connection: Arc<Connection>,
        folder: String,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = if folder.is_empty() { "~".to_owned() } else { folder };
        let (title, enter) = match purpose {
            Purpose::Open => (format!("Open a file or folder on {}", connection.host), "Enter opens"),
            Purpose::Download => {
                (format!("Download a file or folder from {}", connection.host), "Enter chooses")
            }
            Purpose::Save(_) => (format!("Save on {}", connection.host), "Enter saves"),
        };
        let hint = format!("{enter} · Tab completes · // or ~/ starts a new address");
        let view = cx.new(|cx| Picker::for_address(&title, &hint, cx));
        let typed = with_slash(&folder);
        let address = Address {
            purpose,
            connection,
            base: folder,
            typed: typed.clone(),
            known: HashMap::new(),
            rows: vec![],
            looking: None,
            is_chosen: true,
        };
        self.pick(view.clone(), Picking::Address(Box::new(address)), window, cx);
        view.update(cx, |view, cx| view.fill(&typed, typed.len()..typed.len(), cx));
        self.show_address(&view, cx);
    }

    fn address(&mut self, view: &Entity<Picker>) -> Option<&mut Address> {
        match &mut self.picker {
            Some(OpenPicker { view: open, picking: Picking::Address(address), .. }) if open == view => {
                Some(address)
            }
            _ => None,
        }
    }

    /// Does what an event in the list means for an address. Returns whether that was all, and the list stays.
    pub(super) fn address_event(
        &mut self,
        view: &Entity<Picker>,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(address) = self.address(view) else { return false };
        match event {
            PickerEvent::Typed(text) => {
                if let Some(text) = restarted(text) {
                    let end = text.len();
                    view.update(cx, |view, cx| view.fill(text, end..end, cx));
                } else if address.typed != *text {
                    address.typed = text.clone();
                    address.is_chosen = false;
                    self.show_address(view, cx);
                }
                true
            }
            PickerEvent::Completed(index) | PickerEvent::Confirmed(Some(index), _) => {
                let completes = matches!(event, PickerEvent::Completed(_));
                let folder = address.place().0;
                let text = match address.rows.get(*index) {
                    Some(Row::Folder(name)) => with_slash(&join(&folder, name)),
                    Some(Row::Up) => with_slash(folder_of(&address.real_folder())),
                    // Saving over a file needs its name first, and then another Enter.
                    Some(Row::File(name)) if completes || matches!(address.purpose, Purpose::Save(_)) => {
                        join(&folder, name)
                    }
                    _ => return completes,
                };
                address.typed = text.clone();
                address.is_chosen = true;
                view.update(cx, |view, cx| view.fill(&text, text.len()..text.len(), cx));
                window.focus(&view.focus_handle(cx), cx);
                self.show_address(view, cx);
                true
            }
            _ => false,
        }
    }

    /// Offers what fits the address, and asks the host if that is not known yet.
    fn show_address(&mut self, view: &Entity<Picker>, cx: &mut Context<Self>) {
        let shows_hidden = self.shows_hidden_files();
        let Some(address) = self.address(view) else { return };
        let (folder, name) = address.place();
        if address.known.contains_key(&folder) {
            address.looking = None;
        } else if address.looking.as_ref().is_none_or(|(other, _)| *other != folder) {
            let (connection, wanted, view) = (address.connection.clone(), folder.clone(), view.clone());
            let pause = (!address.is_chosen).then(|| cx.background_executor().timer(PAUSE));
            let task = cx.spawn(async move |this, cx| {
                if let Some(pause) = pause {
                    pause.await;
                }
                let asked = wanted.clone();
                let looked = cx.background_spawn(async move { connection.look_into(&asked) }).await;
                let _ = this.update(cx, |this, cx| {
                    let lost = looked.as_ref().err().filter(|e| **e == SshError::NeedsLogin).cloned();
                    let Some(address) = this.address(&view) else { return };
                    address.looking = None;
                    let looked = looked.map_err(|error| format!("Cannot look into {wanted}: {error}"));
                    address.known.insert(wanted, looked);
                    if let Some(error) = lost {
                        this.remote_error("Cannot show the folder", &error, cx);
                    }
                    this.show_address(&view, cx);
                });
            });
            address.looking = Some((folder.clone(), task));
        }
        let looked = address.known.get(&folder);
        address.rows = rows(&address.purpose, looked, &name, shows_hidden);
        // Only if the address does not say it, such as behind a link.
        let real = Some(address.real_folder()).filter(|real| *real != folder).unwrap_or_default();
        let empty = match (looked, &address.purpose) {
            (None, _) => "Looking…".to_owned(),
            (Some(Err(error)), _) => error.clone(),
            (_, Purpose::Open) => format!("Nothing here is called {name}. Press Enter to start a new file"),
            (_, Purpose::Download) => format!("Nothing here is called {name}"),
            (_, Purpose::Save(_)) => "Type a name for the file".to_owned(),
        };
        let here = if matches!(address.purpose, Purpose::Open) { "Open" } else { "Download" };
        let of_folder = |item: PickerItem| item.with_icon(icons::FOLDER, theme::accent());
        let of_file = |item: PickerItem, name: &str| {
            let (drawing, color) = icons::of_file(name.as_ref());
            item.with_icon(drawing, color)
        };
        let item = |row: &Row| match row {
            Row::Here => PickerItem::new(format!("{here} this folder"), real.clone())
                .with_icon(icons::OPEN_FOLDER, theme::accent()),
            Row::Up => of_folder(PickerItem::new("../", "")),
            Row::Folder(name) => of_folder(PickerItem::new(format!("{name}/"), "")),
            Row::File(name) => of_file(PickerItem::new(name.clone(), ""), name),
            Row::New(name) => of_file(PickerItem::new(format!("Save as {name}"), real.clone()), name),
        };
        let items = address.rows.iter().map(item).collect();
        view.update(cx, |view, cx| view.show(items, &empty, cx));
    }

    /// Does what an address was typed or chosen for.
    pub(super) fn picked_address(
        &mut self,
        address: Address,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (folder, name) = address.place();
        let row = index.and_then(|index| address.rows.get(index)).cloned();
        let path = match &row {
            Some(Row::File(name) | Row::New(name)) => join(&folder, name),
            Some(_) => address.real_folder(),
            None if name.is_empty() => folder,
            None => join(&folder, &name),
        };
        match address.purpose {
            Purpose::Open if row == Some(Row::Here) => self.work_in_remote(path, window, cx),
            Purpose::Open => self.open_remote(path, window, cx),
            Purpose::Download => self.ask_where_to_download(address.connection, path, window, cx),
            Purpose::Save(sender) => {
                if !name.is_empty() {
                    let _ = sender.send(path);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_have_a_folder_and_the_start_of_a_name() {
        let of = |typed| {
            let (folder, name) = place("/home/me", typed);
            format!("{folder} | {name}")
        };
        assert_eq!(of("/srv/ww"), "/srv | ww");
        assert_eq!(of("/srv/www/"), "/srv/www | ");
        assert_eq!(of("/s"), "/ | s");
        assert_eq!(of("src/ma"), "/home/me/src | ma");
        assert_eq!((of("src"), of("")), ("/home/me | src".into(), "/home/me | ".into()));
        assert_eq!((of("~"), of("~/a/b")), ("~ | ".into(), "~/a | b".into()));
    }

    #[test]
    fn an_address_behind_another_one_counts_alone() {
        assert_eq!(restarted("/home/me//srv/www"), Some("/srv/www"));
        assert_eq!(restarted("/home/me/~/a"), Some("~/a"));
        assert_eq!(restarted("/home/me/a~/b"), None);
        assert_eq!(restarted("/"), None);
    }

    #[test]
    fn what_fits_best_is_offered_first() {
        let names = ["mysrc/", "src/", "src-old/", ".ssh/", "a.src", "src.rs"].map(str::to_owned).to_vec();
        let looked = Ok(("/x".to_owned(), names));
        let of = |purpose: &Purpose, wanted: &str| rows(purpose, Some(&looked), wanted, false);
        let folder = |name: &str| Row::Folder(name.into());
        let file = |name: &str| Row::File(name.into());
        let all = [folder("src"), folder("src-old"), file("src.rs"), folder("mysrc"), file("a.src")];
        assert_eq!(of(&Purpose::Open, "src"), all);
        assert_eq!(of(&Purpose::Open, "")[..3], [Row::Here, Row::Up, folder("mysrc")]);
        assert_eq!(of(&Purpose::Open, ".s"), [folder(".ssh"), file("a.src")]);
        let save = Purpose::Save(oneshot::channel().0);
        assert_eq!(of(&save, "src.")[0], Row::New("src.".into()), "a new name counts as it is");
        assert_eq!(of(&save, "src")[0], folder("src"), "a folder cannot be replaced by a text");
    }
}
