pub use phoenix_api_cognitive::cognitive;
pub use phoenix_api_collaboration::collaboration;
pub use phoenix_api_core::core;
pub mod parity;
pub mod company;
pub mod models_quota_claims;
pub use phoenix_api_evolution::evolution;
pub use phoenix_api_execution::execution;
pub use phoenix_api_governance::governance;
pub mod integrations;

pub use self::cognitive::{
    agent_memory, autopilot, brain, context_windows, experience, graph, letta, memory, plan_mode,
    proactive,
};
pub use self::collaboration::{
    arena, assistants, capability_mesh, council, delegation, experts, group_coordination, groups,
    groups_nested, peers, subagent_batches, supervision, teams,
};
pub use self::core::{auth, models, policy, self_status, sessions, threads, usage};
// `company` itself is declared as `pub mod company;` above; the inner
// `company::company` submodule stays reachable as `routes::company::company`.
pub use self::company::{
    apex, companies, company_blueprints, enterprise_pipeline, enterprise_releases, war_rooms,
    workforce, workforce_restart_recovery,
};
pub use self::evolution::{adaptive, evolution_adaptive, harness, learning, recipes, skills};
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

// Shared route helpers moved to `phoenix-api-kernel`; re-exported here so
// historical `crate::routes::*` paths keep working.
pub(crate) use phoenix_api_kernel::{kv_read, kv_write};
pub use phoenix_api_kernel::iso_now;

// Shared preamble for the many handlers that need the capability ledger.
// The macro moved to `phoenix-api-kernel`; kept here under the historical path.
pub(crate) use phoenix_api_kernel::require_ledger;

/// Error response shape used by route handlers: `{"error": message}`.
/// Deliberately distinct from `crate::api_error`, which emits `{"detail": ...}`
/// for the main API — merging the two would change observable JSON.
pub(crate) use phoenix_api_kernel::api_error_json;

/// Shared read-only permission check used by the enterprise/parity route modules.
pub fn require_workflows_read(
    state: &crate::AppState,
    principal: &phoenix_security::identity::Principal,
) -> Result<(), axum::response::Response> {
    crate::routes::browser::require_permission(
        state,
        principal,
        phoenix_security::identity::Resource::Workflows,
        phoenix_security::identity::Action::Read,
    )
}