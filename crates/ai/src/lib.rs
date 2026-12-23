//! Language models, on this computer or hosted, behind one small interface.
//!
//! Claude goes through Anthropic's SDK. Everything else, including local servers such as Ollama,
//! LM Studio and llama.cpp, goes through the chat protocol that they all share.

mod claude;
mod compatible;

use std::{fmt, future::Future, io, time::Duration};

use futures::channel::{mpsc, oneshot};
use tokio::{
    runtime::{Builder, Runtime},
    task::JoinHandle,
};

/// The Claude model to offer first.
pub const DEFAULT_CLAUDE: &str = "claude-opus-5-6";

#[derive(Clone, PartialEq, Eq)]
pub enum Kind {
    /// Without a key, uses what the SDK finds: `ANTHROPIC_API_KEY` or a sign-in with the `ant` CLI.
    Claude { url: Option<String>, key: Option<String> },
    /// A server with `/models` and `/chat/completions` below this address.
    Compatible { url: String, key: Option<String> },
}

#[derive(Clone, PartialEq, Eq)]
pub struct Provider {
    pub name: String,
    pub kind: Kind,
}

impl fmt::Debug for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Leaves out the key.
        write!(f, "Provider({}, {})", self.name, self.host())
    }
}

impl Provider {
    pub fn claude() -> Provider {
        Provider { name: "Claude".into(), kind: Kind::Claude { url: None, key: None } }
    }

    pub fn compatible(name: &str, url: &str, key: Option<String>) -> Provider {
        let url = url.trim_end_matches('/').to_owned();
        Provider { name: name.into(), kind: Kind::Compatible { url, key } }
    }

    /// Claude, the usual local servers, and hosted services that have a key in the environment.
    pub fn defaults(variable: impl Fn(&str) -> Option<String>) -> Vec<Provider> {
        let mut providers = vec![
            Provider::compatible("Ollama", "http://localhost:11434/v1", None),
            Provider::compatible("LM Studio", "http://localhost:1234/v1", None),
            Provider::compatible("llama.cpp", "http://localhost:8080/v1", None),
            Provider::claude(),
        ];
        let hosted = [
            ("OpenAI", "https://api.openai.com/v1", "OPENAI_API_KEY"),
            ("OpenRouter", "https://openrouter.ai/api/v1", "OPENROUTER_API_KEY"),
        ];
        for (name, url, key) in hosted {
            if let Some(key) = variable(key).filter(|k| !k.is_empty()) {
                providers.push(Provider::compatible(name, url, Some(key)));
            }
        }
        providers
    }

    fn url(&self) -> &str {
        match &self.kind {
            Kind::Claude { url, .. } => url.as_deref().unwrap_or("https://api.anthropic.com"),
            Kind::Compatible { url, .. } => url,
        }
    }

