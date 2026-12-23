use serde_json::{Map, Value, json};

use crate::Extension;

/// Builds VS Code's `IConfigurationInitData` from extension defaults and user settings.
/// `user` uses dotted keys, as in settings.json.
pub fn initial_data(extensions: &[Extension], user: &Map<String, Value>) -> Value {
    let mut defaults = Map::new();
    for extension in extensions {
        let contributed = &extension.manifest()["contributes"]["configuration"];
        let sections = match contributed {
            Value::Array(sections) => sections.as_slice(),
            section => std::slice::from_ref(section),
        };
        for (key, schema) in sections.iter().filter_map(|s| s["properties"].as_object()).flatten() {
            let default = schema.get("default").cloned().unwrap_or_else(|| implied(&schema["type"]));
            defaults.insert(key.clone(), default);
        }
        if let Some(own) = extension.manifest()["contributes"]["configurationDefaults"].as_object() {
            defaults.extend(own.clone());
        }
    }
    let empty = model(&Map::new());
    json!({
        "defaults": model(&defaults),
        "policy": empty,
        "application": empty,
        "userLocal": model(user),
        "userRemote": empty,
        "workspace": empty,
        "folders": [],
        "configurationScopes": [],
    })
}

/// The value VS Code assumes when a setting declares no default.
fn implied(kind: &Value) -> Value {
    let kind = if let Value::Array(kinds) = kind { &kinds[0] } else { kind };
    match kind.as_str() {
        Some("boolean") => json!(false),
        Some("integer" | "number") => json!(0),
        Some("string") => json!(""),
        Some("array") => json!([]),
        Some("object") => json!({}),
        _ => Value::Null,
    }
}

fn model(settings: &Map<String, Value>) -> Value {
    let mut contents = Map::new();
    let mut overrides = vec![];
    let mut keys = vec![];
    for (key, value) in settings {
        keys.push(key.clone());
        if let (Some(languages), Some(settings)) = (languages(key), value.as_object()) {
            let mut contents = Map::new();
            settings.iter().for_each(|(k, v)| insert(&mut contents, k, v));
            let keys: Vec<_> = settings.keys().collect();
            overrides.push(json!({ "identifiers": languages, "keys": keys, "contents": contents }));
        } else {
            insert(&mut contents, key, value);
        }
    }
    json!({ "contents": contents, "keys": keys, "overrides": overrides })
}

/// `[rust][toml]` gives both names.
fn languages(key: &str) -> Option<Vec<&str>> {
    Some(key.strip_prefix('[')?.strip_suffix(']')?.split("][").collect())
}

/// Places `a.b.c` at the matching depth. A setting that clashes with a shorter one is dropped,
/// as in VS Code.
fn insert(tree: &mut Map<String, Value>, key: &str, value: &Value) {
    match key.split_once('.') {
        None => {
            tree.insert(key.into(), value.clone());
        }
        Some((head, rest)) => {
            let child = tree.entry(head).or_insert_with(|| json!({}));
            if let Value::Object(child) = child {
                insert(child, rest, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_keys_and_language_sections_are_expanded() {
        let user = json!({ "a.b": 1, "a.c": [2], "a.b.x": 3, "[rust][toml]": { "editor.tabSize": 4 } });
        let data = initial_data(&[], user.as_object().unwrap());
        assert_eq!(data["userLocal"]["contents"], json!({ "a": { "b": 1, "c": [2] } }));
        let section = &data["userLocal"]["overrides"][0];
        assert_eq!(section["identifiers"], json!(["rust", "toml"]));
        assert_eq!(section["contents"], json!({ "editor": { "tabSize": 4 } }));
    }
}
