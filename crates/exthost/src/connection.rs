use std::{
    collections::HashMap,
    fmt,
    io::{self, BufReader, BufWriter, Read, Write},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

use serde_json::{Value, json};

use crate::{
    Arg, Reply,
    frame::{Frame, FrameKind},
    message::Message,
    protocol::{Service, main_thread},
};

/// VS Code closes connections that are silent for 20 seconds.
const KEEP_ALIVE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub enum RpcError {
    /// The extension host answered with an error.
    Remote(Value),
    TimedOut,
    Closed,
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RpcError::Remote(error) => match error["message"].as_str() {
                Some(message) => f.write_str(message),
                None => write!(f, "{error}"),
            },
            RpcError::TimedOut => f.write_str("the extension host did not answer in time"),
            RpcError::Closed => f.write_str("the extension host is not running"),
        }
    }
}

impl std::error::Error for RpcError {}

type Outcome = Result<Reply, RpcError>;

/// Answers calls from the extension host. Runs on the reader thread, so it must not block.
pub(crate) trait Handler: Send + 'static {
    fn call(&mut self, service: &'static Service, method: &str, args: Vec<Arg>, answer: Answer);
    fn closed(&mut self);
}

/// The right to answer one call. It may be kept and used later, for example by a dialog.
pub(crate) struct Answer {
    id: u32,
    connection: Connection,
}

impl Answer {
    pub fn ok(self, value: impl Into<Reply>) {
        self.connection.send(Message::ReplyOk { id: self.id, value: value.into() });
    }

    pub fn done(self) {
        self.ok(Reply::Undefined);
    }

    pub fn error(self, name: &str, message: impl Into<String>) {
        let error = json!({ "$isError": true, "name": name, "message": message.into(), "stack": "" });
        self.connection.send(Message::ReplyErr { id: self.id, error });
    }

    pub fn result(self, result: Outcome) {
        match result {
            Ok(value) => self.ok(value),
            Err(RpcError::Remote(error)) => self.connection.send(Message::ReplyErr { id: self.id, error }),
            Err(error) => self.error("Error", error.to_string()),
        }
    }
}

enum Outgoing {
    Frame(FrameKind, Vec<u8>),
    Close,
}

struct Shared {
    outgoing: Sender<Outgoing>,
    next_id: AtomicU32,
    /// The highest regular frame received, reported back to the host.
    received: AtomicU32,
    pending: Mutex<Pending>,
}

#[derive(Default)]
struct Pending {
    closed: bool,
    calls: HashMap<u32, Box<dyn FnOnce(Outcome) + Send>>,
}

#[derive(Clone)]
pub struct Connection(Arc<Shared>);

impl Connection {
    /// Creates the connection and starts its writer. Reading starts with `listen`.
    pub(crate) fn new(output: impl Write + Send + 'static) -> Connection {
        let (outgoing, queue) = mpsc::channel();
        let shared = Arc::new(Shared {
            outgoing,
            next_id: AtomicU32::new(1),
            received: AtomicU32::new(0),
            pending: Mutex::default(),
        });
        let received = Arc::downgrade(&shared);
        thread::Builder::new()
            .name("exthost-write".into())
            .spawn(move || {
                let ack = || received.upgrade().map_or(0, |s| s.received.load(Ordering::Relaxed));
                // Errors mean the host is gone, which the reader reports.
                let _ = write_loop(BufWriter::new(output), queue, ack);
            })
            .expect("could not start a thread");
        Connection(shared)
    }

    /// Starts dispatching. `first` receives regular payloads until it returns true.
    pub(crate) fn listen(
        &self,
        input: impl Read + Send + 'static,
        mut first: impl FnMut(&Connection, &[u8]) -> bool + Send + 'static,
        mut handler: impl Handler,
    ) {
        let this = self.clone();
        thread::Builder::new()
            .name("exthost-read".into())
            .spawn(move || {
                let mut input = BufReader::new(input);
                let mut ready = false;
                while let Ok(frame) = Frame::read(&mut input) {
                    match frame.kind {
                        FrameKind::Regular => {
                            this.0.received.store(frame.id, Ordering::Relaxed);
                            this.send_frame(FrameKind::Ack, vec![]);
                        }
                        FrameKind::Disconnect => break,
                        // The rest manage reconnection, which a local socket does not need.
                        _ => continue,
                    }
                    if !ready {
                        ready = first(&this, &frame.data);
                    } else if this.receive(&frame.data, &mut handler).is_err() {
                        break; // Out of sync: nothing after this can be trusted.
                    }
                }
                this.close();
                handler.closed();
            })
            .expect("could not start a thread");
    }

