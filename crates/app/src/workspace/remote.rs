//! Working on another computer: its files in tabs, its folders in the lists, its shell in the terminal.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use extension::Known;
use futures::{
    channel::oneshot,
    future::{self, Either},
};
use gpui::{AppContext, AsyncWindowContext, Context, Task, WeakEntity, Window};

use crate::{
    commands::*,
    hosts::{self, Host, PasswordSource},
    picker::{Picker, PickerItem},
    problem::Severity,
    ssh::{self, Connection, Opened, RemoteFile, SshError, folder_of, join},
    tree::{Root, is_hidden},
    viewer::Fetch,
    workspace::extensions::{Copy, Origin, Then},
    workspace::{NoticeAction, Picking, Place, TabId, Workspace, name},
};

pub(crate) struct Remote {
    /// The computer that the window works on, unless it is this one.
    connection: Option<Arc<Connection>>,
    /// Where files are looked for there.
    folder: String,
    /// The host being connected to. Dropping the task gives up.
    connecting: Option<(String, Task<()>)>,
    /// What takes a while, such as files that have to arrive.
    busy: Vec<String>,
    program: PathBuf,
    config: Option<PathBuf>,
    /// The file with saved hosts, and the program that gets passwords from it.
    saved: Option<PasswordSource>,
}

impl Default for Remote {
    fn default() -> Self {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        Remote {
            connection: None,
            folder: String::new(),
            connecting: None,
            busy: vec![],
            program: "ssh".into(),
            config: home.map(|h| PathBuf::from(h).join(".ssh/config")),
            saved: None,
        }
    }
}

impl Workspace {
    /// Uses another `ssh` program and configuration.
    pub fn use_ssh(&mut self, program: PathBuf, config: PathBuf) {
        self.remote.program = program;
        self.remote.config = Some(config);
    }

    /// Keeps hosts in this file. `program` is this editor, which `ssh` starts to get a saved password.
    pub fn use_hosts(&mut self, file: PathBuf, program: PathBuf) {
        self.remote.saved = Some(PasswordSource { file, program });
    }

    /// The hosts that were saved. A mistake in the file is shown.
    fn saved_hosts(&mut self, cx: &mut Context<Self>) -> Vec<Host> {
        let Some(PasswordSource { file, .. }) = self.remote.saved.clone() else { return vec![] };
        hosts::read(&file).unwrap_or_else(|error| {
            let text = format!("Cannot use the saved hosts in {}: {error}", file.display());
            self.notify(Severity::Warning, text, NoticeAction::None, cx);
            vec![]
        })
    }

    /// Copies hosts from the ssh configuration to the file with the saved ones, where they can be changed.
    /// A mistake in that file is shown when it is read.
    fn import_hosts(&self) {
        let (Some(saved), Some(config)) = (&self.remote.saved, &self.remote.config) else { return };
        let known: Vec<_> =
            ssh::known_hosts(config).iter().map(|name| ssh::known_host(config, name)).collect();
        let _ = hosts::import(&saved.file, &known);
    }

    /// Opens the file with the saved hosts, where this one is.
    pub(crate) fn edit_hosts(&mut self, name: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.import_hosts();
        let Some(PasswordSource { file, .. }) = self.remote.saved.clone() else { return };
        if let Err(error) = hosts::create(&file) {
            let text = format!("Cannot create {}: {error}", file.display());
            return self.notify(Severity::Error, text, NoticeAction::None, cx);
        }
        self.open_path(&file, window, cx);
        // A tab from before may not have the hosts that were added since.
        if self.is_private() && !self.is_dirty() {
            self.revert(&Revert, window, cx);
        }
        let text = self.editor().read(cx).text();
        if let Some(line) = name.and_then(|name| hosts::line_of(&text, name)) {
            self.editor().update(cx, |view, cx| {
                view.update(cx, |editor| {
                    editor.go_to_line(line, 0);
                    vec![]
                })
            });
        }
    }

