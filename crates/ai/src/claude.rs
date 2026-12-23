//! Claude, through the Anthropic API.

use anthropic::{
    CallError, Client, ClientBuilder,
    types::{
        beta::messages::{
            BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig, BetaStopReason,
            BetaThinkingConfigAdaptive, MessageCreateParams,
        },
        models::ModelListParams,
    },
};

use crate::{AnswerEvent, Message, Request, Role, Sender, explain};

const MAX_TOKENS: i64 = 64_000;

fn client(url: Option<&str>, key: Option<&str>) -> Result<Client, String> {
    let mut builder = if key.is_some() { Client::builder() } else { ClientBuilder::from_env() };
    if let Some(key) = key {
        builder = builder.api_key(key);
    }
    if let Some(url) = url {
        builder = builder.base_url(url);
    }
    builder.build().map_err(|e| describe(&e))
}

fn describe(error: &dyn std::error::Error) -> String {
    let text = explain(error);
    let lower = text.to_lowercase();
    let credentials = ["credential", "authentication", "api key", "api_key", "x-api-key"];
    if credentials.iter().any(|word| lower.contains(word)) {
        format!("{text}. Sign in with `ant auth login`, or set ANTHROPIC_API_KEY and start the editor again")
    } else {
        text
    }
}

pub async fn models(url: Option<&str>, key: Option<&str>) -> Result<Vec<String>, String> {
    let client = client(url, key)?;
    let pages = client.models().list(ModelListParams::new()).auto_pager();
    let models: Vec<_> = pages.try_collect().await.map_err(|e: CallError| describe(&e))?;
    Ok(models.into_iter().map(|m| m.id.to_string()).collect())
}

/// Haiku 4.5 is the one listed model that knows neither adaptive thinking nor effort.
fn thinks_adaptively(model: &str) -> bool {
    !model.starts_with("claude-haiku-4-5")
}

/// Models whose safety checks may decline harmless requests, and which can hand over to another.
fn has_fallback(model: &str) -> bool {
    let families = ["claude-opus-5", "claude-sonnet-5-5", "claude-sonnet-5-6", "claude-fable-5"];
    families.iter().any(|f| model.starts_with(f))
}

pub async fn ask(
    url: Option<&str>,
    key: Option<&str>,
    request: Request,
    sender: &Sender,
) -> Result<(), String> {
    let client = client(url, key)?;
    let message = |m: Message| match m.role {
        Role::User => BetaMessageParam::user(m.text),
        Role::Assistant => BetaMessageParam::assistant(m.text),
    };
    let messages: Vec<_> = request.messages.into_iter().map(message).collect();
    let (fallback, adaptive) = (has_fallback(&request.model), thinks_adaptively(&request.model));
    let mut params = MessageCreateParams::new(request.model, messages, MAX_TOKENS).system(request.system);
    if adaptive {
        params = params
            .thinking(BetaThinkingConfigAdaptive::new())
            .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium));
    }
    if fallback {
        params = params.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
    }
    let started = client.beta().messages().create_stream(params).accumulate().await;
    let mut stream = started.map_err(|e| describe(&e))?;
    while let Some(event) = stream.try_next().await.map_err(|e| describe(&e))? {
        if let Some(text) = event.text_delta() {
            let _ = sender.unbounded_send(AnswerEvent::Text(text.to_owned()));
        }
    }
    let message = stream.final_message().await.map_err(|e| describe(&e))?;
    match message.stop_reason {
        Some(BetaStopReason::EndTurn | BetaStopReason::StopSequence) => Ok(()),
        Some(BetaStopReason::Refusal) => Err("the model declined to answer".into()),
        Some(BetaStopReason::MaxTokens) => Err("the answer reached the length limit".into()),
        other => Err(format!("the answer stopped early ({other:?})")),
    }
}
