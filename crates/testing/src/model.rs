//! A stand-in for the server of a language model, and what the assistant shows.

use std::time::Duration;

use crate::Test;

/// A server on this computer that speaks the protocol of Ollama and LM Studio. It answers with
/// `replies` in turn and passes on what it was asked.
pub fn model_server(replies: &[&str]) -> (String, std::sync::mpsc::Receiver<serde_json::Value>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut replies = replies.iter().map(|r| r.to_string()).collect::<Vec<_>>().into_iter();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (mut request, mut buffer) = (String::new(), [0; 65536]);
            let body = loop {
                let n = stream.read(&mut buffer).unwrap();
                request += &String::from_utf8_lossy(&buffer[..n]);
                let Some((head, body)) = request.split_once("\r\n\r\n") else { continue };
                let head = head.to_lowercase();
                let length = head.lines().find_map(|l| l.strip_prefix("content-length: "));
                if body.len() >= length.map_or(0, |l| l.parse().unwrap()) {
                    break body.to_owned();
                }
            };
            let answer = if request.starts_with("GET") {
                r#"{"data":[{"id":"tiny"},{"id":"text-embed"}]}"#.to_owned()
            } else {
                sender.send(serde_json::from_str(&body).unwrap()).unwrap();
                let reply = replies.next().unwrap();
                if reply == "late" {
                    std::thread::sleep(Duration::from_millis(500));
                }
                let delta = serde_json::json!({ "choices": [{ "delta": { "content": reply } }] });
                format!("data: {delta}\n\ndata: [DONE]\n\n")
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        }
    });
    (url, receiver)
}

impl Test {
    /// Offers only this server's model, chosen already if wanted.
    pub fn use_model(&mut self, url: &str, chosen: bool) {
        let path = self.folder.join("ai.json");
        let mut settings = serde_json::json!({ "providers": [{ "name": "Test", "url": url }] });
        if chosen {
            settings["model"] = serde_json::json!({ "provider": "Test", "name": "tiny" });
        }
        std::fs::write(&path, settings.to_string()).unwrap();
        self.change(|w, _, _| w.use_ai_settings(path));
    }

    /// What the assistant answered so far, and what went wrong.
    pub fn answers(&mut self) -> Vec<(String, Option<String>)> {
        self.work(|w, _| w.answers())
    }

    /// Whether an edit waits to be kept or undone.
    pub fn reviewing(&mut self) -> bool {
        self.work(|w, _| w.is_reviewing())
    }
}
