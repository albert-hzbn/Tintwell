use std::{
    fmt, fs,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use crate::uri;

#[derive(Debug)]
pub struct ExtensionError {
    path: PathBuf,
    reason: String,
}

impl fmt::Display for ExtensionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot load the extension in {}: {}", self.path.display(), self.reason)
    }
}

impl std::error::Error for ExtensionError {}

/// An unpacked extension on disk.
#[derive(Clone, Debug)]
pub struct Extension {
    id: String,
    folder: PathBuf,
    manifest: Value,
}

impl Extension {
    pub fn load(folder: &Path) -> Result<Extension, ExtensionError> {
        let error = |reason: String| ExtensionError { path: folder.into(), reason };
        let read = |name: &str| -> Result<Value, String> {
            let text = fs::read_to_string(folder.join(name)).map_err(|e| format!("{name}: {e}"))?;
            let text = text.trim_start_matches('\u{feff}');
            serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))
        };
        let folder = fs::canonicalize(folder).map_err(|e| error(e.to_string()))?;
        let mut manifest = read("package.json").map_err(error)?;
        let field =
            |name: &str| manifest[name].as_str().ok_or_else(|| error(format!("package.json has no {name}")));
        let id = format!("{}.{}", field("publisher")?, field("name")?);
        field("version")?;
        // Translations are optional.
        if let Ok(strings) = read("package.nls.json") {
            translate(&mut manifest, &strings);
        }
        Ok(Extension { id, folder, manifest })
    }

    /// `publisher.name`, as shown to users. Compare ids without regard to case.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn manifest(&self) -> &Value {
        &self.manifest
    }

    pub(crate) fn identifier(&self) -> Value {
        json!({ "value": self.id, "_lower": self.id.to_lowercase() })
    }

    /// VS Code's `IExtensionDescription`.
    pub(crate) fn description(&self) -> Value {
        let mut description = self.manifest.clone();
        let extra = json!({
            "id": self.id,
            "identifier": self.identifier(),
            "extensionLocation": uri::from_path(&self.folder),
            "targetPlatform": "undefined",
            "isBuiltin": false,
            "isUserBuiltin": false,
            "isUnderDevelopment": false,
            "preRelease": false,
        });
        let (Value::Object(all), Value::Object(extra)) = (&mut description, extra) else {
            unreachable!("load checked that the manifest is an object")
        };
        all.extend(extra);
        description
    }

    /// Declared activation events plus those VS Code derives from contributions.
    pub(crate) fn activation_events(&self) -> Vec<String> {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let mut events: Vec<String> = list(&self.manifest["activationEvents"])
            .iter()
            .filter_map(|e| e.as_str().map(Into::into))
            .collect();
        if self.manifest["main"].is_null() {
            return events;
        }
        let contributes = &self.manifest["contributes"];
        for (point, field, prefix) in [
            ("commands", "command", "onCommand"),
            ("languages", "id", "onLanguage"),
            ("customEditors", "viewType", "onCustomEditor"),
            ("notebooks", "type", "onNotebook"),
            ("authentication", "id", "onAuthenticationRequest"),
            ("taskDefinitions", "type", "onTaskType"),
            ("languageModelTools", "name", "onLanguageModelTool"),
        ] {
            let items = match &contributes[point] {
                single @ Value::Object(_) => vec![single.clone()],
                items => list(items),
            };
            let ids = items.iter().filter_map(|i| i[field].as_str());
            events.extend(ids.map(|id| format!("{prefix}:{id}")));
        }
        let views = contributes["views"].as_object().into_iter().flat_map(|v| v.values());
        let views = views.flat_map(list);
        events.extend(views.filter_map(|v| Some(format!("onView:{}", v["id"].as_str()?))));
        events.sort();
        events.dedup();
        events
    }
}

/// Replaces `%key%` strings with their text from package.nls.json.
fn translate(value: &mut Value, strings: &Value) {
    match value {
        Value::String(text) => {
            let key = text.strip_prefix('%').and_then(|t| t.strip_suffix('%'));
            let found = key.map(|key| &strings[key]);
            let found = found.and_then(|v| v.as_str().or_else(|| v["message"].as_str()));
            if let Some(found) = found {
                *text = found.into();
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| translate(v, strings)),
        Value::Object(fields) => fields.values_mut().for_each(|v| translate(v, strings)),
        _ => {}
    }
}
