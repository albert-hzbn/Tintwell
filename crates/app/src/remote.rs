//! Working on another computer: its files in tabs, its folders in the lists, its shell in the terminal.

use std::{path::PathBuf, sync::Arc, time::Duration};

use exthost::Severity;
use futures::channel::oneshot;
use gpui::{AppContext, Context, Task, Window};

use crate::{
    commands::*,
    picker::{Picker, PickerItem},
    ssh::{self, Connection, Opened, RemoteFile, SshError, join},
    workspace::{NoticeAction, Picking, Place, TabId, Workspace},
};

pub(crate) struct Remote {
    /// The computer that the window works on, unless it is this one.
    connection: Option<Arc<Connection>>,
    /// Where files are looked for there.
    folder: String,
    /// The host being connected to. Dropping the task gives up.
    connecting: Option<(String, Task<()>)>,
    program: PathBuf,
    config: Option<PathBuf>,
}

impl Default for Remote {
    fn default() -> Self {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        Remote {
            connection: None,
            folder: String::new(),
            connecting: None,
            program: "ssh".into(),
            config: home.map(|h| PathBuf::from(h).join(".ssh/config")),
        }
    }
}

impl Workspace {
    /// Uses another `ssh` program and configuration.
    pub fn use_ssh(&mut self, program: PathBuf, config: PathBuf) {
        self.remote.program = program;
        self.remote.config = Some(config);
    }

    /// The host that the window works on, unless it is this computer.
    pub fn remote_host(&self) -> Option<&str> {
        self.remote.connection.as_ref().map(|c| c.host.as_str())
    }

    pub(crate) fn remote_status(&self) -> Option<String> {
        match (&self.remote.connecting, self.remote_host()) {
            (Some((host, _)), _) => Some(format!("Connecting to {host}…")),
            (None, Some(host)) => Some(format!("SSH: {host}")),
            (None, None) => None,
        }
    }

    /// The command for a terminal on the host.
    pub(crate) fn remote_shell(&self) -> Option<Vec<String>> {
        self.remote.connection.as_ref().map(|c| c.shell(Some(&self.remote.folder)))
    }

    pub(crate) fn choose_host(&mut self, _: &ConnectToHost, window: &mut Window, cx: &mut Context<Self>) {
        let hosts = self.remote.config.as_deref().map(ssh::known_hosts).unwrap_or_default();
        let items = hosts.iter().map(|h| PickerItem::new(h.clone(), "")).collect();
        let hint = "Connect to a host, such as user@example.com";
        let view = cx.new(|cx| Picker::new(hint, "Press Enter to connect", items, cx));
        self.pick(view, Picking::Host(hosts), window, cx);
    }

    pub(crate) fn connect(&mut self, host: &str, window: &mut Window, cx: &mut Context<Self>) {
        let host = host.trim();
        if host.is_empty() {
            return;
        }
        let connection = match Connection::new(&self.remote.program, host) {
            Ok(connection) => Arc::new(connection),
            Err(error) => return self.remote_error("Cannot connect", &error, cx),
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let attempt = |c: &Arc<Connection>| {
                let c = c.clone();
                executor.spawn(async move { c.connect() })
            };
            let mut result = attempt(&connection).await;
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
                            cx.notify();
                        }
                        open
                    });
                    if !waiting.unwrap_or(false) {
                        return;
                    }
                }
                result = attempt(&connection).await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.remote.connecting = None;
                this.login_over();
                match result {
                    Ok(home) => {
                        // After a lost connection, work goes on where it was.
                        let again = this.use_connection(&connection);
                        let same = this.remote_host() == Some(&connection.host);
                        this.remote.connection = Some(connection);
                        if !same {
                            this.remote.folder = home.clone();
                        }
                        if !again {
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

    fn remote_error(&mut self, what: &str, error: &SshError, cx: &mut Context<Self>) {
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
                    names.splice(0..0, [".".to_owned(), "../".to_owned()]);
                    let item = |n: &String| match n.as_str() {
                        "." => PickerItem::new("Use this folder", folder.clone()),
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
                self.go_to_remote_file(window, cx);
                cx.notify();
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
        let wanted = path.clone();
        let opening = cx.background_spawn(async move { connection.open(&wanted) });
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok(Opened::Folder(folder)) => this.browse(folder, window, cx),
                Ok(Opened::File(file, text)) => this.show_opened(Place::Remote(file), &text, window, cx),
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
            .on_action(cx.listener(Self::browse_host))
            .on_action(cx.listener(Self::disconnect))
    }
}
