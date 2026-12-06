//! Compatibility shim for the extracted direct transport.
//!
//! The implementation lives in `phoenix-tui-daemon-client`; `lib.rs` re-exports
//! it as `crate::direct_transport`. This file only forwards the public surface
//! so the historical module path keeps resolving.

pub use phoenix_tui_daemon_client::direct_transport::*;