    /// Where the text goes.
    pub fn host(&self) -> String {
        let parsed = reqwest::Url::parse(self.url()).ok();
        parsed.and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| self.url().to_owned())
    }

    /// Whether it runs on this computer, so that nothing leaves it.
    pub fn is_local(&self) -> bool {
        let host = self.host();
        let address = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
        host == "localhost" || address.is_ok_and(|a| a.is_loopback())
    }

    /// Refuses what would send a key readable by everyone on the way.
    fn check(&self) -> Result<(), String> {
        let has_key = match &self.kind {
            Kind::Claude { .. } => true,
            Kind::Compatible { key, .. } => key.is_some(),
        };
        if has_key && !self.is_local() && !self.url().starts_with("https://") {
            return Err(format!("{} needs an https address, because it uses a key", self.name));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub model: String,
    pub system: String,
    /// Starts and ends with the user, taking turns.
    pub messages: Vec<Message>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerEvent {
    Text(String),
    /// The answer is complete.
    Done,
    /// The answer stopped here. The text so far may still be useful, but is not all of it.
    Failed(String),
}

/// An answer that is being written. Dropping it stops the model.
pub struct Answer {
    pub events: mpsc::UnboundedReceiver<AnswerEvent>,
    task: JoinHandle<()>,
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Sender = mpsc::UnboundedSender<AnswerEvent>;

/// Runs requests in the background. The results can be awaited anywhere.
pub struct Client {
    runtime: Runtime,
    http: reqwest::Client,
}

impl Client {
    pub fn new() -> io::Result<Client> {
        let runtime = Builder::new_multi_thread().worker_threads(1).thread_name("ai").enable_all().build()?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            // A redirect could lead the text, or a key, somewhere the user did not choose.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(io::Error::other)?;
        Ok(Client { runtime, http })
    }

    /// The names of the models a provider has now.
    pub fn models(&self, provider: &Provider) -> impl Future<Output = Result<Vec<String>, String>> + use<> {
        let (sender, receiver) = oneshot::channel();
        let (http, provider) = (self.http.clone(), provider.clone());
        self.runtime.spawn(async move {
            let listed = async {
                provider.check()?;
                match &provider.kind {
                    Kind::Claude { url, key } => claude::models(url.as_deref(), key.as_deref()).await,
                    Kind::Compatible { url, key } => compatible::models(&http, url, key.as_deref()).await,
                }
            };
            let result = tokio::time::timeout(Duration::from_secs(10), listed).await;
            let _ = sender.send(result.unwrap_or_else(|_| Err("no answer within 10 seconds".into())));
        });
        async move { receiver.await.unwrap_or_else(|_| Err("stopped".into())) }
    }

    pub fn ask(&self, provider: &Provider, request: Request) -> Answer {
        let (sender, events) = mpsc::unbounded();
        let (http, provider) = (self.http.clone(), provider.clone());
        let task = self.runtime.spawn(async move {
            let answered = async {
                provider.check()?;
                match &provider.kind {
                    Kind::Claude { url, key } => {
                        claude::ask(url.as_deref(), key.as_deref(), request, &sender).await
                    }
                    Kind::Compatible { url, key } => {
                        compatible::ask(&http, url, key.as_deref(), request, &sender).await
                    }
                }
            };
            let last = match answered.await {
                Ok(()) => AnswerEvent::Done,
                Err(error) => AnswerEvent::Failed(error),
            };
            let _ = sender.unbounded_send(last);
        });
        Answer { events, task }
    }
}

/// Describes an error with its causes, which often say more than the error itself.
fn explain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text += &format!(": {cause_text}");
        }
        source = cause.source();
    }
    text
}

/// The replacement text in an answer that should be nothing else. Models tend to put it in a code
/// block all the same. Line breaks at the end follow the text being replaced.
pub fn replacement(answer: &str, original: &str) -> String {
    let trimmed = answer.trim();
    let inside = trimmed
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .and_then(|rest| rest.split_once('\n'))
        .map(|(_, body)| body)
        // Several blocks are an explanation, not a replacement.
        .filter(|body| !body.contains("\n```"));
    let body = inside.unwrap_or(answer).trim_start_matches(['\r', '\n']);
    let body = restore_indent(body.trim_end_matches(['\r', '\n']), original);
    let ending = &original[original.trim_end_matches(['\r', '\n']).len()..];
    body + ending
}

/// Small models often drop the indentation that the text had.
fn restore_indent(new: &str, original: &str) -> String {
    let indent = |text: &str| {
        let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
        first[..first.len() - first.trim_start().len()].to_owned()
    };
    let wanted = indent(original);
    let same_words = new.split_whitespace().eq(original.split_whitespace());
    // When only spaces changed, the indentation is what the user wanted to change.
    if wanted.is_empty() || !indent(new).is_empty() || same_words {
        return new.to_owned();
    }
    let lines =
        new.split('\n').map(|l| if l.trim().is_empty() { l.to_owned() } else { format!("{wanted}{l}") });
    lines.collect::<Vec<_>>().join("\n")
}
