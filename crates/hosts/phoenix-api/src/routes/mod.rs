pub mod cognitive;
pub mod collaboration;
pub mod core;
pub mod company;
pub mod evolution;
pub mod execution;
pub mod governance;
pub mod integrations;
pub mod parity;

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

use crate::AppState;

pub(crate) async fn kv_read(state: &AppState, key: &str) -> phoenix_core::Result<Option<String>> {
    state.auth.identity().kv_get(key).await
}

pub(crate) async fn kv_write(state: &AppState, key: &str, value: &str) -> phoenix_core::Result<()> {
    state.auth.identity().kv_set(key, value).await
}

pub(crate) fn iso_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

// Shared preamble for the many handlers that need the capability ledger.
// Expands to the exact four lines it replaces; args are passed verbatim so
// callers with already-borrowed state/principal keep their original form.
macro_rules! require_ledger {
    ($bind:ident, $state:expr, $principal:expr) => {
        let $bind = match ledger_for($state, $principal) {
            Ok($bind) => $bind,
            Err(response) => return response,
        };
    };
}
pub(crate) use require_ledger;

/// Error response shape used by route handlers: `{"error": message}`.
/// Deliberately distinct from `crate::api_error`, which emits `{"detail": ...}`
/// for the main API — merging the two would change observable JSON.
pub(crate) fn api_error_json(
    status: axum::http::StatusCode,
    message: impl Into<String>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    (status, axum::Json(serde_json::json!({"error": message.into()}))).into_response()
}

/// Shared read-only permission check used by the enterprise/parity route modules.
pub(crate) fn require_workflows_read(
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