    fn receive(&self, data: &[u8], handler: &mut impl Handler) -> io::Result<()> {
        match Message::decode(data)? {
            Message::Request { id, service, method, args, .. } => {
                self.send(Message::Acknowledged { id });
                let answer = Answer { id, connection: self.clone() };
                match main_thread::ALL.iter().find(|s| s.id == service) {
                    Some(service) => handler.call(service, &method, args, answer),
                    None => answer.error("Error", format!("unknown service {service}")),
                }
            }
            Message::ReplyOk { id, value } => self.finish(id, Ok(value)),
            Message::ReplyErr { id, error } => self.finish(id, Err(RpcError::Remote(error))),
            // Our calls into the editor finish quickly, so there is nothing to cancel yet.
            Message::Acknowledged { .. } | Message::Cancel { .. } => {}
        }
        Ok(())
    }

    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.0.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn finish(&self, id: u32, outcome: Outcome) {
        let call = self.pending().calls.remove(&id);
        if let Some(call) = call {
            call(outcome);
        }
    }

    fn close(&self) {
        let calls = {
            let mut pending = self.pending();
            pending.closed = true;
            std::mem::take(&mut pending.calls)
        };
        calls.into_values().for_each(|call| call(Err(RpcError::Closed)));
        let _ = self.0.outgoing.send(Outgoing::Close);
    }

    pub(crate) fn send_frame(&self, kind: FrameKind, data: Vec<u8>) {
        let _ = self.0.outgoing.send(Outgoing::Frame(kind, data));
    }

    fn send(&self, message: Message) {
        self.send_frame(FrameKind::Regular, message.encode());
    }

    /// Calls the extension host and runs `then` with the outcome, on another thread.
    pub(crate) fn call_then(
        &self,
        service: Service,
        method: &str,
        args: Vec<Arg>,
        then: impl FnOnce(Outcome) + Send + 'static,
    ) -> u32 {
        let known = service.methods.iter().find(|m| m.name == method);
        let known = known.unwrap_or_else(|| panic!("{} has no method {method}", service.name));
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = self.pending();
            if pending.closed {
                drop(pending);
                then(Err(RpcError::Closed));
                return id;
            }
            pending.calls.insert(id, Box::new(then));
        }
        self.send(Message::Request {
            id,
            service: service.id,
            method: method.into(),
            args,
            cancellable: known.cancellable,
        });
        id
    }

    /// Starts a call. Drop the result to ignore it.
    pub fn call(&self, service: Service, method: &str, args: Vec<Arg>) -> PendingCall {
        let (sender, outcome) = mpsc::channel();
        let id = self.call_then(service, method, args, move |outcome| {
            let _ = sender.send(outcome);
        });
        PendingCall { id, outcome, connection: self.clone() }
    }
}

pub struct PendingCall {
    id: u32,
    outcome: Receiver<Outcome>,
    connection: Connection,
}

impl PendingCall {
    /// Waits for the result. On timeout the call is cancelled and a late answer is ignored.
    pub fn wait(self, timeout: Duration) -> Outcome {
        match self.outcome.recv_timeout(timeout) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Disconnected) => Err(RpcError::Closed),
            Err(RecvTimeoutError::Timeout) => {
                self.cancel();
                Err(RpcError::TimedOut)
            }
        }
    }

    pub fn cancel(self) {
        if self.connection.pending().calls.remove(&self.id).is_some() {
            self.connection.send(Message::Cancel { id: self.id });
        }
    }
}

fn write_loop(
    mut output: impl Write,
    queue: Receiver<Outgoing>,
    received: impl Fn() -> u32,
) -> io::Result<()> {
    let mut last_id = 0;
    let mut acknowledged = 0;
    loop {
        // Flush only when there is nothing more to send, so bursts share system calls.
        let next = match queue.try_recv() {
            Ok(next) => next,
            Err(_) => {
                output.flush()?;
                match queue.recv_timeout(KEEP_ALIVE) {
                    Ok(next) => next,
                    Err(RecvTimeoutError::Timeout) => Outgoing::Frame(FrameKind::KeepAlive, vec![]),
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        };
        let Outgoing::Frame(kind, data) = next else { return output.flush() };
        let ack = received();
        if kind == FrameKind::Ack && ack == acknowledged {
            continue; // An earlier frame already carried it.
        }
        acknowledged = ack;
        let id = if kind == FrameKind::Regular {
            last_id += 1;
            last_id
        } else {
            0
        };
        Frame { kind, id, ack, data }.write(&mut output)?;
    }
}
