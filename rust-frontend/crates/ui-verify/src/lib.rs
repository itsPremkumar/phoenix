//! Verification tooling for the rust frontend.

pub mod diagnostics;
pub mod hardcode;
pub mod harness;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod readonly;
pub mod script;
pub mod snapshot;

/// Default UI configuration path, relative to the repository root.
pub const DEFAULT_CONFIG_PATH: &str = "rust-frontend/config/ui.toml";
