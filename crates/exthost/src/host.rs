use std::{
    collections::{BTreeMap, HashMap},
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};
use text::{Change, Edit, Snapshot, Utf16Position};

use crate::{
    Arg, Connection, Event, Extension, PendingCall, RpcError, configuration,
    document::Document,
    files::Files,
    frame::FrameKind,
    protocol::{self, ext_host},
    services::{DocumentEdits, EditRequest, EditTarget, Services, State, selects},
    uri,
};

const START_TIMEOUT: Duration = Duration::from_secs(15);
/// The host gives extensions 5 seconds to shut down.
const STOP_TIMEOUT: Duration = Duration::from_secs(6);

const HOST_READY: u8 = 2;
const HOST_INITIALIZED: u8 = 1;
const HOST_TERMINATE: u8 = 3;

pub struct Config {
    /// The Node executable.
    pub node: PathBuf,
    /// `exthost.mjs`, built by tools/exthost.
    pub script: PathBuf,
    /// Where extensions keep state and logs.
    pub data: PathBuf,
    pub workspace: Option<PathBuf>,
    pub extensions: Vec<Extension>,
    /// User settings with dotted keys, as in settings.json.
    pub settings: Map<String, Value>,
}

#[derive(Debug)]
pub enum StartError {
    Io(io::Error),
    Exited(std::process::ExitStatus),
    TimedOut,
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Io(e) => write!(f, "could not start the extension host: {e}"),
            StartError::Exited(status) => write!(f, "the extension host exited early: {status}"),
            StartError::TimedOut => f.write_str("the extension host did not start in time"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<io::Error> for StartError {
    fn from(error: io::Error) -> Self {
        StartError::Io(error)
    }
}

/// A running extension host and the documents it can see.
pub struct ExtensionHost {
    child: Child,
    services: Services,
    documents: HashMap<PathBuf, Document>,
    /// Open files in tab order.
    tabs: Vec<PathBuf>,
    active: Option<ActiveEditor>,
    editors_created: u64,
}

struct ActiveEditor {
    id: String,
    path: PathBuf,
}

impl ExtensionHost {
    pub fn start(config: Config) -> Result<(ExtensionHost, Receiver<Event>), StartError> {
        fs::create_dir_all(&config.data)?;
        let socket = Socket::bind()?;
        let mut child = Command::new(&config.node)
            .arg(&config.script)
            .env("VSCODE_EXTHOST_IPC_HOOK", &socket.path)
            .stdin(Stdio::null())
            // Anything an extension prints would otherwise land in the user's terminal.
            .stdout(log_file(&config.data, "stdout.log")?)
            .stderr(log_file(&config.data, "stderr.log")?)
            .spawn()?;
        let stream = match socket.accept(&mut child) {
            Ok(stream) => stream,
            Err(error) => {
                stop(&mut child, Duration::ZERO);
                return Err(error);
            }
        };

        let connection = Connection::new(stream.try_clone()?);
        let (events, receiver) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        let services = Services { state, events, connection: connection.clone(), files: Files::new() };
        let (initialized, ready) = mpsc::channel();
        let data = init_data(&config).to_string().into_bytes();
        let handshake = move |connection: &Connection, message: &[u8]| match message {
            [HOST_READY] => {
                connection.send_frame(FrameKind::Regular, data.clone());
                false
            }
            [HOST_INITIALIZED] => initialized.send(()).is_ok(),
            _ => false,
        };
        connection.listen(stream, handshake, services.clone());
        let mut host = ExtensionHost {
            child,
            services,
            documents: HashMap::new(),
            tabs: vec![],
            active: None,
            editors_created: 0,
        };
        if ready.recv_timeout(START_TIMEOUT).is_err() {
            return Err(match host.child.try_wait()? {
                Some(status) => StartError::Exited(status),
                None => StartError::TimedOut,
            });
        }

        // The host holds extensions back until it has these.
        let settings = configuration::initial_data(&config.extensions, &config.settings);
        host.tell(ext_host::EXT_HOST_CONFIGURATION, "$initializeConfiguration", vec![settings.into()]);
        let file =
            json!({ "$mid": 1, "scheme": "file", "authority": "", "path": "/", "query": "", "fragment": "" });
        host.tell(
            ext_host::EXT_HOST_FILE_SYSTEM_INFO,
            "$acceptProviderInfos",
            vec![file.into(), FILE_CAPABILITIES.into()],
        );
        host.tell(
            ext_host::EXT_HOST_WORKSPACE,
            "$initializeWorkspace",
            vec![workspace(&config).into(), EDITOR_MODE.into(), true.into()],
        );
        Ok((host, receiver))
    }

    pub fn connection(&self) -> &Connection {
        &self.services.connection
    }

    pub fn process_id(&self) -> u32 {
        self.child.id()
    }

    fn tell(&self, service: protocol::Service, method: &str, args: Vec<Arg>) {
        drop(self.connection().call(service, method, args));
    }

    /// Starts extensions waiting for an event such as `onLanguage:rust`.
    pub fn activate_by_event(&self, event: &str) -> PendingCall {
        let args = vec![event.into(), 0.into()];
        self.connection().call(ext_host::EXT_HOST_EXTENSION_SERVICE, "$activateByEvent", args)
    }

    pub fn commands(&self) -> Vec<String> {
        self.services.state().commands.clone()
    }

    /// Runs an extension's command, activating the extension first if needed.
    pub fn execute_command(&self, id: &str, args: &[Value], timeout: Duration) -> Result<Value, RpcError> {
        let start = Instant::now();
        if !self.services.state().commands.iter().any(|c| c == id) {
            self.activate_by_event(&format!("onCommand:{id}")).wait(timeout)?;
        }
        let (sender, outcome) = mpsc::channel();
        self.services.execute(id, args, move |result| {
            let _ = sender.send(result);
        });
        let left = timeout.saturating_sub(start.elapsed());
        let result = outcome.recv_timeout(left).map_err(|_| RpcError::TimedOut)?;
        result.map(|value| value.json().clone())
    }

    /// Opens a document in a new tab and makes it the active editor.
    pub fn open(&mut self, path: &Path, language: &str, snapshot: Snapshot) {
        let document = Document { path: path.into(), language: language.into(), snapshot, dirty: false };
        let added = json!([document.added()]);
        self.documents.insert(path.into(), document);
        self.tabs.retain(|p| p != path);
        self.tabs.push(path.into());
        self.show(Some(path), json!({ "addedDocuments": added }));
        drop(self.activate_by_event(&format!("onLanguage:{language}")));
    }

    /// Makes an open document the active editor.
    pub fn activate(&mut self, path: &Path) {
        if self.documents.contains_key(path) {
            self.show(Some(path), json!({}));
        }
    }

    /// Closes a document. If it was active, the last remaining tab becomes active.
    pub fn close(&mut self, path: &Path) {
        let Some(document) = self.documents.remove(path) else { return };
        self.tabs.retain(|p| p != path);
        let current = self.active.as_ref().map(|a| a.path.clone()).filter(|p| p != path);
        let next = current.or_else(|| self.tabs.last().cloned());
        self.show(next.as_deref(), json!({ "removedDocuments": [document.uri()] }));
    }

    /// Sends document changes together with the editor and tabs that result from them.
    fn show(&mut self, path: Option<&Path>, mut delta: Value) {
        if self.active.as_ref().map(|a| a.path.as_path()) != path {
            if let Some(old) = self.active.take() {
                delta["removedEditors"] = json!([old.id]);
            }
            delta["newActiveEditor"] = Value::Null;
            if let Some(path) = path {
                self.editors_created += 1;
                let id = format!("editor-{}", self.editors_created);
                delta["addedEditors"] = json!([editor(&id, path)]);
                delta["newActiveEditor"] = json!(id);
                self.active = Some(ActiveEditor { id, path: path.into() });
            }
        }
        self.tell(
            ext_host::EXT_HOST_DOCUMENTS_AND_EDITORS,
            "$acceptDocumentsAndEditorsDelta",
            vec![delta.into()],
        );
        self.send_tabs();
    }

    fn send_tabs(&self) {
        let tab = |path: &PathBuf| {
            let active = self.active.as_ref().filter(|a| a.path == *path);
            json!({
                "id": path,
                "label": path.file_name().map(|n| n.to_string_lossy()),
                "input": { "kind": TEXT_INPUT, "uri": uri::from_path(path) },
                "editorId": active.map(|a| &a.id),
                "isActive": active.is_some(),
                "isPinned": false,
                "isPreview": false,
                "isDirty": self.documents[path].dirty,
            })
        };
        let tabs: Vec<_> = self.tabs.iter().map(tab).collect();
        let groups = json!([{ "isActive": true, "viewColumn": 0, "groupId": 0, "tabs": tabs }]);
        self.tell(ext_host::EXT_HOST_EDITOR_TABS, "$acceptEditorTabModel", vec![groups.into()]);
    }

    /// Works out what an extension's edit means for the current text. `None` if it no longer
    /// applies: a file is not open, or changed since the extension looked at it.
    /// Apply the result, report it with `changed`, then call `EditRequest::accept`.
    pub fn plan(&self, request: &EditRequest) -> Option<Vec<(PathBuf, Vec<Edit>)>> {
        let plan = |wanted: &DocumentEdits| {
            let path = match &wanted.target {
                EditTarget::Path(path) => path,
                EditTarget::Editor(id) => &self.active.as_ref().filter(|a| a.id == *id)?.path,
            };
            let document = self.documents.get(path)?;
            if wanted.version.is_some_and(|v| v != document.version()) {
                return None;
            }
            let byte = |at: &Utf16Position| document.snapshot.utf16_to_byte(*at);
            let edits = wanted.edits.iter();
            let edits = edits.map(|(start, end, text)| Edit::new(byte(start)..byte(end), text.as_str()));
            Some((path.clone(), edits.collect()))
        };
        request.documents.iter().map(plan).collect()
    }

    /// Tells extensions that an open document changed. `changes` lead from the last reported
    /// text to `snapshot`.
    pub fn changed(&mut self, path: &Path, snapshot: Snapshot, changes: &[Change]) {
        let Some(document) = self.documents.get_mut(path) else { return };
        if changes.is_empty() {
            return;
        }
        let became_dirty = !document.dirty;
        let event = document.change(snapshot, changes);
        let args = vec![document.uri().into(), event.into(), true.into()];
        self.tell(ext_host::EXT_HOST_DOCUMENTS, "$acceptModelChanged", args);
        if became_dirty {
            self.send_tabs();
        }
    }

    pub fn saved(&mut self, path: &Path) {
        let Some(document) = self.documents.get_mut(path) else { return };
        document.dirty = false;
        let uri = document.uri();
        self.tell(ext_host::EXT_HOST_DOCUMENTS, "$acceptModelSaved", vec![uri.into()]);
        self.send_tabs();
    }

    /// Asks every matching provider. `register` and `provide` are protocol method names, such as
    /// `$registerHoverProvider` and `$provideHover`. Slow or failing providers are left out.
    pub fn ask(
        &self,
        (register, provide): (&str, &str),
        path: &Path,
        at: Utf16Position,
        context: Value,
        timeout: Duration,
    ) -> Vec<Value> {
        let Some(document) = self.documents.get(path) else { return vec![] };
        let position = json!({ "lineNumber": at.line + 1, "column": at.column + 1 });
        let handles: Vec<u64> = {
            let state = self.services.state();
            let matching = state
                .providers
                .iter()
                .filter(|(_, p)| p.kind == register && selects(&p.selector, &document.language, "file"));
            matching.map(|(handle, _)| *handle).collect()
        };
        let calls: Vec<_> = handles
            .into_iter()
            .map(|handle| {
                let args = vec![
                    handle.into(),
                    document.uri().into(),
                    position.clone().into(),
                    context.clone().into(),
                ];
                self.connection().call(ext_host::EXT_HOST_LANGUAGE_FEATURES, provide, args)
            })
            .collect();
        let deadline = Instant::now() + timeout;
        let answers = calls.into_iter().map(|c| c.wait(deadline.saturating_duration_since(Instant::now())));
        answers.flatten().map(|a| a.json().clone()).filter(|v| !v.is_null()).collect()
    }

    /// Protocol calls that extensions made and we do not support, with how often.
    pub fn missing(&self) -> BTreeMap<String, usize> {
        self.services.state().missing.clone()
    }

    /// Lets extensions shut down, then ends the process.
    pub fn stop(mut self) {
        self.shut_down(STOP_TIMEOUT);
    }

    fn shut_down(&mut self, timeout: Duration) {
        self.connection().send_frame(FrameKind::Regular, vec![HOST_TERMINATE]);
        stop(&mut self.child, timeout);
    }
}

impl Drop for ExtensionHost {
    fn drop(&mut self) {
        self.shut_down(Duration::from_millis(200));
    }
}

/// `TabInputKind.TextInput`
const TEXT_INPUT: u32 = 1;

/// `ITextEditorAddData`, with the cursor at the start.
fn editor(id: &str, path: &Path) -> Value {
    json!({
        "id": id,
        "documentUri": uri::from_path(path),
        "options": {
            "tabSize": 4,
            "indentSize": 4,
            "originalIndentSize": "tabSize",
            "insertSpaces": true,
            "cursorStyle": 1,
            "lineNumbers": 1,
        },
        "selections": [{
            "selectionStartLineNumber": 1,
            "selectionStartColumn": 1,
            "positionLineNumber": 1,
            "positionColumn": 1,
        }],
        "visibleRanges": [],
        "editorPosition": 0,
    })
}

/// Waits for the process to exit and kills it if it takes too long.
fn stop(child: &mut Child, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while let Ok(None) = child.try_wait() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn log_file(data: &Path, name: &str) -> io::Result<fs::File> {
    fs::File::create(data.join(name))
}

/// `WorkbenchMode.Editor`
const EDITOR_MODE: u32 = 1;

/// Read, write, copy, and case-sensitive paths where the platform has them.
const FILE_CAPABILITIES: u32 = 1 << 1 | 1 << 2 | 1 << 3 | (cfg!(target_os = "linux") as u32) << 10;

/// `IWorkspaceData`
fn workspace(config: &Config) -> Value {
    let Some(folder) = &config.workspace else { return Value::Null };
    let name = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy();
    json!({
        "id": workspace_id(folder),
        "name": name,
        "configuration": null,
        "folders": [{ "uri": uri::from_path(folder), "name": name, "index": 0 }],
    })
}

/// Names the folder that holds per-workspace state, so it must stay the same between runs.
fn workspace_id(folder: &Path) -> String {
    let fnv = |hash: u64, byte: &u8| (hash ^ *byte as u64).wrapping_mul(0x100_0000_01b3);
    let hash = folder.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325, fnv);
    format!("{hash:016x}")
}

/// `IExtensionHostInitData`
fn init_data(config: &Config) -> Value {
    let extensions = &config.extensions;
    let events: Map<String, Value> =
        extensions.iter().map(|e| (e.id().to_lowercase(), json!(e.activation_events()))).collect();
    let data = |name: &str| uri::from_path(&config.data.join(name));
    json!({
        "version": protocol::VSCODE_VERSION,
        "commit": protocol::VSCODE_COMMIT,
        "quality": "stable",
        // The host watches this process and exits when it is gone.
        "parentPid": std::process::id(),
        "environment": {
            "isExtensionDevelopmentDebug": false,
            "appName": "TextEditor",
            "appHost": "desktop",
            "appLanguage": "en",
            "appRoot": uri::from_path(config.script.parent().unwrap_or(Path::new("/"))),
            "isExtensionTelemetryLoggingOnly": false,
            "appUriScheme": "texteditor",
            "globalStorageHome": data("globalStorage"),
            "workspaceStorageHome": data("workspaceStorage"),
        },
        "workspace": workspace(config),
        "extensions": {
            "versionId": 1,
            "allExtensions": extensions.iter().map(Extension::description).collect::<Vec<_>>(),
            "activationEvents": events,
            "myExtensions": extensions.iter().map(Extension::identifier).collect::<Vec<_>>(),
        },
        "telemetryInfo": {
            "sessionId": "none",
            "machineId": "none",
            "sqmId": "",
            "devDeviceId": "none",
            "firstSessionDate": "",
        },
        "logLevel": 3,
        "loggers": [],
        "logsLocation": data("logs"),
        "autoStart": true,
        "remote": { "isRemote": false, "authority": null, "connectionData": null },
        "consoleForward": { "includeStack": false, "logNative": false },
        "uiKind": 1,
    })
}

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

/// A socket only this user can reach, removed once the host has connected.
#[cfg(unix)]
struct Socket {
    folder: PathBuf,
    path: PathBuf,
    listener: UnixListener,
}

#[cfg(unix)]
impl Socket {
    fn bind() -> io::Result<Socket> {
        use std::os::unix::fs::DirBuilderExt;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Socket paths are limited to about 100 bytes, so this cannot live in the data folder.
        let name = format!("exthost-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        // Fails if the folder exists, so nobody else can have prepared it.
        fs::DirBuilder::new().mode(0o700).create(&folder)?;
        let path = folder.join("socket");
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        Ok(Socket { folder, path, listener })
    }

    fn accept(&self, child: &mut Child) -> Result<UnixStream, StartError> {
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false)?;
                    return Ok(stream);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
            if let Some(status) = child.try_wait()? {
                return Err(StartError::Exited(status));
            }
            if Instant::now() >= deadline {
                return Err(StartError::TimedOut);
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(unix)]
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[cfg(not(unix))]
compile_error!("the extension host connection needs a named pipe implementation on this platform");
