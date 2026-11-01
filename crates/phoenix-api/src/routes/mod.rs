//! HTTP route modules.
//!
//! Each module owns one domain. The shared [`crate::AppState`] carries the services every
//! route needs, and [`crate::Principal`] is the resolved identity of the caller.

pub mod a2a;
pub mod adaptive;
pub mod agent_memory;
pub mod apex;
pub mod arena;
pub mod assistants;
pub mod audit;
pub mod auth;
pub mod automations;
pub mod autopilot;
pub mod batches;
pub mod brain;
pub mod browser;
pub mod browser_stream;
pub mod capability_mesh;
pub mod captures;
pub mod channels;
pub mod checkpoints;
pub mod command_handlers;
pub mod commands;
pub mod companies;
pub mod company;
pub mod company_blueprints;
pub mod context_windows;
pub mod contracts;
pub mod control_plane;
pub mod council;
pub mod cron;
pub mod effects;
pub mod engines;
pub mod estop;
pub mod evidence;
pub mod evolution;
pub mod evolution_adaptive;
pub mod enterprise_pipeline;
pub mod enterprise_releases;
pub mod experience;
pub mod experts;
pub mod goal_integrity;
pub mod graph;
pub mod group_coordination;
pub mod groups;
pub mod groups_nested;
pub mod harness;
pub mod hashline;
pub mod invariants;
pub mod inventory;
pub mod learning;
pub mod letta;
pub mod lifecycle;
pub mod memory;
pub mod models;
pub mod multimodal_voice;
pub(crate) mod voice_session;
pub mod mcp_tasks;
pub mod mods;
pub mod operations;
pub mod operator;
pub mod parity;
pub mod peers;
pub mod plan_mode;
pub mod policy;
pub mod proactive;
pub mod project_instructions;
pub mod projects;
pub mod quality;
pub mod recipes;
pub mod repair;
pub mod repo_map;
pub mod repo_twin;
pub mod self_status;
pub mod sessions;
pub mod skills;
pub mod subagent_batches;
pub mod supervision;
pub mod teams;
pub mod threads;
pub mod tool_permissions;
pub mod usage;
pub mod war_rooms;
pub mod webhooks;
pub mod workflows;
pub mod workforce;
pub mod workforce_restart_recovery;
pub mod world;

use crate::AppState;

/// Read one durable key/value record from the selected primary datastore.
///
/// The identity repository uses the SurrealDB `kv` table when SurrealDB is
/// selected. The SQLite compatibility route retains its existing key/value
/// table, without introducing a second store for SurrealDB deployments.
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
