use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, mpsc::Sender},
};

use serde_json::{Value, json};
use text::Utf16Position;

use crate::{
    Arg, Connection,
    connection::{Answer, Handler},
    files::Files,
    protocol::{Service, ext_host},
    uri,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
    pub start: Utf16Position,
    pub end: Utf16Position,
}

pub enum Event {
    /// An extension shows a message and may be waiting for a button press.
    Message {
        severity: Severity,
        text: String,
        choice: MessageChoice,
    },
    /// The full set of one owner's diagnostics for a file. Empty means they were cleared.
    Diagnostics {
        owner: String,
        path: PathBuf,
        diagnostics: Vec<Diagnostic>,
    },
    /// An extension wants to change text. See `ExtensionHost::plan`.
    Edit(EditRequest),
    ExtensionActivated {
        id: String,
    },
    /// An extension failed to start, or threw an error later.
    ExtensionFailed {
        id: String,
        error: String,
    },
    /// The extension host exited or was stopped.
    Closed,
}

/// Buttons on a message. Dropping it dismisses the message.
pub struct MessageChoice {
    pub buttons: Vec<String>,
    handles: Vec<Value>,
    answer: Option<Answer>,
}

impl MessageChoice {
    pub fn press(mut self, button: usize) {
        if let (Some(answer), Some(handle)) = (self.answer.take(), self.handles.get(button)) {
            answer.ok(handle.clone());
        }
    }
}

impl Drop for MessageChoice {
    fn drop(&mut self) {
        if let Some(answer) = self.answer.take() {
            answer.done();
        }
    }
}

/// Edits to one open document. Ranges are UTF-16 positions.
#[derive(Clone, Debug)]
pub(crate) struct DocumentEdits {
    pub target: EditTarget,
    /// The version the extension saw. If the text has changed since, the edit is refused.
    pub version: Option<u64>,
    pub edits: Vec<(Utf16Position, Utf16Position, String)>,
}

#[derive(Clone, Debug)]
pub(crate) enum EditTarget {
    Path(PathBuf),
    /// The id of a visible editor.
    Editor(String),
}

/// Dropping a request refuses it.
pub struct EditRequest {
    pub(crate) documents: Vec<DocumentEdits>,
    answer: Option<Answer>,
}

impl EditRequest {
    pub fn accept(mut self) {
        if let Some(answer) = self.answer.take() {
            answer.ok(true);
        }
    }
}

impl Drop for EditRequest {
    fn drop(&mut self) {
        if let Some(answer) = self.answer.take() {
            answer.ok(false);
        }
    }
}

/// A language feature an extension provides, such as hover or completion.
#[derive(Clone, Debug)]
pub(crate) struct Provider {
    /// The registering method, for example `$registerHoverProvider`.
    pub kind: String,
    pub selector: Value,
}

#[derive(Default)]
pub(crate) struct State {
    pub commands: Vec<String>,
    pub providers: BTreeMap<u64, Provider>,
    /// Calls we do not support yet, with how often each was made.
    pub missing: BTreeMap<String, usize>,
    storage: HashMap<(bool, String), Value>,
    /// Files with diagnostics, by owner, so that clearing an owner can report each file.
    marked: HashMap<String, Vec<PathBuf>>,
}

/// The editor's side of the protocol.
#[derive(Clone)]
pub(crate) struct Services {
    pub state: Arc<Mutex<State>>,
    pub events: Sender<Event>,
    pub connection: Connection,
    pub files: Files,
}

impl Services {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event); // The editor may have stopped listening.
    }

    fn diagnostics(&self, owner: &str, entry: &Value) {
        let Some(path) = uri::to_path(&entry[0]) else { return };
        let diagnostics: Vec<_> = entry[1].as_array().into_iter().flatten().map(diagnostic).collect();
        {
            let mut state = self.state();
            let marked = state.marked.entry(owner.into()).or_default();
            marked.retain(|p| *p != path);
            if !diagnostics.is_empty() {
                marked.push(path.clone());
            }
        }
        self.emit(Event::Diagnostics { owner: owner.into(), path, diagnostics });
    }

    fn unsupported(&self, name: &str, answer: Answer) {
        *self.state().missing.entry(name.into()).or_default() += 1;
        answer.error("NotImplemented", format!("{name} is not supported yet"));
    }

    /// Runs a command that an extension registered.
    pub fn execute(
        &self,
        id: &str,
        args: &[Value],
        answer: impl FnOnce(Result<Arg, crate::RpcError>) + Send + 'static,
    ) {
        let mut all = vec![Arg::from(id)];
        all.extend(args.iter().cloned().map(Arg::Json));
        self.connection.call_then(ext_host::EXT_HOST_COMMANDS, "$executeContributedCommand", all, answer);
    }
}

