//! Which models there are, and which one is chosen.

use std::path::PathBuf;

use ai::{Client, Provider};
use futures::future::join_all;
use gpui::{AppContext, Context, Window};
use serde_json::{Value, json};

use crate::{
    commands::*,
    picker::{Picker, PickerItem},
    workspace::{Picking, Workspace},
};

/// A model and the service that runs it.
#[derive(Clone)]
pub(crate) struct Chosen {
    pub(super) provider: Provider,
    pub(super) model: String,
}

pub(super) fn place(provider: &Provider) -> String {
    if provider.is_local() { "this computer".into() } else { format!("sent to {}", provider.host()) }
}

fn read_settings(path: Option<&PathBuf>) -> Result<Value, String> {
    let Some(path) = path else { return Ok(json!({})) };
    let settings = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    if !settings.is_object() {
        return Err(format!("{}: must be an object", path.display()));
    }
    Ok(settings)
}

/// The usual services, and those in the settings, which come first and may replace a usual one.
pub(super) fn providers(settings: &Value) -> Vec<Provider> {
    let variable = |name: &str| std::env::var(name).ok();
    let own = settings["providers"].as_array().into_iter().flatten().filter_map(|p| {
        let key = p["key_variable"].as_str().and_then(variable);
        Some(Provider::compatible(p["name"].as_str()?, p["url"].as_str()?, key))
    });
    let mut all: Vec<_> = own.collect();
    for provider in Provider::defaults(variable) {
        if all.iter().all(|p| p.name != provider.name) {
            all.push(provider);
        }
    }
    all
}

impl Workspace {
    /// Keeps the chosen model and further services in this file.
    pub fn use_ai_settings(&mut self, path: PathBuf) {
        self.assistant.settings = Some(path);
    }

    pub(super) fn client(&mut self) -> Result<&Client, String> {
        if self.assistant.client.is_none() {
            self.assistant.client =
                Some(Client::new().map_err(|e| format!("Cannot start the AI client: {e}"))?);
        }
        Ok(self.assistant.client.as_ref().expect("just set"))
    }

    pub(super) fn chosen(&self) -> Result<Option<Chosen>, String> {
        let settings = read_settings(self.assistant.settings.as_ref())?;
        let (provider, model) = (&settings["model"]["provider"], &settings["model"]["name"]);
        let found = providers(&settings).into_iter().find(|p| provider == &p.name);
        Ok(found.zip(model.as_str()).map(|(provider, model)| Chosen { provider, model: model.into() }))
    }

    /// The model to use, or else asks the user to choose one. Nothing is sent before that choice.
    pub(super) fn chosen_or_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Chosen> {
        match self.chosen() {
            Ok(Some(chosen)) => return Some(chosen),
            Ok(None) => self.choose_model(&ChooseModel, window, cx),
            Err(error) => self.complain(error, cx),
        }
        None
    }

    pub(crate) fn choose_model(&mut self, _: &ChooseModel, window: &mut Window, cx: &mut Context<Self>) {
        let settings = match read_settings(self.assistant.settings.as_ref()) {
            Ok(settings) => settings,
            Err(error) => return self.complain(error, cx),
        };
        let providers = providers(&settings);
        let lists = match self.client() {
            Ok(client) => join_all(providers.iter().map(|p| client.models(p)).collect::<Vec<_>>()),
            Err(error) => return self.complain(error, cx),
        };
        let hint = "Choose a model, on this computer or hosted";
        let view = cx.new(|cx| Picker::new(hint, "Looking for models…", vec![], cx));
        self.pick(view.clone(), Picking::Model(vec![]), window, cx);
        cx.spawn(async move |this, cx| {
            let lists = lists.await;
            let (mut items, mut choices) = (vec![], vec![]);
            let (mut failed_items, mut failed) = (vec![], vec![]);
            for (provider, list) in providers.into_iter().zip(lists) {
                match list {
                    Ok(models) => {
                        for model in models.into_iter().filter(|m| !m.contains("embed")) {
                            let detail = format!("{} · {}", provider.name, place(&provider));
                            items.push(PickerItem::new(model.clone(), detail));
                            choices.push(Ok(Chosen { provider: provider.clone(), model }));
                        }
                    }
                    Err(error) => {
                        failed_items.push(PickerItem::new(format!("{} is not available", provider.name), ""));
                        failed.push(Err(format!("{}: {error}", provider.name)));
                    }
                }
            }
            items.extend(failed_items);
            choices.extend(failed);
            let _ = this.update(cx, |this, cx| {
                if this.set_picking(&view, Picking::Model(choices)) {
                    view.update(cx, |v, cx| v.set_items(items, "No such model", cx));
                }
            });
        })
        .detach();
    }

    pub(crate) fn picked_model(&mut self, choice: Result<Chosen, String>, cx: &mut Context<Self>) {
        let chosen = match choice {
            Ok(chosen) => chosen,
            Err(error) => return self.complain(error, cx),
        };
        let saved = read_settings(self.assistant.settings.as_ref()).and_then(|mut settings| {
            settings["model"] = json!({ "provider": chosen.provider.name, "name": chosen.model });
            self.write_ai_settings(&settings)
        });
        if let Err(error) = saved {
            self.complain(format!("Cannot remember the model: {error}"), cx);
        }
        cx.notify();
    }

    fn write_ai_settings(&self, settings: &Value) -> Result<(), String> {
        let path = self.assistant.settings.as_ref().ok_or("there is no settings file")?;
        path.parent().map(std::fs::create_dir_all).transpose().map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
        std::fs::write(path, text + "\n").map_err(|e| e.to_string())
    }

    pub(crate) fn open_ai_settings(
        &mut self,
        _: &OpenAiSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.assistant.settings.clone() else { return };
        if !path.exists() {
            let example = json!({ "name": "My server", "url": "http://localhost:9000/v1", "key_variable": "MY_SERVER_KEY" });
            if let Err(error) = self.write_ai_settings(&json!({ "providers": [example] })) {
                return self.complain(error, cx);
            }
        }
        self.open_path(&path, window, cx);
    }
}

impl Chosen {
    pub(super) fn place(&self) -> String {
        place(&self.provider)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn own_services_replace_the_usual_ones() {
        let settings = json!({ "providers": [{ "name": "Ollama", "url": "http://10.0.0.2:11434/v1" }, { "name": "broken" }] });
        let all = providers(&settings);
        assert_eq!(all.iter().filter(|p| p.name == "Ollama").count(), 1);
        assert_eq!((all[0].host().as_str(), all[0].is_local()), ("10.0.0.2", false));
        assert!(all.iter().all(|p| p.name != "broken"));
    }
}
