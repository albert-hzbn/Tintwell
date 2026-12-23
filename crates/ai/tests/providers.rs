//! Talks to small servers on this computer that answer as the real ones do.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
};

use ai::*;
use futures::{StreamExt, executor::block_on};

/// Answers one request with the given pieces, pausing between them. Returns the address and a
/// channel with what was asked.
fn serve(status: &str, content_type: &str, pieces: Vec<Vec<u8>>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let head = format!("HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\nconnection: close\r\n\r\n");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        sender.send(read_request(&mut stream)).unwrap();
        stream.write_all(head.as_bytes()).unwrap();
        for piece in pieces {
            if stream.write_all(&piece).is_err() {
                sender.send("disconnected".into()).unwrap();
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    });
    (url, receiver)
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut request = vec![];
    let mut buffer = [0; 4096];
    loop {
        let n = stream.read(&mut buffer).unwrap();
        request.extend(&buffer[..n]);
        let text = String::from_utf8_lossy(&request).to_lowercase();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .map_or(0, |l| l.parse().unwrap());
            if body.len() >= length || n == 0 {
                return String::from_utf8(request).unwrap();
            }
        }
    }
}

fn request(model: &str) -> Request {
    let message = |role, text: &str| Message { role, text: text.into() };
    let messages =
        vec![message(Role::User, "one"), message(Role::Assistant, "two"), message(Role::User, "three")];
    Request { model: model.into(), system: "Be brief.".into(), messages }
}

/// The text, and the event that ended it.
fn collect(mut answer: Answer) -> (String, AnswerEvent) {
    let mut text = String::new();
    loop {
        match block_on(answer.events.next()).unwrap() {
            AnswerEvent::Text(t) => text += &t,
            last => return (text, last),
        }
    }
}

fn chunk(text: &str) -> String {
    format!("data: {}\n\n", serde_json::json!({ "choices": [{ "delta": { "content": text } }] }))
}

#[test]
fn compatible_answers_arrive_whole_however_they_are_cut() {
    let stream = [&chunk("héllo "), ": comment\n\n", &chunk("👋"), "data: [DONE]\n\n"].concat();
    let pieces = stream.as_bytes().chunks(3).map(<[u8]>::to_vec).collect();
    let (url, asked) = serve("200 OK", "text/event-stream", pieces);
    let provider = Provider::compatible("Test", &format!("{url}/v1/"), Some("secret".into()));
    let (text, last) = collect(Client::new().unwrap().ask(&provider, request("m")));
    assert_eq!((text.as_str(), last), ("héllo 👋", AnswerEvent::Done));
    let asked = asked.recv().unwrap();
    assert!(asked.starts_with("POST /v1/chat/completions "));
    assert!(asked.to_lowercase().contains("authorization: bearer secret"));
    let body: serde_json::Value = serde_json::from_str(asked.split_once("\r\n\r\n").unwrap().1).unwrap();
    let roles: Vec<_> =
        body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
}