impl Handler for Services {
    fn call(&mut self, service: &'static Service, method: &str, args: Vec<Arg>, answer: Answer) {
        let arg = |i: usize| args.get(i).map_or(&Value::Null, Arg::json);
        let text = |i: usize| arg(i).as_str().unwrap_or_default().to_owned();
        match (service.name, method) {
            ("MainThreadCommands", "$registerCommand") => {
                self.state().commands.push(text(0));
                answer.done();
            }
            ("MainThreadCommands", "$unregisterCommand") => {
                self.state().commands.retain(|c| c != arg(0));
                answer.done();
            }
            ("MainThreadCommands", "$getCommands") => {
                let commands = self.state().commands.clone();
                answer.ok(commands);
            }
            ("MainThreadCommands", "$executeCommand") => {
                let id = text(0);
                if id == "setContext" || id == "_setContext" {
                    return answer.done();
                }
                if !self.state().commands.contains(&id) {
                    // Extensions probe for commands and handle this error.
                    return answer.error("Error", format!("command '{id}' not found"));
                }
                let args = arg(1).as_array().cloned().unwrap_or_default();
                self.execute(&id, &args, |outcome| answer.result(outcome));
            }

            ("MainThreadMessageService", "$showMessage") => {
                let buttons = arg(3).as_array().cloned().unwrap_or_default();
                let choice = MessageChoice {
                    buttons: buttons.iter().map(|b| b["title"].as_str().unwrap_or_default().into()).collect(),
                    handles: buttons.iter().map(|b| b["handle"].clone()).collect(),
                    answer: Some(answer),
                };
                // Notifications count severity upwards; diagnostics use separate bits.
                let severity = match arg(0).as_u64() {
                    Some(3) => Severity::Error,
                    Some(2) => Severity::Warning,
                    _ => Severity::Info,
                };
                self.emit(Event::Message { severity, text: text(1), choice });
            }

            ("MainThreadDiagnostics", "$changeMany") => {
                let owner = text(0);
                arg(1).as_array().into_iter().flatten().for_each(|e| self.diagnostics(&owner, e));
                answer.done();
            }
            ("MainThreadDiagnostics", "$clear") => {
                let owner = text(0);
                let marked = self.state().marked.remove(&owner).unwrap_or_default();
                for path in marked {
                    self.emit(Event::Diagnostics { owner: owner.clone(), path, diagnostics: vec![] });
                }
                answer.done();
            }

            ("MainThreadTextEditors", "$tryApplyEdits") => {
                let edits = arg(2).as_array().into_iter().flatten().map(text_edit).collect();
                let target = EditTarget::Editor(text(0));
                let documents = vec![DocumentEdits { target, version: arg(1).as_u64(), edits }];
                self.emit(Event::Edit(EditRequest { documents, answer: Some(answer) }));
            }
            ("MainThreadBulkEdits", "$tryApplyWorkspaceEdit") => match workspace_edit(arg(0)) {
                Some(documents) => {
                    self.emit(Event::Edit(EditRequest { documents, answer: Some(answer) }));
                }
                None => {
                    self.unsupported("MainThreadBulkEdits.$tryApplyWorkspaceEdit (files or snippets)", answer)
                }
            },

            ("MainThreadLanguageFeatures", "$unregister") => {
                if let Some(handle) = arg(0).as_u64() {
                    self.state().providers.remove(&handle);
                }
                answer.done();
            }
            ("MainThreadLanguageFeatures", _) if method.starts_with("$register") => {
                if let Some(handle) = arg(0).as_u64() {
                    let provider = Provider { kind: method.into(), selector: arg(1).clone() };
                    self.state().providers.insert(handle, provider);
                }
                answer.done();
            }

            ("MainThreadStorage", "$initializeExtensionStorage") => {
                let key = (arg(0) == true, text(1));
                match self.state().storage.get(&key) {
                    Some(value) => answer.ok(value.to_string()),
                    None => answer.done(),
                }
            }
            ("MainThreadStorage", "$setValue") => {
                self.state().storage.insert((arg(0) == true, text(1)), arg(2).clone());
                answer.done();
            }

            ("MainThreadExtensionService", "$onDidActivateExtension") => {
                self.emit(Event::ExtensionActivated { id: identifier(arg(0)) });
                answer.done();
            }
            ("MainThreadExtensionService", "$onExtensionActivationError" | "$onExtensionRuntimeError") => {
                let error = arg(1)["message"].as_str().unwrap_or("unknown error").into();
                self.emit(Event::ExtensionFailed { id: identifier(arg(0)), error });
                answer.done();
            }
            ("MainThreadExtensionService", "$onWillActivateExtension" | "$setPerformanceMarks") => {
                answer.done()
            }

            ("MainThreadFileSystem", _) if Files::handles(method) => self.files.call(method, args, answer),
            ("MainThreadFileSystem", "$ensureActivation") => answer.done(),
            // The host offers its own disk access under the same name; ours serves both sides.
            ("MainThreadFileSystem", "$registerFileSystemProvider") if arg(1) == "file" => answer.done(),

            ("MainThreadWindow", "$getInitialState") => {
                answer.ok(json!({ "isFocused": true, "isActive": true }));
            }
            ("MainThreadLanguageModelTools" | "MainThreadChatSkills", "$getTools") => answer.ok(json!([])),

            // Sent at startup by the host itself, to announce features we do not use yet.
            ("MainThreadDebugService", "$registerDebugTypes")
            | ("MainThreadSearch", "$registerTextSearchProvider")
            | ("MainThreadTask", "$registerSupportedExecutions" | "$registerTaskSystem")
            | ("MainThreadTerminalService", "$registerProcessSupport") => answer.done(),

            // An output channel's id is its file; the extension host writes the file itself.
            ("MainThreadOutputService", "$register") => answer.ok(text(0)),
            ("MainThreadOutputService", _) => answer.done(),

            // Nothing is shown for these yet, and extensions do not depend on an answer.
            ("MainThreadTelemetry" | "MainThreadLogger" | "MainThreadStatusBar" | "MainThreadConsole", _)
            | ("MainThreadErrors", _)
            | ("MainThreadLanguages", "$setLanguageStatus" | "$removeLanguageStatus")
            | ("MainThreadStorage", "$registerExtensionStorageKeysToSync")
            | ("MainThreadProgress", _)
            | ("MainThreadCommands", "$fireCommandActivationEvent") => answer.done(),

            _ => self.unsupported(&format!("{}.{method}", service.name), answer),
        }
    }

