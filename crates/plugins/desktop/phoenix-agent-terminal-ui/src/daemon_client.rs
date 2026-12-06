//! Compatibility shim for the extracted daemon client.
//!
//! The implementation lives in `phoenix-tui-daemon-client`; `lib.rs` re-exports
//! it as `crate::daemon_client`. This file only forwards the public surface so
//! the historical module path keeps resolving.

pub use phoenix_tui_daemon_client::daemon_client::*;
