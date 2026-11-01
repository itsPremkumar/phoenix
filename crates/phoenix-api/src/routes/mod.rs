//! HTTP route modules organized into clean domain-driven subdirectories.
//!
//! Each directory owns one domain:
//! - `core`: Essential runtime primitives (auth, threads, sessions, models, policy, usage)
//! - `enterprise`: Company OS, companies, blueprints, workforce, apex, war rooms
//! - `collaboration`: Subagent batches, supervision, delegation, groups, teams, councils
//! - `cognitive`: Deliberation, memory, letta, context archival, brain, proactive
//! - `evolution`: Self-evolution, adaptive tuning, learning, skills, recipes, harness
//! - `governance`: Audit, effects, estop, invariants, repair, quality, contracts
//! - `integrations`: Channels, webhooks, commands, browser, voice, automations
//! - `execution`: Workflows, control plane, checkpoints, projects, repo map, repo twin
//! - `parity`: Legacy compatibility parity surface

pub mod cognitive;
pub mod collaboration;
pub mod core;
pub mod enterprise;
pub mod evolution;
pub mod execution;
pub mod governance;
pub mod integrations;
pub mod parity;

// Backward-compatible re-exports for flat imports:
pub use self::cognitive::*;
pub use self::collaboration::*;
pub use self::core::*;
pub use self::enterprise::*;
pub use self::evolution::*;
pub use self::execution::*;
pub use self::governance::*;
pub use self::integrations::*;

use crate::AppState;

/// Read one durable key/value record from the selected primary datastore.
pub(crate) async fn kv_read(state: &AppState, key: &str) -> phoenix_core::Result<Option<String>> {
    state.auth.identity().kv_get(key).await
}

/// Write one durable key/value record to the selected primary datastore.
pub(crate) async fn kv_write(state: &AppState, key: &str, value: &str) -> phoenix_core::Result<()> {
    state.auth.identity().kv_set(key, value).await
}

/// Current UTC timestamp in the API's ISO 8601 response format.
pub(crate) fn iso_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
