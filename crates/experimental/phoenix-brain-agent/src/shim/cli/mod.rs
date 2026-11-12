//! CLI shim — the command-surface helpers tools invoke in-process.
//!
//! The upstream crate shipped a `cli` binary surface; the port's tools call
//! the small pieces they need directly instead of shelling out. The
//! interactive binary itself lives in the host.

pub mod session_resolve;
pub mod tool_setup;

/// The models the bundled Claude CLI reports. Re-exported as a wrapper
/// because the source function is `pub(crate)`.
pub fn available_models() -> Vec<String> {
    crate::provider::claude_cli::available_models()
}