    fn closed(&mut self) {
        self.emit(Event::Closed);
    }
}

fn identifier(value: &Value) -> String {
    value["value"].as_str().or(value.as_str()).unwrap_or_default().into()
}

/// Reads `IRange`, which counts from 1.
fn range(range: &Value) -> (Utf16Position, Utf16Position) {
    let from_one = |key: &str| range[key].as_u64().unwrap_or(1).saturating_sub(1) as usize;
    let position = |line, column| Utf16Position { line: from_one(line), column: from_one(column) };
    (position("startLineNumber", "startColumn"), position("endLineNumber", "endColumn"))
}

fn text_edit(edit: &Value) -> (Utf16Position, Utf16Position, String) {
    let (start, end) = range(&edit["range"]);
    (start, end, edit["text"].as_str().unwrap_or_default().into())
}

/// Reads `IWorkspaceEditDto`, grouped by file. `None` if it does more than replace plain text.
fn workspace_edit(edit: &Value) -> Option<Vec<DocumentEdits>> {
    let mut documents: Vec<(PathBuf, DocumentEdits)> = vec![];
    for entry in edit["edits"].as_array()? {
        let path = uri::to_path(&entry["resource"])?;
        let change = entry.get("textEdit").filter(|e| e["insertAsSnippet"] != true)?;
        let index = documents.iter().position(|(p, _)| *p == path).unwrap_or_else(|| {
            let version = entry["versionId"].as_u64();
            let target = EditTarget::Path(path.clone());
            documents.push((path, DocumentEdits { target, version, edits: vec![] }));
            documents.len() - 1
        });
        documents[index].1.edits.push(text_edit(change));
    }
    Some(documents.into_iter().map(|(_, edits)| edits).collect())
}

/// Reads `IMarkerData`.
fn diagnostic(marker: &Value) -> Diagnostic {
    let (start, end) = range(marker);
    Diagnostic {
        severity: match marker["severity"].as_u64() {
            Some(8) => Severity::Error,
            Some(4) => Severity::Warning,
            Some(2) => Severity::Info,
            _ => Severity::Hint,
        },
        message: marker["message"].as_str().unwrap_or_default().into(),
        source: marker["source"].as_str().map(Into::into),
        start,
        end,
    }
}

/// Whether a document selector covers a file. Glob patterns are not checked yet, so a provider
/// limited by pattern counts as matching.
pub(crate) fn selects(selector: &Value, language: &str, scheme: &str) -> bool {
    let matches = |filter: &Value| {
        let field = |name: &str, wanted: &str| filter[name].as_str().is_none_or(|v| v == "*" || v == wanted);
        json!(language) == *filter
            || filter == "*"
            || filter.is_object() && field("language", language) && field("scheme", scheme)
    };
    match selector {
        Value::Array(filters) => filters.iter().any(matches),
        filter => matches(filter),
    }
}
