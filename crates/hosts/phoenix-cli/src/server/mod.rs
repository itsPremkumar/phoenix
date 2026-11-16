//! Server daemon, background services, and protocol adapters.

pub mod acp;
pub mod app_server;
pub mod app_server_client;
pub mod serve;
pub mod service;
pub mod setup;
pub mod store;
pub mod superagent_intelligence;
pub mod superagent_runtime;
pub mod tray;
pub mod surreal_sidecar;

/// Compatibility path for the CLI TUI command, whose implementation lives under `commands`.
pub mod tui {
    pub use crate::commands::tui::*;
}
