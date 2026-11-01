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
pub use self::cognitive::{
    agent_memory, autopilot, brain, context_windows, experience, graph, letta, memory, plan_mode,
    proactive,
};
pub use self::collaboration::{
    arena, assistants, capability_mesh, council, delegation, experts, group_coordination, groups,
    groups_nested, peers, subagent_batches, supervision, teams,
};
pub use self::core::{auth, models, policy, self_status, sessions, threads, usage};
pub use self::enterprise::{
    apex, companies, company, company_blueprints, enterprise_pipeline, enterprise_releases,
    war_rooms, workforce, workforce_restart_recovery,
};
pub use self::evolution::{
    adaptive, evolution_adaptive, harness, learning, recipes, skills,
};
pub use self::execution::{
    checkpoints, control_plane, engines, hashline, lifecycle, mods, operations, operator,
    project_instructions, projects, repo_map, repo_twin, workflows, world,
};
pub use self::governance::{
    audit, batches, contracts, effects, estop, evidence, goal_integrity, invariants, inventory,
    quality, repair,
};
pub use self::integrations::{
    a2a, automations, browser, browser_stream, captures, channels, command_handlers, commands,
    cron, mcp_tasks, multimodal_voice, tool_permissions, voice_session, webhooks,
};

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