#[test]
fn incomplete_and_failed_answers_are_not_taken_for_complete_ones() {
    let ask = |status: &str, body: &str| {
        let (url, _asked) = serve(status, "text/event-stream", vec![body.as_bytes().to_vec()]);
        collect(Client::new().unwrap().ask(&Provider::compatible("Test", &url, None), request("m")))
    };
    let failed = |(_, last): (String, AnswerEvent), wanted: &str| match last {
        AnswerEvent::Failed(error) => assert!(error.contains(wanted), "{error}"),
        other => panic!("{other:?}"),
    };
    failed(ask("200 OK", &chunk("half")), "middle of the answer");
    let long = "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n";
    failed(ask("200 OK", long), "length limit");
    failed(ask("404 Not Found", r#"{"error":{"message":"no such model"}}"#), "no such model");
    failed(ask("200 OK", "data: {\"error\":\"out of memory\"}\n\n"), "out of memory");
}

#[test]
fn dropping_an_answer_stops_the_model() {
    let pieces = vec![chunk("more ").into_bytes(); 2000];
    let (url, asked) = serve("200 OK", "text/event-stream", pieces);
    let client = Client::new().unwrap();
    let mut answer = client.ask(&Provider::compatible("Test", &url, None), request("m"));
    block_on(answer.events.next()).unwrap();
    drop(answer);
    asked.recv().unwrap();
    assert_eq!(asked.recv_timeout(Duration::from_secs(5)).unwrap(), "disconnected");
}

#[test]
fn models_are_listed() {
    let list = br#"{"data":[{"id":"a"},{"id":"b"}]}"#.to_vec();
    let (url, _asked) = serve("200 OK", "application/json", vec![list]);
    let client = Client::new().unwrap();
    assert_eq!(block_on(client.models(&Provider::compatible("Test", &url, None))).unwrap(), ["a", "b"]);
    let unused = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let missing = Provider::compatible("Test", &format!("http://{unused}"), None);
    assert!(block_on(client.models(&missing)).unwrap_err().contains("not running"));
}

fn claude_stream(stop_reason: &str) -> Vec<u8> {
    let events = [
        r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"claude-opus-5-6","content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":1,"output_tokens":1}}}"#.to_owned(),
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#.to_owned(),
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}"#.to_owned(),
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":" there"}}"#.to_owned(),
        r#"{"type":"content_block_stop","index":0}"#.to_owned(),
        format!(r#"{{"type":"message_delta","delta":{{"stop_reason":"{stop_reason}","stop_sequence":null}},"usage":{{"output_tokens":3}}}}"#),
        r#"{"type":"message_stop"}"#.to_owned(),
    ];
    let name =
        |e: &str| serde_json::from_str::<serde_json::Value>(e).unwrap()["type"].as_str().unwrap().to_owned();
    events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", name(e))).collect::<String>().into_bytes()
}

#[test]
fn claude_answers() {
    let ask = |reason: &str| {
        let (url, asked) = serve("200 OK", "text/event-stream", vec![claude_stream(reason)]);
        let provider = Provider {
            name: "Claude".into(),
            kind: Kind::Claude { url: Some(url), key: Some("test-key".into()) },
        };
        (collect(Client::new().unwrap().ask(&provider, request(DEFAULT_CLAUDE))), asked.recv().unwrap())
    };
    let ((text, last), asked) = ask("end_turn");
    assert_eq!((text.as_str(), last), ("Hello there", AnswerEvent::Done));
    assert!(asked.starts_with("POST /v1/messages"));
    let body: serde_json::Value = serde_json::from_str(asked.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["model"], DEFAULT_CLAUDE);
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
    assert!(matches!(ask("max_tokens").0.1, AnswerEvent::Failed(e) if e.contains("length limit")));
    assert!(matches!(ask("refusal").0.1, AnswerEvent::Failed(e) if e.contains("declined")));
}

#[test]
fn local_and_hosted_are_told_apart() {
    let local = |url| Provider::compatible("Test", url, None).is_local();
    assert!(local("http://localhost:1/v1") && local("http://127.0.0.1/v1") && local("http://[::1]:80/v1"));
    assert!(!local("http://localhost.example.com/v1") && !local("http://192.168.0.2/v1"));
    assert!(!Provider::claude().is_local());
    let open = Provider::compatible("Test", "http://example.com/v1", Some("secret".into()));
    assert!(block_on(Client::new().unwrap().models(&open)).unwrap_err().contains("https"));
    assert!(!format!("{open:?}").contains("secret"));
    let names = |key: Option<&str>| {
        let variable = |name: &str| key.filter(|_| name == "OPENAI_API_KEY").map(str::to_owned);
        Provider::defaults(variable).into_iter().map(|p| p.name).collect::<Vec<_>>()
    };
    assert_eq!(names(None), ["Ollama", "LM Studio", "llama.cpp", "Claude"]);
    assert_eq!(names(Some("k")).last().unwrap(), "OpenAI");
}

#[test]
fn replacements_lose_their_wrapping() {
    assert_eq!(replacement("```rust\nfn a() {}\n```", "old\n"), "fn a() {}\n");
    assert_eq!(replacement("  indented", "x"), "  indented");
    assert_eq!(replacement("\nnew\n\n", "old"), "new");
    assert_eq!(replacement("new", "old\r\n"), "new\r\n");
    assert_eq!(replacement("if b:\n    c\n\nd", "    a\n"), "    if b:\n        c\n\n    d\n");
    assert_eq!(replacement("a", "    a"), "a", "the indentation was to change");
    let two = "```\na\n```\nor\n```\nb\n```";
    assert_eq!(replacement(two, "x"), two);
}
