//! Runs unmodified VS Code extensions.
//!
//! VS Code's own extension host runs in a Node process. This crate implements the other side of
//! its RPC protocol: what VS Code calls the "main thread". All traffic to the host goes through a
//! writer thread, so a host that is busy or hung never blocks the caller.

mod configuration;
mod connection;
mod document;
mod extension;
mod files;
mod frame;
mod host;
mod message;
pub mod protocol;
mod services;
pub mod uri;

pub use connection::{Connection, PendingCall, RpcError};
pub use extension::{Extension, ExtensionError};
pub use host::{Config, ExtensionHost, StartError};
pub use message::{Arg, Reply};
pub use services::{Diagnostic, EditRequest, Event, MessageChoice, Severity};