    /// Adds a host to the file, and goes there to fill it in.
    pub(crate) fn add_host(&mut self, _: &AddHost, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PasswordSource { file, .. }) = self.remote.saved.clone() else { return };
        self.import_hosts();
        if file.exists() {
            self.open_path(&file, window, cx);
            if self.is_private() && self.is_dirty() {
                let text = "Save the changes in this file first. Then a host can be added".to_owned();
                return self.notify(Severity::Warning, text, NoticeAction::None, cx);
            }
        }
        match hosts::add_example(&file) {
            Ok(name) => self.edit_hosts(Some(&name), window, cx),
            Err(error) => {
                let text = format!("Cannot add a host to {}: {error}", file.display());
                self.notify(Severity::Error, text, NoticeAction::None, cx);
            }
        }
    }

    pub(crate) fn save_host(&mut self, host: &str, cx: &mut Context<Self>) {
        let Some(PasswordSource { file, .. }) = &self.remote.saved else { return };
        let (severity, text) = match hosts::add(file, host) {
            Ok(()) => (Severity::Info, format!("{host} was saved. Remote > Edit SSH Hosts changes it")),
            Err(error) => (Severity::Error, format!("{host} was not saved: {error}")),
        };
        self.notify(severity, text, NoticeAction::None, cx);
    }

    /// Whether the active file may hold passwords, which no model should get.
    pub(crate) fn is_private(&self) -> bool {
        let saved = self.remote.saved.as_ref().and_then(|s| s.file.canonicalize().ok());
        saved.is_some() && saved.as_deref() == self.active_path()
    }

    /// The host that the window works on, unless it is this computer.
    pub fn remote_host(&self) -> Option<&str> {
        self.remote.connection.as_ref().map(|c| c.host.as_str())
    }

    pub(crate) fn remote_status(&self) -> Option<String> {
        if let (None, Some(what)) = (&self.remote.connecting, self.remote.busy.last()) {
            return Some(what.clone());
        }
        match (&self.remote.connecting, self.remote_host()) {
            (Some((host, _)), _) => Some(format!("Connecting to {host}…")),
            (None, Some(host)) => Some(format!("SSH: {host}")),
            (None, None) => None,
        }
    }

    /// The folder on the host that the window works in.
    pub(crate) fn remote_root(&self) -> Option<Root> {
        self.remote.connection.clone().map(|c| Root::Remote(c, self.remote.folder.clone()))
    }

    /// The command for a terminal on the host.
    pub(crate) fn remote_shell(&self) -> Option<Vec<String>> {
        self.remote.connection.as_ref().map(|c| c.shell(Some(&self.remote.folder)))
    }

    pub(crate) fn choose_host(&mut self, _: &ConnectToHost, window: &mut Window, cx: &mut Context<Self>) {
        self.import_hosts();
        let (hosts, mut items): (Vec<_>, Vec<_>) = match self.remote.saved {
            Some(_) => {
                let saved = self.saved_hosts(cx).into_iter();
                saved
                    .map(|h| (h.name.clone(), PickerItem::new(h.name.clone(), h.detail()).editable()))
                    .unzip()
            }
            None => {
                let known = self.remote.config.as_deref().map(ssh::known_hosts).unwrap_or_default();
                known.into_iter().map(|name| (name.clone(), PickerItem::new(name, ""))).unzip()
            }
        };
        if let Some(PasswordSource { file, .. }) = &self.remote.saved {
            items.push(PickerItem::new("Add a host…", ""));
            items.push(PickerItem::new("Edit all hosts", file.display().to_string()));
        }
        let hint = "Connect to a host, such as user@example.com";
        let view = cx.new(|cx| Picker::new(hint, "Press Enter to connect", items, cx));
        self.pick(view, Picking::Host(hosts), window, cx);
    }

    pub(crate) fn connect(&mut self, host: &str, window: &mut Window, cx: &mut Context<Self>) {
        let host = host.trim();
        if host.is_empty() {
            return;
        }
        let all = self.saved_hosts(cx);
        let saved = all.iter().find(|h| h.name == host).cloned();
        let known = self.remote.config.as_deref().map(ssh::known_hosts).unwrap_or_default();
        let is_new = saved.is_none() && self.remote.saved.is_some() && !known.iter().any(|h| h == host);
        let mut target = saved.unwrap_or_else(|| Host::typed(host));
        target.resolve_jumps(&all);
        // Going to the same host again, such as for another folder, needs no other login.
        let current = self.remote.connection.clone().filter(|c| c.is_for(&target));
        let mut connection = match Connection::new(&self.remote.program, target, self.remote.saved.clone()) {
            Ok(connection) => Arc::new(connection),
            Err(error) => return self.remote_error("Cannot connect", &error, cx),
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let mut is_open = false;
            if let Some(current) = current {
                let c = current.clone();
                is_open = executor.spawn(async move { c.is_open() }).await;
                if is_open {
                    connection = current;
                }
            }
            let c = connection.clone();
            let mut result = executor.spawn(async move { c.connect() }).await;
            if result == Err(SshError::NeedsLogin) && cfg!(unix) {
                // ssh itself asks for the password or about a new host, in a terminal.
                let shell = connection.shell(None);
                let terminal = this.update_in(cx, |this, window, cx| {
                    let text = format!(
                        "{} asks for something. Answer in the terminal; Ctrl+click opens links",
                        connection.host
                    );
                    this.notify(Severity::Info, text, NoticeAction::Login, cx);
                    this.start_terminal(Some(shell), window, cx)
                });
                let Ok(Some(terminal)) = terminal else { return };
                loop {
                    executor.timer(Duration::from_millis(300)).await;
                    let c = connection.clone();
                    if executor.spawn(async move { c.is_open() }).await {
                        break;
                    }
                    let waiting = this.update(cx, |this, cx| {
                        let open = this.has_terminal(&terminal);
                        if !open {
                            this.remote.connecting = None;
                            this.login_over();
                            // The terminal is gone, and with it the reason that ssh gave.
                            let screen = terminal.read(cx).screen_text();
                            let reason = ssh::reason(&screen).unwrap_or("The login ended");
                            let text = format!("Not connected to {}: {reason}", connection.host);
                            let again = NoticeAction::Reconnect(connection.host.clone());
                            this.notify(Severity::Error, text, again, cx);
                        }
                        open
                    });
                    if !waiting.unwrap_or(false) {
                        return;
                    }
                }
                let c = connection.clone();
                result = executor.spawn(async move { c.logged_in() }).await;
            }
            // The folder that was saved with the host, by its real path.
            let mut first = None;
            if let (Ok(_), Some(folder)) = (&result, connection.first_folder()) {
                let (c, folder) = (connection.clone(), folder.to_owned());
                first = Some(executor.spawn(async move { c.list(&folder) }).await.map(|(path, _)| path));
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.remote.connecting = None;
                this.login_over();
                match result {
                    Ok(home) => {
                        // After a lost connection, work goes on where it was.
                        let again = this.use_connection(&connection) && !is_open;
                        let same = this.remote_host() == Some(&connection.host);
                        this.remote.connection = Some(connection);
                        if !same {
                            this.remote.folder = home.clone();
                        }
                        let opens = matches!((&first, same), (Some(Ok(_)), false));
                        match first {
                            Some(Ok(folder)) if !same => this.remote.folder = folder,
                            Some(Err(error)) => this.remote_error("Cannot open the saved folder", &error, cx),
                            _ => {}
                        }
                        if is_new && !same {
                            let host = this.remote_host().unwrap_or_default().to_owned();
                            let text = format!("Save {host} for the next time?");
                            this.notify(Severity::Info, text, NoticeAction::SaveHost(host), cx);
                        }
                        this.update_tree(cx);
                        if opens && !again {
                            this.show_tree(window, cx);
                        } else if !again {
                            this.browse(this.remote.folder.clone(), window, cx);
                        }
                    }
                    Err(error) => {
                        this.remote_error(&format!("Cannot connect to {}", connection.host), &error, cx)
                    }
                }
                cx.notify();
            });
        });
        self.remote.connecting = Some((host.to_owned(), task));
        cx.notify();
    }

    pub(crate) fn remote_error(&mut self, what: &str, error: &SshError, cx: &mut Context<Self>) {
        let action = match (error, self.remote_host()) {
            (SshError::NeedsLogin, Some(host)) => NoticeAction::Reconnect(host.to_owned()),
            _ => NoticeAction::None,
        };
        self.notify(Severity::Error, format!("{what}: {error}"), action, cx);
    }

    fn disconnect(&mut self, _: &Disconnect, _: &mut Window, cx: &mut Context<Self>) {
        self.remote.connecting = None;
        // Tabs with files from there stay, so nothing unsaved is lost.
        if let Some(connection) = self.remote.connection.take() {
            cx.background_spawn(async move { connection.close() }).detach();
        }
        self.update_tree(cx);
        cx.notify();
    }

    pub(crate) fn browse_host(&mut self, _: &BrowseHost, window: &mut Window, cx: &mut Context<Self>) {
        self.browse(self.remote.folder.clone(), window, cx);
    }

    /// Shows a folder of the host. Does nothing while working on this computer.
    pub(crate) fn browse(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connection) = self.remote.connection.clone() else { return };
        let hint = format!("Open a file or folder on {}, now in {folder}", connection.host);
        let view = cx.new(|cx| Picker::new(&hint, "Looking…", vec![], cx));
        self.pick(view.clone(), Picking::RemoteFolder(folder.clone(), vec![]), window, cx);
        let list = cx.background_spawn(async move { connection.list(&folder) });
        cx.spawn(async move |this, cx| {
            let list = list.await;
            let _ = this.update(cx, |this, cx| match list {
                Ok((folder, mut names)) => {
                    names.retain(|n| this.shows_hidden_files() || !is_hidden(n));
                    names.splice(0..0, [".".to_owned(), "../".to_owned()]);
                    let item = |n: &String| match n.as_str() {
                        "." => PickerItem::new("Open this folder", folder.clone()),
                        _ => PickerItem::new(n.clone(), ""),
                    };
                    let items = names.iter().map(item).collect();
                    if this.set_picking(&view, Picking::RemoteFolder(folder, names)) {
                        view.update(cx, |v, cx| v.set_items(items, "Press Enter to open this path", cx));
                    }
                }
                Err(error) => this.remote_error("Cannot show the folder", &error, cx),
            });
        })
        .detach();
    }

    pub(crate) fn picked_in_folder(
        &mut self,
        folder: String,
        name: Option<String>,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match name.as_deref() {
            Some(".") => {
                self.remote.folder = folder;
                self.show_tree(window, cx);
            }
            Some(name) => self.open_remote(join(&folder, name), window, cx),
            None if !typed.trim().is_empty() => self.open_remote(join(&folder, typed.trim()), window, cx),
            None => {}
        }
    }

    pub(crate) fn go_to_remote_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connection) = self.remote.connection.clone() else { return };
        let folder = self.remote.folder.clone();
        let hint = format!("Open a file in {folder} on {}", connection.host);
        let view = cx.new(|cx| Picker::new(&hint, "Looking for files…", vec![], cx));
        self.pick(view.clone(), Picking::RemoteFolder(folder.clone(), vec![]), window, cx);
        let looking = folder.clone();
        let found = cx.background_spawn(async move { connection.files(&looking) });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| match found {
                Ok(files) => {
                    let items = files.iter().map(|f| PickerItem::new(f.clone(), "")).collect();
                    if this.set_picking(&view, Picking::RemoteFolder(folder, files)) {
                        view.update(cx, |v, cx| v.set_items(items, "Press Enter to open this path", cx));
                    }
                }
                Err(error) => this.remote_error("Cannot list the files", &error, cx),
            });
        })
        .detach();
    }

    pub(crate) fn open_remote(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connection) = self.remote.connection.clone() else { return };
        if let Some(known) = self.extension_for(Path::new(&path)) {
            return self.view_remote(known, connection, path, false, window, cx);
        }
        // What is open already needs no answer from the host.
        if let Some(file) = self.open_file_on(&connection.host, &path) {
            return self.show_opened(Place::Remote(file), "", window, cx);
        }
        let wanted = path.clone();
        let opening = cx.background_spawn(async move { connection.open(&wanted) });
        cx.spawn_in(window, async move |this, cx| {
            let opened = announced(&this, cx, &path, opening).await;
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok(Opened::Folder(folder)) => this.browse(folder, window, cx),
                Ok(Opened::File(file, text)) => this.show_opened(Place::Remote(file), &text, window, cx),
                Err(error) => this.remote_error(&format!("Cannot open {path}"), &error, cx),
            });
        })
        .detach();
    }

    pub(crate) fn remote_folder(&self) -> &str {
        if self.remote.folder.is_empty() { "~" } else { &self.remote.folder }
    }

    /// Shows a text on the host as an extension draws it.
    pub(crate) fn preview_remote(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connection) = self.remote.connection.clone() else { return };
        if let Some(known) = self.preview_for(Path::new(&path), cx) {
            self.view_remote(known, connection, path, false, window, cx);
        }
    }

    /// Copies a file from the host to show it with an extension.
    pub(crate) fn view_remote(
        &mut self,
        known: Known,
        connection: Arc<Connection>,
        path: String,
        is_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !known.is_usable() {
            let opens = known.manifest().is_some_and(|m| m.opens(Path::new(&path)));
            let then = if opens { Then::OpenRemote } else { Then::PreviewRemote };
            return self.offer_extension(&known, Path::new(&path), then(path.clone()), cx);
        }
        let (host, wanted) = (connection.host.clone(), path.clone());
        let reading = cx.background_spawn(async move {
            // Some files need others, such as each step of a simulation.
            let folder = folder_of(&wanted).to_owned();
            let beside = connection.list(&folder).map(|(_, names)| names).unwrap_or_default();
            let title = name(Path::new(&wanted));
            // One that an extension should start may not exist yet.
            let content = match connection.read(&wanted) {
                Err(_) if is_new && !beside.contains(&title) => vec![],
                content => content?,
            };
            let (copy, file) = Copy::new(&title, &content)?;
            let here = file.parent().unwrap_or(&file).to_owned();
            let fetch: Fetch = Arc::new(move |name| {
                let content = connection.read(&join(&folder, name)).map_err(|error| error.to_string())?;
                let to = here.join(name);
                std::fs::create_dir_all(to.parent().unwrap_or(&here))
                    .and_then(|()| std::fs::write(&to, content))
                    .map_err(|error| error.to_string())
            });
            Ok::<_, SshError>((copy, file, (beside, fetch)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = announced(&this, cx, &path, reading).await;
            let _ = this.update_in(cx, |this, window, cx| match read {
                Ok((copy, file, beside)) => {
                    let from = Origin { host, path, copy, beside };
                    this.show_viewed(&known, file, Some(from), window, cx);
                }
                Err(error) => this.remote_error(&format!("Cannot open {path}"), &error, cx),
            });
        })
        .detach();
    }

    /// Saves in the background. The result tells whether it worked. Failures are shown.
    pub(crate) fn write_remote(&mut self, id: TabId, overwrite: bool, cx: &mut Context<Self>) -> Task<bool> {
        let Some((file, snapshot)) = self.start_remote_save(id, cx) else { return Task::ready(false) };
        let text = snapshot.clone();
        let saving = cx.background_spawn(async move { file.save(&text, overwrite) });
        cx.spawn(async move |this, cx| {
            let result = saving.await;
            let saved = result.is_ok();
            let _ = this.update(cx, |this, cx| this.finish_remote_save(id, snapshot, result, cx));
            saved
        })
    }

    /// Asks for a path on the host and saves there.
    pub(crate) fn save_on_host(
        &mut self,
        id: TabId,
        connection: Arc<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let folder = if self.remote.folder.is_empty() { "~".into() } else { self.remote.folder.clone() };
        let hint = format!("Save on {} as, in {folder} or with a full path", connection.host);
        let (sender, receiver) = oneshot::channel();
        let view = cx.new(|cx| Picker::new(&hint, "", vec![], cx));
        self.pick(view, Picking::RemotePlace(sender), window, cx);
        cx.spawn(async move |this, cx| {
            // Closing the list drops the sender.
            let Ok(name) = receiver.await else { return false };
            let path = join(&folder, name.trim());
            let opened = cx.background_spawn(async move { connection.open(&path) }).await;
            let saving = this.update(cx, |this, cx| {
                let file: RemoteFile = match opened {
                    Ok(Opened::File(file, _)) => file.for_new_text(),
                    Ok(Opened::Folder(path)) => {
                        let error = SshError::Failed(format!("{path} is a folder"));
                        this.remote_error("Not saved", &error, cx);
                        return Task::ready(false);
                    }
                    Err(error) => {
                        this.remote_error("Not saved", &error, cx);
                        return Task::ready(false);
                    }
                };
                if this.move_to_remote(id, file, cx) {
                    this.write_remote(id, false, cx)
                } else {
                    Task::ready(false)
                }
            });
            match saving {
                Ok(saving) => saving.await,
                Err(_) => false,
            }
        })
    }

    /// Where a new text belongs, which is the host while connected to one.
    pub(crate) fn connection(&self) -> Option<Arc<Connection>> {
        self.remote.connection.clone()
    }

    pub(crate) fn is_connecting(&self) -> bool {
        self.remote.connecting.is_some()
    }

    pub(crate) fn remote_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::InteractiveElement;
        root.on_action(cx.listener(Self::choose_host))
            .on_action(cx.listener(Self::add_host))
            .on_action(cx.listener(|this, _: &EditHosts, window, cx| this.edit_hosts(None, window, cx)))
            .on_action(cx.listener(Self::browse_host))
            .on_action(cx.listener(Self::disconnect))
    }
}

/// Waits for a file. If that takes a while, the status bar says so.
async fn announced<T: 'static>(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
    path: &str,
    arriving: Task<T>,
) -> T {
    busy(this, cx, format!("Opening {}…", name(Path::new(path))), arriving).await
}

/// Waits for some work. If that takes a while, the status bar says what it is.
pub(super) async fn busy<T: 'static>(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
    what: String,
    work: Task<T>,
) -> T {
    let mut work = std::pin::pin!(work);
    let timer = cx.background_executor().timer(Duration::from_millis(250));
    if let Either::Left((done, _)) = future::select(work.as_mut(), timer).await {
        return done;
    }
    let _ = this.update(cx, |this, cx| {
        this.remote.busy.push(what.clone());
        cx.notify();
    });
    let done = work.await;
    let _ = this.update(cx, |this, cx| {
        if let Some(at) = this.remote.busy.iter().position(|other| *other == what) {
            this.remote.busy.remove(at);
        }
        cx.notify();
    });
    done
}
