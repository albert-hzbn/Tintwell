//! Services that speak the protocol of OpenAI, on this computer or hosted.

use futures::StreamExt;
use reqwest::{Client, RequestBuilder, Response};
use serde_json::{Value, json};

use crate::{AnswerEvent, Request, Role, Sender, explain};

/// More than any sensible line, so that a broken server cannot use up the memory.
const LINE_LIMIT: usize = 16 << 20;

async fn send(request: RequestBuilder, key: Option<&str>) -> Result<Response, String> {
    let request = if let Some(key) = key { request.bearer_auth(key) } else { request };
    let response = request.send().await.map_err(|error| {
        if error.is_connect() {
            "not running, or not reachable".to_owned()
        } else {
            explain(&error.without_url())
        }
    })?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<Value>(&body).ok().and_then(|v| error_text(&v));
    let message = message.unwrap_or_else(|| body.chars().take(300).collect());
    Err(format!("{status}: {message}"))
}

/// Servers put the message in different places.
fn error_text(value: &Value) -> Option<String> {
    let error = value.get("error").filter(|e| !e.is_null())?;
    let text = error.as_str().or_else(|| error.get("message")?.as_str());
    Some(text.map_or_else(|| error.to_string(), str::to_owned))
}

pub async fn models(http: &Client, url: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let response = send(http.get(format!("{url}/models")), key).await?;
    let list: Value = response.json().await.map_err(|e| explain(&e.without_url()))?;
    let models = list["data"].as_array().ok_or("the server did not send a list of models")?;
    Ok(models.iter().filter_map(|m| m["id"].as_str().map(str::to_owned)).collect())
}

pub async fn ask(
    http: &Client,
    url: &str,
    key: Option<&str>,
    request: Request,
    sender: &Sender,
) -> Result<(), String> {
    let role = |r| if r == Role::User { "user" } else { "assistant" };
    let mut messages = vec![json!({ "role": "system", "content": request.system })];
    messages.extend(request.messages.iter().map(|m| json!({ "role": role(m.role), "content": m.text })));
    let body = json!({ "model": request.model, "messages": messages, "stream": true });
    let response = send(http.post(format!("{url}/chat/completions")).json(&body), key).await?;

    let mut chunks = response.bytes_stream();
    let mut buffer: Vec<u8> = vec![];
    let mut finish = None;
    while let Some(chunk) = chunks.next().await {
        buffer.extend(chunk.map_err(|e| format!("the connection broke: {}", explain(&e.without_url())))?);
        // Chunks can end anywhere, even within a character, so only whole lines are read.
        while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" {
                return check_finish(finish.as_deref().or(Some("stop")));
            }
            let Ok(event) = serde_json::from_str::<Value>(data) else {
                return Err("the server sent something unreadable".into());
            };
            if let Some(error) = error_text(&event) {
                return Err(error);
            }
            let choice = &event["choices"][0];
            if let Some(text) = choice["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                let _ = sender.unbounded_send(AnswerEvent::Text(text.to_owned()));
            }
            if let Some(reason) = choice["finish_reason"].as_str() {
                finish = Some(reason.to_owned());
            }
        }
        if buffer.len() > LINE_LIMIT {
            return Err("the server sent too much at once".into());
        }
    }
    check_finish(finish.as_deref())
}

fn check_finish(reason: Option<&str>) -> Result<(), String> {
    match reason {
        Some("length") => Err("the answer reached the length limit".into()),
        Some("content_filter") => Err("the service blocked the answer".into()),
        Some(_) => Ok(()),
        None => Err("the connection ended in the middle of the answer".into()),
    }
}
