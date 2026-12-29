#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod linux;

// Changed for Tintwell, see CHANGES.md in the folder of this crate.
pub use linux::{current_platform, linux_platform, read_from_primary_async};
