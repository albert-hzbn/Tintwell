//! RPC messages, matching `rpcProtocol.ts`.

use std::io;

use serde_json::Value;

use crate::frame::invalid;

/// One argument of a request. JSON cannot carry `undefined` or binary data.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Json(Value),
    Buffer(Vec<u8>),
    /// JSON holding `{"$$ref$$": n}` where buffer `n` belongs.
    JsonWithBuffers(Value, Vec<Vec<u8>>),
    Undefined,
}

impl Arg {
    /// The JSON value, or null for binary data and `undefined`.
    pub fn json(&self) -> &Value {
        match self {
            Arg::Json(v) | Arg::JsonWithBuffers(v, _) => v,
            Arg::Buffer(_) | Arg::Undefined => &Value::Null,
        }
    }
}

impl<T: Into<Value>> From<T> for Arg {
    fn from(value: T) -> Self {
        Arg::Json(value.into())
    }
}

/// A successful result, with the same cases as an argument.
pub type Reply = Arg;

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Request {
        id: u32,
        service: u8,
        method: String,
        args: Vec<Arg>,
        cancellable: bool,
    },
    Acknowledged {
        id: u32,
    },
    Cancel {
        id: u32,
    },
    ReplyOk {
        id: u32,
        value: Reply,
    },
    /// The error as VS Code serialises it: usually an object with `name`, `message` and `stack`.
    ReplyErr {
        id: u32,
        error: Value,
    },
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer(vec![]);
        match self {
            Message::Request { id, service, method, args, cancellable } => {
                let simple = args.iter().all(|a| matches!(a, Arg::Json(_)));
                out.header(if simple { 1 } else { 3 } + *cancellable as u8, *id);
                out.0.push(*service);
                out.0.push(method.len().try_into().expect("method names are short"));
                out.0.extend(method.as_bytes());
                if simple {
                    out.json(&Value::Array(args.iter().map(|a| a.json().clone()).collect()));
                } else {
                    out.0.push(args.len().try_into().expect("methods have few arguments"));
                    args.iter().for_each(|arg| out.arg(arg));
                }
            }
            Message::Acknowledged { id } => out.header(5, *id),
            Message::Cancel { id } => out.header(6, *id),
            Message::ReplyOk { id, value } => match value {
                Arg::Undefined => out.header(7, *id),
                Arg::Buffer(bytes) => {
                    out.header(8, *id);
                    out.bytes(bytes);
                }
                Arg::Json(value) => {
                    out.header(9, *id);
                    out.json(value);
                }
                Arg::JsonWithBuffers(value, buffers) => {
                    out.header(10, *id);
                    out.json_with_buffers(value, buffers);
                }
            },
            Message::ReplyErr { id, error: Value::Null } => out.header(12, *id),
            Message::ReplyErr { id, error } => {
                out.header(11, *id);
                out.json(error);
            }
        }
        out.0
    }

    pub fn decode(bytes: &[u8]) -> io::Result<Message> {
        let mut input = Reader(bytes);
        let kind = input.u8()?;
        let id = input.u32()?;
        Ok(match kind {
            1..=4 => {
                let service = input.u8()?;
                let len = input.u8()? as usize;
                let method = String::from_utf8_lossy(input.take(len)?).into_owned();
                let args = if kind <= 2 {
                    match input.json()? {
                        Value::Array(args) => args.into_iter().map(Arg::Json).collect(),
                        _ => return Err(invalid("arguments are not an array".into())),
                    }
                } else {
                    (0..input.u8()?).map(|_| input.arg()).collect::<io::Result<_>>()?
                };
                Message::Request { id, service, method, args, cancellable: kind % 2 == 0 }
            }
            5 => Message::Acknowledged { id },
            6 => Message::Cancel { id },
            7 => Message::ReplyOk { id, value: Arg::Undefined },
            8 => Message::ReplyOk { id, value: Arg::Buffer(input.bytes()?.to_vec()) },
            9 => Message::ReplyOk { id, value: Arg::Json(input.json()?) },
            10 => Message::ReplyOk { id, value: input.json_with_buffers()? },
            11 => Message::ReplyErr { id, error: input.json()? },
            12 => Message::ReplyErr { id, error: Value::Null },
            other => return Err(invalid(format!("unknown message type {other}"))),
        })
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn header(&mut self, kind: u8, id: u32) {
        self.0.push(kind);
        self.0.extend(id.to_be_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend((bytes.len() as u32).to_be_bytes());
        self.0.extend(bytes);
    }

    fn json(&mut self, value: &Value) {
        self.bytes(value.to_string().as_bytes());
    }

    fn json_with_buffers(&mut self, value: &Value, buffers: &[Vec<u8>]) {
        self.0.extend((buffers.len() as u32).to_be_bytes());
        self.json(value);
        buffers.iter().for_each(|b| self.bytes(b));
    }

    fn arg(&mut self, arg: &Arg) {
        match arg {
            Arg::Json(value) => {
                self.0.push(1);
                self.json(value);
            }
            Arg::Buffer(bytes) => {
                self.0.push(2);
                self.bytes(bytes);
            }
            Arg::JsonWithBuffers(value, buffers) => {
                self.0.push(3);
                self.json_with_buffers(value, buffers);
            }
            Arg::Undefined => self.0.push(4),
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> io::Result<&'a [u8]> {
        let (head, tail) =
            self.0.split_at_checked(len).ok_or_else(|| invalid("message is truncated".into()))?;
        self.0 = tail;
        Ok(head)
    }

    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn bytes(&mut self) -> io::Result<&'a [u8]> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    fn json(&mut self) -> io::Result<Value> {
        Ok(serde_json::from_slice(self.bytes()?)?)
    }

    fn json_with_buffers(&mut self) -> io::Result<Arg> {
        let count = self.u32()?;
        let value = self.json()?;
        let buffers = (0..count).map(|_| Ok(self.bytes()?.to_vec())).collect::<io::Result<_>>()?;
        Ok(Arg::JsonWithBuffers(value, buffers))
    }

    fn arg(&mut self) -> io::Result<Arg> {
        Ok(match self.u8()? {
            1 => Arg::Json(self.json()?),
            2 => Arg::Buffer(self.bytes()?.to_vec()),
            3 => self.json_with_buffers()?,
            4 => Arg::Undefined,
            other => return Err(invalid(format!("unknown argument type {other}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn samples() -> Vec<Message> {
        let request = |args, cancellable| Message::Request {
            id: 7,
            service: 200,
            method: "$do".into(),
            args,
            cancellable,
        };
        let mixed = vec![
            Arg::Json(json!({"é": [1, null]})),
            Arg::Undefined,
            Arg::Buffer(vec![0, 255]),
            Arg::JsonWithBuffers(json!({"$$ref$$": 0}), vec![vec![1, 2, 3], vec![]]),
        ];
        vec![
            request(vec![], false),
            request(vec![json!("x").into(), json!(2).into()], true),
            request(mixed.clone(), false),
            request(mixed.clone(), true),
            Message::Acknowledged { id: u32::MAX },
            Message::Cancel { id: 0 },
            Message::ReplyOk { id: 1, value: mixed[0].clone() },
            Message::ReplyOk { id: 1, value: mixed[1].clone() },
            Message::ReplyOk { id: 1, value: mixed[2].clone() },
            Message::ReplyOk { id: 1, value: mixed[3].clone() },
            Message::ReplyErr { id: 1, error: json!({"message": "no"}) },
            Message::ReplyErr { id: 1, error: Value::Null },
        ]
    }

    #[test]
    fn messages_round_trip() {
        for message in samples() {
            assert_eq!(Message::decode(&message.encode()).unwrap(), message);
        }
    }

    #[test]
    fn damaged_messages_are_errors_not_panics() {
        for message in samples() {
            let bytes = message.encode();
            for len in 0..bytes.len() {
                let _ = Message::decode(&bytes[..len]);
            }
            for at in 0..bytes.len() {
                for value in [0, 1, 127, 255] {
                    let mut damaged = bytes.clone();
                    damaged[at] = value;
                    let _ = Message::decode(&damaged);
                }
            }
        }
    }
}
