#![forbid(unsafe_code)]

pub use phoenix_api_kernel::{auth, ownership};
pub mod plugin;
pub mod route_origin;
pub mod routes;
pub mod runtime_config_state;
pub mod server;

pub use plugin::ApiPlugin;
pub use route_origin::{RouteAssemblyReport, RouteOrigin};

pub use phoenix_company::{self as company_plugin, CompanyPlugin};
pub use phoenix_evolution::{self as evolution_plugin, EvolutionPlugin};
pub use phoenix_fleet::{self as fleet_plugin, FleetPlugin};
pub use phoenix_governance::{self as governance_plugin, GovernancePlugin};
pub use phoenix_memory::cognition_engine::{self as cognition_plugin, CognitionPlugin};
pub use phoenix_workforce::{self as workforce_plugin, WorkforcePlugin};
#[cfg(test)]
mod approval_tests;
pub use phoenix_api_kernel::background_jobs;
mod frontend;
pub use phoenix_api_company_workforce::bot_roster;
pub use phoenix_api_company_workforce::bot_settings;
pub use phoenix_api_company_workforce::workforce;
pub use phoenix_api_kernel::http_security;
pub use phoenix_api_kernel::workflow_executor;

use axum::{
    extract::{Extension, Path, Query, Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive},
        IntoResponse, Response, Sse,
    },
    routing::get,
    Json, Router,
};
use futures_util::StreamExt;
use phoenix_agent::runs_surface::message_json;
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::{ApprovalId, Correlation, GoalId, PhoenixError, RunId, TaskId, ThreadId};
use phoenix_memory::{MemoryKind, MemoryService};
use phoenix_models::ModelRouter;
use phoenix_plugins::PluginStatus;
use phoenix_storage_surrealdb::{GoalRow, RunRepository, Store, TaskRow};
use phoenix_tools::ToolRegistry;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::str::FromStr;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tracing::Instrument as _;

use crate::auth::AuthService;
use crate::runtime_config_state::RuntimeConfigState;

/// Peer-discovery runtime lives in `routes::parity::peer_discovery` — re-exported
/// here so AppState, bootstrap and every route family share one type.
pub use phoenix_api_kernel::PeerDiscoveryRuntime;
pub use phoenix_api_shared_helpers::{approval_json, parse_goal_task_ids, resolve_owner};

pub use phoenix_api_kernel::{
    apply_goal_plan, generate_goal_plan, GoalPlanRequest, PlannedRoute, PlannedTask,
};
pub use phoenix_api_kernel::{
    memory_owner_for_principal, AppState, AppStateFields, Principal, RequireAuth, ScopedAppState,
};

pub fn router(
    store: Store,
    config: Config,
    model_router: ModelRouter,
    tools: ToolRegistry,
) -> Router {
    router_with_plugin_status(store, config, model_router, tools, Vec::new())
}

pub fn router_with_plugin_status(
    store: Store,
    config: Config,
    model_router: ModelRouter,
    tools: ToolRegistry,
    plugin_statuses: Vec<PluginStatus>,
) -> Router {
    router_with_automations(
        store.clone(),
        config,
        model_router,
        tools,
        plugin_statuses,
        phoenix_scheduler::automations::AutomationService::new(std::sync::Arc::new(store)),
    )
}

pub fn router_with_automations(
    store: Store,
    config: Config,
    model_router: ModelRouter,
    tools: ToolRegistry,
    plugin_statuses: Vec<PluginStatus>,
    automations: phoenix_scheduler::automations::AutomationService,
) -> Router {
    router_with_extras(
        store,
        config,
        model_router,
        tools,
        plugin_statuses,
        Extras {
            plugin_routes: Vec::new(),
            plugin_health_checker: None,
            capability_ledger: None,
            workflow_executor: None,
            parity_routes: None,
            durable: None,
            autopilot: None,
            automations: Some(automations),
            capture: None,
            letta: None,
            graph: None,
            memory_service: None,
            memory_repository: None,
            conversation_repository: None,
            cross_session_repository: None,
            session_search_repository: None,
            context_window_repository: None,
            run_repository: None,
            routing_repository: None,
            bot_repository: None,
            delegation_repository: None,
            swarm_repository: None,
            agent_message_repository: None,
            bot_config_repository: None,
            managed_subagent_repository: None,
            task_repository: None,
            mcp_task_repository: None,
            war_room_repository: None,
            mcp_task_worker_available: false,
            task_worker_available: false,
            goal_repository: None,
            goal_contract_repository: None,
            tool_ledger_repository: None,
            approval_repository: None,
            identity_repository: None,
            ownership_repository: None,
            usage_repository: None,
            audit_repository: None,
            scheduled_job_repository: None,
            cron_repository: None,
            notification_repository: None,
            operations_repository: None,
            repair_repository: None,
            estop_repository: None,
            mod_repository: None,
            skill_repository: None,
            assistant_repository: None,
            evolution_repository: None,
            capability_repository: None,
            learning_repository: None,
            workflow_repository: None,
            group_graph_repository: None,
            project_repository: None,
            proactive_candidate_repository: None,
            peer_repository: None,
            health_repository: None,
            scorecard_repository: None,
            artifact_repository: None,
            file_intent_repository: None,
            plan_evolution_repository: None,
            assessment_repository: None,
            scope_repository: None,
            worktree_repository: None,
            session_snapshot_repository: None,
            provider_diagnostics_repository: None,
            run_recovery_repository: None,
            overnight_run_repository: None,
            company_os_repository: None,
            runtime_config: None,
            runtime_config_reload: None,
        },
    )
}

pub use phoenix_api_kernel::{Extras, PluginApiRoutes, RuntimeConfigReload};

/// The runtime-config adapter for one router assembly.
///
/// A host coordinator is the single authority when present: the adapter reads
/// its published snapshot, so watcher and admin-API reloads reach routes
/// without a restart. Without one (tests and hosts that have no coordinator)
/// the boot configuration is rebuilt into a local snapshot.
fn runtime_config_state(extras: &Extras, config: &Config) -> RuntimeConfigState {
    match &extras.runtime_config {
        Some(coordinator) => {
            RuntimeConfigState::from_coordinator(std::sync::Arc::clone(coordinator), config)
        }
        None => RuntimeConfigState::from_boot(config),
    }
}

pub fn router_with_extras(
    store: Store,
    config: Config,
    model_router: ModelRouter,
    mut tools: ToolRegistry,
    plugin_statuses: Vec<PluginStatus>,
    mut extras: Extras,
) -> Router {
    let subagent_batch_recovery_notify = std::sync::Arc::new(tokio::sync::Notify::new());
    let _peer_agent_turn_capacity = config.peer_network.max_agent_turns_in_flight.clamp(1, 64);
    let background_job_capacity = config.server.max_in_flight_runs;
    let background_job_queue_capacity = background_job_capacity
        .saturating_mul(32usize)
        .max(background_job_capacity);
    let plugin_routes = std::mem::take(&mut extras.plugin_routes);
    let (self_authed_routes, plugin_routes): (Vec<PluginApiRoutes>, Vec<PluginApiRoutes>) =
        plugin_routes
            .into_iter()
            .partition(|surface| surface.plugin_id == "phoenix.swarm.core");
    tools
        .register_plugin_tool(std::sync::Arc::new(
            routes::subagent_batches::BatchTaskTool::new(
                config.clone(),
                extras.capability_ledger.clone(),
                extras.conversation_repository.clone(),
                extras.bot_repository.clone(),
                subagent_batch_recovery_notify.clone(),
            ),
        ))
        .unwrap_or_else(|error| panic!("failed to register the durable batch tool: {error}"));
    tools
        .register_plugin_tool(std::sync::Arc::new(
            phoenix_tools::bot_work_journal::BotWorkJournalTool::new(
                extras.capability_ledger.clone(),
                extras.bot_repository.clone(),
            ),
        ))
        .unwrap_or_else(|error| {
            panic!("failed to register the SurrealDB bot journal tool: {error}")
        });
    if let Some(repository) = extras.session_search_repository.clone() {
        tools = tools.with_session_search_repository(repository);
    }
    if let Some(repository) = extras.artifact_repository.clone() {
        tools = tools.with_artifact_repository(repository);
    }
    if let Some(repository) = extras.file_intent_repository.clone() {
        tools = tools.with_file_intent_repository(repository);
    }
    let origins = config
        .server
        .cors_origins
        .iter()
        .filter_map(|origin| origin.parse().ok())
        .collect::<Vec<_>>();
    let cors = if origins.is_empty() {
        CorsLayer::new()
    } else {
        CorsLayer::new().allow_origin(AllowOrigin::list(origins))
    };
    let mut configured_secrets: Vec<&str> = config
        .providers
        .iter()
        .flat_map(|provider| {
            std::iter::once(provider.api_key.expose())
                .chain(provider.headers.values().map(String::as_str))
        })
        .collect();
    if let Some(token) = config.server.api_token.as_ref() {
        configured_secrets.push(token.expose());
    }
    let memory_redactor =
        std::sync::Arc::new(phoenix_security::Redactor::new().with_secrets(&configured_secrets));
    let memory = if let Some(service) = extras.memory_service.as_ref() {
        service
            .as_ref()
            .clone()
            .with_redactor(memory_redactor.clone())
    } else {
        let base_memory = match extras.memory_repository.clone() {
            Some(repository) => MemoryService::with_repository(repository),
            None => MemoryService::new(std::sync::Arc::new(store.clone())),
        };
        base_memory
            .with_redactor(memory_redactor)
            .with_configured_policy(&config.memory)
            .with_embedder(phoenix_memory::embedder_for(&config))
    };
    let approval_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::ApprovalRepository> =
        extras
            .approval_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(store.clone()));
    let api_token = config.server.api_token.clone();
    let auth_enabled = config.auth.enabled;
    let auth = match extras.identity_repository.clone() {
        Some(repository) => AuthService::with_repository(&config, repository),
        None => AuthService::new(store.clone(), &config),
    }
    .unwrap_or_else(|error| panic!("failed to initialize the authentication service: {error}"));
    let auth_for_middleware = auth.clone();
    let browser_origin_policy = std::sync::Arc::new(config.server.clone());
    let voice_tickets = routes::voice_session::VoiceTickets::default();
    let middleware_voice_tickets = voice_tickets.clone();
    let ownership_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::OwnershipRepository> =
        extras
            .ownership_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(store.clone()));
    let state_ownership_repository = ownership_repository.clone();
    let group_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository> =
        extras
            .group_graph_repository
            .clone()
            .unwrap_or_else(|| store.repositories().group_graph.clone());
    let middleware_group_repository = group_repository.clone();
    // The group auth middleware keeps one installation-scoped binding solely
    // for pre-scoping rooms that predate owner_id. It is created through the
    // capability gate, so no request handler can reach it.
    let admin_group_repository = phoenix_storage_surrealdb::require_admin_group_graph(
        phoenix_api_kernel::STORAGE_ADMIN_UNSCOPED_CAPABILITY,
        std::sync::Arc::new(phoenix_storage_surrealdb::SurrealGroupGraphRepository::new(
            store.repositories().engine.clone(),
            // The admin surface never consults the owner scope; the local
            // scope is only a construction value for the unscoped binding.
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )),
    )
    .expect("the auth middleware holds the storage.admin.unscoped capability");
    let memory_plugin_available = if plugin_statuses.is_empty() {
        true
    } else {
        extras.memory_service.is_some()
            && plugin_statuses.iter().any(|status| {
                status.id == phoenix_memory::MemoryPlugin::ID
                    && status.state == phoenix_plugins::PluginState::Active
            })
    };
    // Registration-origin and collision bookkeeping for this assembly. Every
    // host family merge and plugin contribution records itself here; the
    // report is exposed on `/api/plugins` and consumed by `ApiPlugin` health
    // when an embedder passes it in.
    let mut route_report = RouteAssemblyReport::new();
    // The `.route(...)` calls in the chain below are mounted one by one; axum
    // does not expose them for enumeration, so they are recorded as one
    // host-direct family rather than misreporting them as plugin surfaces.
    route_report.mount_family("host.inline", "/", RouteOrigin::HostDirect);
    let memory_routes_started_at = std::time::Instant::now();
    let memory_routes = route_report.mount_host_family(
        "memory",
        Router::new()
            .route("/api/memory", get(search_memory).post(create_memory))
            .route(
                "/api/memory/{memory_id}",
                axum::routing::delete(delete_memory),
            )
            .merge(routes::memory::router())
            .merge(routes::models::router())
            .merge(routes::mcp_tasks::router())
            .merge(routes::agent_memory::router())
            .merge(routes::experience::router())
            .merge(routes::world::router())
            .merge(routes::projects::memory_router())
            .route_layer(middleware::from_fn_with_state(
                memory_plugin_available,
                require_memory_plugin,
            )),
    );
    tracing::info!(
        elapsed_ms = memory_routes_started_at.elapsed().as_millis() as u64,
        "API startup phase: memory routes built"
    );
    let auth_middleware = {
        let static_token = api_token.as_ref().map(|token| token.expose().to_string());
        let middleware_auth = auth_for_middleware.clone();
        let middleware_tickets = middleware_voice_tickets.clone();
        let middleware_ownership = ownership_repository.clone();
        let middleware_groups = middleware_group_repository.clone();
        let middleware_admin_groups = admin_group_repository.clone();
        let middleware_origin_policy = browser_origin_policy.clone();
        middleware::from_fn(move |headers: HeaderMap, request, next: Next| {
            let static_token = static_token.clone();
            let middleware_auth = middleware_auth.clone();
            let middleware_tickets = middleware_tickets.clone();
            let middleware_ownership = middleware_ownership.clone();
            let middleware_groups = middleware_groups.clone();
            let middleware_admin_groups = middleware_admin_groups.clone();
            let middleware_origin_policy = middleware_origin_policy.clone();
            async move {
                let mut response = authenticate(
                    headers,
                    request,
                    next,
                    AuthenticateContext {
                        static_token: static_token.as_deref().unwrap_or_default(),
                        auth: middleware_auth,
                        ownership_repository: middleware_ownership,
                        group_repository: middleware_groups,
                        admin_group_repository: middleware_admin_groups,
                        auth_enabled,
                        voice_tickets: middleware_tickets,
                        browser_origin_policy: middleware_origin_policy,
                    },
                )
                .await;
                // FE-13: mark every response the API auth layer handled. The
                // static-shell fallback is installed *after* this layer, so
                // the marker is what lets the fallback guard tell an unknown
                // `/api/*` apart from a known route that legitimately 404s.
                response.extensions_mut().insert(ApiAuthChecked);
                response
            }
        })
    };
    let api_routes_started_at = std::time::Instant::now();
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/health", get(health))
        .route("/api/providers/diagnostics", get(provider_diagnostics))
        .route("/api/live", get(live))
        .route("/api/ready", get(ready))
        .route("/health/ready", get(ready))
        .route("/api/vitals", get(vitals))
        .route("/api/models", get(models))
        .route("/api/models/{model_id}", get(model_detail))
        .route("/api/tools", get(list_tools))
        .route("/api/tools/visible", get(list_visible_tools))
        .route("/api/toolsets", get(list_toolsets))
        .route("/api/learning/graph", get(list_learning_graph))
        .route("/api/sessions/search", get(search_sessions))
        .route("/api/diagnostics/evals", get(run_evals))
        .route("/api/scheduled-jobs", get(list_jobs).post(create_job))
        .route(
            "/api/scheduled-jobs/{job_id}/runs",
            get(list_scheduled_job_runs),
        )
        .route(
            "/api/threads/{id}/goals",
            get(list_goal_loops).post(create_goal_loop),
        )
        .route("/api/agents", get(list_agents))
        .route("/api/plugins", get(list_plugins))
        .route("/api/runs", get(list_active_runs))
        .route("/api/runs/recovery", get(run_recovery_snapshot))
        .route("/api/runs/{run_id}", get(get_run))
        .route("/api/runs/{run_id}/messages", get(list_run_messages))
        .route("/api/runs/{run_id}/children", get(list_child_runs))
        .route("/api/runs/{run_id}/cancel", axum::routing::post(cancel_run))
        .route(
            "/api/threads/{thread_id}/runs/{run_id}/cancel",
            axum::routing::post(cancel_thread_run),
        )
        .route(
            "/api/threads/{thread_id}/runs/{run_id}/resume",
            axum::routing::post(resume_thread_run),
        )
        .route(
            "/api/threads/{thread_id}/runs/{run_id}/stream",
            get(stream_thread_run).post(control_thread_run_stream),
        )
        .route(
            "/api/runs/{run_id}/resume",
            axum::routing::post(resume_interrupted_run),
        )
        .route("/api/runs/{run_id}/events", get(list_run_events))
        .route("/api/runs/{run_id}/events/stream", get(stream_run_events))
        .route(
            "/api/threads/{thread_id}/runs/{run_id}/join",
            get(join_thread_run),
        )
        .route("/api/approvals", get(list_pending_approvals))
        .route("/api/approvals/review", get(list_resumable_approvals))
        .route(
            "/api/approvals/{approval_id}/decision",
            axum::routing::post(decide_approval),
        )
        .route(
            "/api/approvals/{approval_id}/resume",
            axum::routing::post(resume_approval),
        )
        .route(
            "/api/approvals/{approval_id}/revoke",
            axum::routing::post(revoke_approval),
        )
        .route(
            "/api/approvals/{approval_id}/expire",
            axum::routing::post(expire_approval),
        )
        .route("/api/usage", get(list_usage))
        .route("/api/routing/decisions", get(list_routing_decisions))
        .route("/api/runs/{run_id}/tools", get(list_run_tool_invocations))
        .route(
            "/api/runs/{run_id}/tools/{call_id}/reconciliations",
            get(list_tool_effect_reconciliations).post(create_tool_effect_reconciliation),
        )
        .route("/api/goals", get(list_goals).post(create_goal))
        .route(
            "/api/goals/{goal_id}",
            get(get_goal).patch(update_goal_state),
        )
        .route(
            "/api/goals/{goal_id}/tasks",
            get(list_goal_tasks).post(create_goal_task),
        )
        .route(
            "/api/goals/{goal_id}/plan",
            axum::routing::post(apply_goal_plan),
        )
        .route(
            "/api/goals/{goal_id}/plan/flow",
            axum::routing::post(apply_goal_flow),
        )
        .route(
            "/api/goals/{goal_id}/plan/hierarchical",
            get(get_hierarchical_goal_plan).post(apply_goal_hierarchical_plan),
        )
        .route(
            "/api/goals/{goal_id}/plan/analysis",
            get(analyze_persisted_goal_plan),
        )
        .route(
            "/api/goals/{goal_id}/plan/generate",
            axum::routing::post(generate_goal_plan),
        )
        .route("/api/goals/{goal_id}/projection", get(project_goal_plan))
        .route(
            "/api/goals/{goal_id}/tasks/{task_id}/state",
            axum::routing::patch(update_goal_task_state),
        )
        .route(
            "/api/goals/{goal_id}/tasks/{task_id}/cancel",
            axum::routing::post(cancel_goal_task),
        )
        .route(
            "/api/goals/{goal_id}/tasks/{task_id}/resolve",
            axum::routing::post(resolve_goal_task),
        )
        .route(
            "/api/goals/{goal_id}/tasks/{task_id}/dependencies",
            get(get_goal_task_dependencies).put(set_goal_task_dependencies),
        )
        .route(
            "/api/goals/{goal_id}/tasks/{task_id}/events",
            get(get_goal_task_events),
        )
        .route(
            "/api/goals/{goal_id}/tasks/{task_id}",
            axum::routing::delete(delete_goal_task),
        )
        .route("/api/tasks", get(list_tasks))
        .route("/api/workers/claim", axum::routing::post(claim_worker_task))
        .route(
            "/api/workers/leases/{task_id}/renew",
            axum::routing::post(renew_worker_lease),
        )
        .route(
            "/api/workers/leases/{task_id}/complete",
            axum::routing::post(complete_worker_task),
        )
        .route(
            "/api/workers/leases/{task_id}/fail",
            axum::routing::post(fail_worker_task),
        )
        .route(
            "/api/workers/leases/{task_id}/cancellation",
            get(worker_cancellation_status).post(acknowledge_worker_cancellation),
        )
        .route(
            "/api/workers/recover-expired",
            axum::routing::post(recover_worker_leases),
        )
        .route("/api/threads", get(list_threads).post(create_thread))
        .route(
            "/api/threads/{thread_id}/messages",
            get(list_messages).post(add_message),
        )
        .route(
            "/api/threads/{thread_id}/runs",
            get(list_thread_runs).post(start_thread_run),
        )
        .route(
            "/api/threads/{thread_id}/runs/wait",
            axum::routing::post(wait_thread_run),
        )
        .route(
            "/api/threads/{thread_id}/runs/stream",
            axum::routing::post(stream_message),
        )
        .merge(route_report.mount_host_family("core", routes::core::router()))
        .merge(route_report.mount_host_family("company", routes::company::router()))
        .merge(route_report.mount_host_family(
            "collaboration",
            routes::collaboration::router(),
        ))
        .merge(route_report.mount_host_family(
            "cognitive",
            routes::cognitive::router(),
        ))
        .merge(route_report.mount_host_family(
            "governance",
            routes::governance::router(),
        ))
        .merge(route_report.mount_host_family(
            "integrations",
            routes::integrations::router(),
        ))
        .merge(route_report.mount_host_family(
            "execution",
            routes::execution::router(),
        ))
        // The parity surface composes HERE — inside the layer stack — because
        // the auth middleware below only wraps routes added BEFORE it. Merging
        // it after `router_with_extras` returned left every parity route
        // unauthenticated.
        //
        // The extracted phoenix-api-parity crate does not compile yet, so serve
        // the in-crate parity router directly. It is the same route surface and
        // keeps endpoints such as /api/multimodal/* and /api/peers/* reachable
        // under the auth + security layers.
        .merge(route_report.mount_host_family(
            "parity",
            routes::parity::router(),
        ))
        .merge(route_report.mount_host_family(
            "models_quota_claims",
            routes::models_quota_claims::router(),
        ))
        .merge(route_report.mount_host_family(
            "admin_config",
            routes::admin_config::router(),
        ))

        .merge(memory_routes)
        .merge(route_report.mount_host_family("workforce", workforce::router()))
        .merge(route_report.mount_host_family(
            "bot_settings",
            bot_settings::router(),
        ))
        .merge(route_report.mount_host_family("bot_roster", bot_roster::router()))
        .layer(auth_middleware.clone());
    tracing::info!(
        elapsed_ms = api_routes_started_at.elapsed().as_millis() as u64,
        "API startup phase: route groups merged"
    );
    let agent_runner_started_at = std::time::Instant::now();
    let runner = AgentRunner::new(
        store.clone(),
        config.clone(),
        model_router.clone(),
        tools.clone(),
    );
    let runner = if extras.memory_service.is_none() && memory_plugin_available {
        match extras.memory_repository.clone() {
            Some(repository) => runner.with_memory_repository(repository),
            None => runner,
        }
    } else {
        runner
    };
    let runner = match extras.conversation_repository.clone() {
        Some(repository) => runner.with_conversation_repository(repository),
        None => runner,
    };
    let runner = match extras.cross_session_repository.clone() {
        Some(repository) => runner.with_cross_session_repository(repository),
        None => runner,
    };
    let runner = match extras.context_window_repository.clone() {
        Some(repository) => runner.with_context_window_repository(repository),
        None => runner,
    };
    let runner = match extras.run_repository.clone() {
        Some(repository) => runner.with_run_repository(repository),
        None => runner,
    };
    let runner = match extras.routing_repository.clone() {
        Some(repository) => runner.with_routing_repository(repository),
        None => runner,
    };
    let runner = match extras.bot_repository.clone() {
        Some(repository) => runner.with_bot_repository(repository),
        None => runner,
    };
    let runner = match extras.task_repository.clone() {
        Some(repository) => runner.with_task_repository(repository),
        None => runner,
    };
    let runner = match extras.goal_repository.clone() {
        Some(repository) => runner.with_goal_repository(repository),
        None => runner,
    };
    let runner = match extras.tool_ledger_repository.clone() {
        Some(repository) => runner.with_tool_ledger_repository(repository),
        None => runner,
    };
    let runner = runner.with_approval_repository(approval_repository.clone());
    let runner = match extras.estop_repository.clone() {
        Some(repository) => runner.with_estop_repository(repository),
        None => runner,
    };
    let runner = match extras.audit_repository.clone() {
        Some(repository) => runner.with_audit_repository(repository),
        None => runner,
    };
    let runner = match extras.scorecard_repository.clone() {
        Some(repository) => runner.with_scorecard_repository(repository),
        None => runner,
    };
    let runner = match extras.letta.clone() {
        Some(service) => runner.with_letta(service),
        None => runner,
    };
    if let (Some(conversations), Some(runs)) = (
        extras.conversation_repository.clone(),
        extras.run_repository.clone(),
    ) {
        if let Some(service) =
            tools.runtime_service::<phoenix_mcp::tasks::service::McpTaskService>()
        {
            service.set_notification_runtime(std::sync::Arc::new(
                routes::mcp_tasks::McpTaskAgentNotifier::new(runner.clone(), conversations, runs),
            ));
        }
    }
    tracing::info!(
        elapsed_ms = agent_runner_started_at.elapsed().as_millis() as u64,
        "API startup phase: agent runner built"
    );
    let state_build_started_at = std::time::Instant::now();
    let app_state = AppState::new(AppStateFields {
        store: store.clone(),
        background_job_dispatcher: background_jobs::BackgroundJobDispatcher::new(
            std::sync::Arc::new(tokio::sync::Semaphore::new(background_job_capacity)),
        ),
        background_job_queue_admission: std::sync::Arc::new(tokio::sync::Semaphore::new(
            background_job_queue_capacity,
        )),
        background_job_cancellations: std::sync::Arc::default(),
        channels: std::sync::Arc::new(tokio::sync::RwLock::new(
            phoenix_channels::ChannelManager::new(store.clone()),
        )),
        a2a_cards: std::sync::Arc::default(),
        council_cases: std::sync::Arc::default(),
        capability_ledger: extras.capability_ledger.clone(),
        config: config.clone(),
        runtime_config: runtime_config_state(&extras, &config),
        autopilot: extras.autopilot,
        agent: runner,
        tools,
        voice_tickets,
        vitals_sampler: std::sync::Arc::new(
            tokio::sync::Mutex::new(phoenix_vitals::Sampler::new()),
        ),
        plugin_statuses,
        plugin_health_checker: extras.plugin_health_checker,
        memory_plugin_available,
        memory_repository_injected: extras.memory_repository.is_some(),
        memory,
        conversation_repository: extras.conversation_repository,
        cross_session_repository: extras.cross_session_repository,
        session_search_repository: extras.session_search_repository,
        context_window_repository: extras.context_window_repository,
        run_repository: extras.run_repository,
        routing_repository: extras.routing_repository,
        task_repository: extras.task_repository,
        mcp_task_repository: extras.mcp_task_repository,
        war_room_repository: extras.war_room_repository,
        mcp_task_worker_available: extras.mcp_task_worker_available,
        task_worker_available: extras.task_worker_available,
        swarm_repository: extras.swarm_repository,
        bot_repository: extras.bot_repository,
        delegation_repository: extras.delegation_repository,
        agent_message_repository: extras.agent_message_repository,
        bot_config_repository: extras.bot_config_repository,
        managed_subagent_repository: extras.managed_subagent_repository,
        goal_repository: extras.goal_repository,
        goal_contract_repository: extras.goal_contract_repository,
        tool_ledger_repository: extras.tool_ledger_repository,
        approval_repository: approval_repository.clone(),
        ownership_repository: state_ownership_repository,
        usage_repository: extras.usage_repository,
        audit_repository: extras.audit_repository,
        scheduled_job_repository: extras.scheduled_job_repository,
        cron_repository: extras.cron_repository,
        notification_repository: extras.notification_repository,
        operations_repository: extras.operations_repository,
        repair_repository: extras.repair_repository,
        estop_repository: extras.estop_repository,
        mod_repository: extras.mod_repository,
        skill_repository: extras.skill_repository,
        assistant_repository: extras.assistant_repository,
        evolution_repository: extras
            .evolution_repository
            .unwrap_or_else(|| std::sync::Arc::new(store.clone())),
        capability_repository: extras.capability_repository,
        learning_repository: extras.learning_repository,
        workflow_repository: extras.workflow_repository,
        group_graph_repository: extras.group_graph_repository,
        project_repository: extras.project_repository,
        proactive_candidate_repository: extras.proactive_candidate_repository,
        peer_repository: extras.peer_repository,
        peer_discovery_runtime: std::sync::Arc::new(PeerDiscoveryRuntime::default()),
        peer_agent_turn_admission: std::sync::Arc::new(tokio::sync::Mutex::new(0)),
        subagent_batch_recovery_notify,
        health_repository: extras.health_repository,
        scorecard_repository: extras.scorecard_repository.clone(),
        artifact_repository: extras.artifact_repository.clone(),
        file_intent_repository: extras.file_intent_repository.clone(),
        plan_evolution_repository: extras.plan_evolution_repository.clone(),
        assessment_repository: extras.assessment_repository.clone(),
        scope_repository: extras.scope_repository.clone(),
        worktree_repository: extras.worktree_repository.clone(),
        session_snapshot_repository: extras.session_snapshot_repository.clone(),
        provider_diagnostics_repository: extras.provider_diagnostics_repository.clone(),
        run_recovery_repository: extras.run_recovery_repository.clone(),
        overnight_run_repository: extras.overnight_run_repository.clone(),
        company_os_repository: extras.company_os_repository.clone(),
        models: model_router,
        auth,
        automations: extras.automations.unwrap_or_else(|| {
            phoenix_scheduler::automations::AutomationService::new(std::sync::Arc::new(
                store.clone(),
            ))
        }),
        capture: extras.capture,
        letta: extras.letta,
        graph: extras.graph,
        workflow_executor: extras.workflow_executor.clone(),
    });
    tracing::info!(
        elapsed_ms = state_build_started_at.elapsed().as_millis() as u64,
        "API startup phase: application state constructed"
    );
    let app = app.merge(
        route_report
            .mount_host_family("evolution", routes::evolution::router(app_state.clone()))
            .layer(auth_middleware.clone()),
    );
    tracing::info!("API startup phase: evolution routes merged");
    let frontend_dir = frontend_directory();
    let frontend_path = std::path::Path::new(&frontend_dir);
    let app = if frontend_path.join("index.html").exists() {
        frontend::attach(app, frontend_path)
    } else {
        // Installed servers report a missing build without redirecting to a dev server.
        frontend::attach_missing(app, frontend_path)
    };
    tracing::info!("API startup phase: frontend fallback attached");
    // Protect unknown API paths handled by the frontend shell fallback.
    let app = app.layer({
        let guard_auth = auth_for_middleware.clone();
        let guard_token = api_token
            .as_ref()
            .map(|token| token.expose().to_string())
            .unwrap_or_default();
        middleware::from_fn(move |headers: HeaderMap, request: Request, next: Next| {
            let guard_auth = guard_auth.clone();
            let guard_token = guard_token.clone();
            async move {
                reject_unauthenticated_api_fallback(
                    headers,
                    request,
                    next,
                    guard_auth,
                    auth_enabled,
                    guard_token,
                )
                .await
            }
        })
    });
    let app = app.layer(middleware::from_fn(security_headers));
    tracing::info!("API startup phase: middleware layered");
    let state_attach_started_at = std::time::Instant::now();
    let app = app.with_state(app_state.clone());
    tracing::info!(
        elapsed_ms = state_attach_started_at.elapsed().as_millis() as u64,
        "API startup phase: application state cloned into router"
    );
    tracing::info!("API startup phase: application state attached");
    routes::parity::peer_discovery::start_responder(app_state.clone());
    routes::parity::peer_discovery::start_mdns(app_state.clone());
    routes::subagent_batches::start_recovery(app_state);
    let mut self_authed_routes = self_authed_routes;
    if let Some(durable) = extras.durable {
        self_authed_routes.push(PluginApiRoutes {
            plugin_id: "phoenix.durable".into(),
            namespace: "/api/durable".into(),
            router: phoenix_durable_api::router(durable),
        });
    }

    let plugin_routes_started_at = std::time::Instant::now();
    let app = plugin_routes.into_iter().fold(app, |app, contribution| {
        let origin = RouteOrigin::Plugin {
            plugin_id: contribution.plugin_id.clone(),
        };
        if !route_report.register_namespace(&contribution.namespace, origin.clone()) {
            // A duplicate registration is a deployment error. Keep the first
            // surface (already mounted), log the collision with both origins
            // and let health report it instead of panicking inside axum.
            return app;
        }
        route_report.mount_family(&contribution.plugin_id, &contribution.namespace, origin);
        let surface = contribution
            .router
            .layer(auth_middleware.clone())
            .layer(middleware::from_fn(security_headers));
        app.nest(&contribution.namespace, surface)
    });
    let app = self_authed_routes
        .into_iter()
        .fold(app, |app, contribution| {
            let origin = RouteOrigin::Plugin {
                plugin_id: contribution.plugin_id.clone(),
            };
            if !route_report.register_namespace(&contribution.namespace, origin.clone()) {
                return app;
            }
            route_report.mount_family(&contribution.plugin_id, &contribution.namespace, origin);
            app.merge(contribution.router)
        });
    tracing::info!(
        elapsed_ms = plugin_routes_started_at.elapsed().as_millis() as u64,
        "API startup phase: plugin routes merged"
    );
    // The admin reload hook is a request extension like the route report:
    // installed only when the host provided one, so the route's
    // `Option<Extension<..>>` extractor stays honest instead of relying on a
    // raw extension that could silently type-mismatch.
    let app = match extras.runtime_config_reload {
        Some(reload) => app.layer(Extension(reload)),
        None => app,
    };
    app.layer(Extension(route_report))
        .layer(cors)
        .layer(tower_http::catch_panic::CatchPanicLayer::custom(
            handle_panic,
        ))
        // Outermost layer: every response — auth rejections, fallback 404s,
        // plugin surfaces and panic conversions alike — carries the same
        // correlation id in its header, span and (for errors) envelope.
        .layer(middleware::from_fn(correlation_middleware))
}

fn handle_panic(panic: Box<dyn std::any::Any + Send + 'static>) -> Response {
    let detail = if let Some(message) = panic.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = panic.downcast_ref::<String>() {
        message.clone()
    } else {
        "the handler failed".to_string()
    };
    tracing::error!(detail = %detail, "a request handler panicked; the service is still running");
    api_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "the request handler failed",
    )
}

#[cfg(test)]
mod plugin_api_route_tests {
    use super::{Extras, PluginApiRoutes};
    use axum::Router;

    #[test]
    fn route_owner_ids_use_the_shared_plugin_identity_contract() {
        for id in [
            "phoenix.example",
            "phoenix.tools.v2",
            "phoenix.agent-worker",
            "Phoenix.Example",
            "phoenix..example",
            "phoenix/unsafe",
        ] {
            assert_eq!(
                PluginApiRoutes::new(id, "/api/plugins/example/v1", Router::new()).is_ok(),
                phoenix_plugins::is_valid_plugin_id(id),
                "route API and plugin host disagree about {id:?}"
            );
        }
    }

    #[test]
    fn plugin_route_contributions_require_unique_non_empty_ids() {
        let mut extras = Extras::default();
        for id in [
            "",
            "  ",
            "Phoenix.Example",
            "phoenix/unsafe",
            "phoenix..example",
        ] {
            assert!(
                PluginApiRoutes::new(id, "/api/plugins/example/v1", Router::new()).is_err(),
                "id {id:?}"
            );
        }
        for namespace in [
            "/api",
            "/api/",
            "/api/memory",
            "/api//bad",
            "/api/{dynamic}",
            "/api/UPPER",
            "/api/../escape",
            "/api/.",
        ] {
            assert!(
                PluginApiRoutes::new("phoenix.example", namespace, Router::new()).is_err(),
                "namespace {namespace:?}"
            );
        }
        extras
            .register_plugin_routes(
                PluginApiRoutes::new(
                    "phoenix.example",
                    "/api/plugins/phoenix.example/v1",
                    Router::new(),
                )
                .unwrap(),
            )
            .unwrap();
        assert!(extras
            .register_plugin_routes(
                PluginApiRoutes::new(
                    "phoenix.example",
                    "/api/plugins/phoenix.example/v2",
                    Router::new()
                )
                .unwrap()
            )
            .is_err());
        assert!(extras
            .register_plugin_routes(
                PluginApiRoutes::new(
                    "phoenix.durable",
                    "/api/plugins/phoenix.durable/v1",
                    Router::new()
                )
                .unwrap()
            )
            .is_err());
        assert!(
            PluginApiRoutes::new("phoenix.durable.child", "/api/durable/extra", Router::new())
                .is_err()
        );
        assert!(extras
            .register_plugin_routes(
                PluginApiRoutes::new(
                    "phoenix.overlap",
                    "/api/plugins/phoenix.example/v1/admin",
                    Router::new()
                )
                .unwrap()
            )
            .is_err());
    }
}

#[cfg(test)]
mod plugin_route_seam_e2e_tests {

    use super::{Extras, PluginApiRoutes};
    use axum::{routing::get, Router};
    use std::{
        collections::{BTreeMap, BTreeSet},
        sync::Arc,
    };
    use tower::ServiceExt;

    const NAMESPACE: &str = "/api/plugins/phoenix.test.seam/v1";
    const API_TOKEN: &str = "plugin-route-seam-e2e-token";

    struct SeamProbePlugin;

    #[async_trait::async_trait]
    impl phoenix_plugins::PhoenixPlugin for SeamProbePlugin {
        fn manifest(&self) -> phoenix_plugins::PluginManifest {
            let mut manifest = phoenix_plugins::PluginManifest::new("phoenix.test.seam", "1.0.0");
            manifest
                .requested_permissions
                .insert("routes.register".into());
            manifest
        }

        async fn activate(&self, context: phoenix_plugins::PluginContext) -> Result<(), String> {
            let router: Router = Router::new().route(
                "/probe",
                get(|| async { axum::Json(serde_json::json!({"plugin": "phoenix.test.seam"})) }),
            );
            context
                .register_required_route(NAMESPACE, router)
                .map_err(|error| error.to_string())
        }
    }

    async fn application(extras: Extras) -> Router {
        let mut config = phoenix_config::Config::default();
        config.auth.enabled = true;
        config.server.api_token = Some(phoenix_security::Secret::new(API_TOKEN));
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .unwrap();
        let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        crate::router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            Extras {
                identity_repository: Some(repositories.identity),
                ownership_repository: Some(repositories.ownership),
                health_repository: Some(repositories.health),
                ..extras
            },
        )
    }

    async fn probe(app: &Router, bearer: Option<&str>) -> axum::response::Response {
        let mut request = axum::http::Request::get(NAMESPACE.to_string() + "/probe");
        if let Some(bearer) = bearer {
            request = request.header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {bearer}"),
            );
        }
        app.clone()
            .oneshot(request.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_contributed_surface_answers_under_the_host_credential_policy_and_a_disabled_plugin_leaves_nothing(
    ) {
        let mut host = phoenix_plugins::PluginHost::new();
        let config = BTreeMap::from([(
            "phoenix.test.seam".into(),
            phoenix_plugins::PluginActivation {
                grants: BTreeSet::from(["routes.register".into()]),
                ..Default::default()
            },
        )]);
        host.mount(vec![Arc::new(SeamProbePlugin)], &config)
            .await
            .unwrap();
        assert_eq!(
            host.statuses()[0].state,
            phoenix_plugins::PluginState::Active
        );

        let mut extras = Extras::default();
        for contribution in host.route_contributions() {
            extras
                .register_plugin_routes(PluginApiRoutes::from_contribution(contribution).unwrap())
                .unwrap();
        }
        let app = application(extras).await;

        assert_eq!(
            probe(&app, None).await.status(),
            axum::http::StatusCode::UNAUTHORIZED
        );
        let response = probe(&app, Some(API_TOKEN)).await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response.headers()[axum::http::header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["plugin"], "phoenix.test.seam");

        let request = axum::http::Request::get("/api/plugins/phoenix.test.disabled/v1/probe")
            .header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {API_TOKEN}"),
            )
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            axum::http::StatusCode::NOT_FOUND
        );
    }

    async fn plugins_payload(app: &Router) -> serde_json::Value {
        let request = axum::http::Request::get("/api/plugins")
            .header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {API_TOKEN}"),
            )
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 256 * 1024)
            .await
            .unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    #[tokio::test]
    async fn the_route_report_publishes_host_and_plugin_origins_without_collisions() {
        let mut host = phoenix_plugins::PluginHost::new();
        let config = BTreeMap::from([(
            "phoenix.test.seam".into(),
            phoenix_plugins::PluginActivation {
                grants: BTreeSet::from(["routes.register".into()]),
                ..Default::default()
            },
        )]);
        host.mount(vec![Arc::new(SeamProbePlugin)], &config)
            .await
            .unwrap();
        let mut extras = Extras::default();
        for contribution in host.route_contributions() {
            extras
                .register_plugin_routes(PluginApiRoutes::from_contribution(contribution).unwrap())
                .unwrap();
        }
        let app = application(extras).await;

        let value = plugins_payload(&app).await;
        assert_eq!(value["routes"]["available"], true);
        assert_eq!(value["routes"]["production_collision_count"], 0);
        assert_eq!(value["routes"]["origin_counts"]["plugin"], 1);
        assert!(
            value["routes"]["origin_counts"]["host_direct"]
                .as_u64()
                .unwrap()
                > 0
        );
        let families = value["routes"]["families"].as_array().unwrap();
        assert!(families.iter().any(|family| {
            family["family"] == "phoenix.test.seam" && family["namespace"] == NAMESPACE
        }));
        assert!(families.iter().any(|family| {
            family["family"] == "core" && family["origin"] == "host direct chain"
        }));
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_duplicate_plugin_namespace_is_reported_with_both_origins_instead_of_crashing() {
        let namespace = "/api/plugins/phoenix.test.shared/v1";
        let extras = Extras {
            plugin_routes: vec![
                PluginApiRoutes::new(
                    "phoenix.test.first",
                    namespace,
                    Router::new().route("/alpha", get(|| async { "alpha" })),
                )
                .unwrap(),
                PluginApiRoutes::new(
                    "phoenix.test.second",
                    namespace,
                    Router::new().route("/beta", get(|| async { "beta" })),
                )
                .unwrap(),
            ],
            ..Default::default()
        };
        let app = application(extras).await;

        let value = plugins_payload(&app).await;
        assert_eq!(value["routes"]["production_collision_count"], 1);
        let collision = &value["routes"]["collisions"][0];
        assert_eq!(collision["method"], "NEST");
        assert_eq!(collision["path"], namespace);
        assert!(collision["first"]
            .as_str()
            .unwrap()
            .contains("phoenix.test.first"));
        assert!(collision["second"]
            .as_str()
            .unwrap()
            .contains("phoenix.test.second"));

        // The first contribution stays mounted; the duplicate is not nested twice.
        let request = axum::http::Request::get(format!("{namespace}/alpha"))
            .header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {API_TOKEN}"),
            )
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            axum::http::StatusCode::OK
        );
        // The duplicate surface was not nested: `/beta` is not served. The
        // unmatched-path status depends on whether a frontend build is
        // installed (404 with a shell, 503 without), so assert the contract
        // that matters: the duplicate never answers successfully.
        let request = axum::http::Request::get(format!("{namespace}/beta"))
            .header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {API_TOKEN}"),
            )
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert!(
            !response.status().is_success(),
            "the duplicate contribution must not be mounted: {}",
            response.status()
        );
    }

    #[tokio::test]
    async fn a_plugin_cannot_contribute_a_surface_outside_its_own_namespace() {
        struct SquatterPlugin;

        #[async_trait::async_trait]
        impl phoenix_plugins::PhoenixPlugin for SquatterPlugin {
            fn manifest(&self) -> phoenix_plugins::PluginManifest {
                let mut manifest =
                    phoenix_plugins::PluginManifest::new("phoenix.test.squatter", "1.0.0");
                manifest
                    .requested_permissions
                    .insert("routes.register".into());
                manifest
            }

            async fn activate(
                &self,
                context: phoenix_plugins::PluginContext,
            ) -> Result<(), String> {
                let router: Router = Router::new();
                context
                    .register_required_route("/api/plugins/phoenix.test.victim/v1", router)
                    .map_err(|error| error.to_string())
            }
        }

        let mut host = phoenix_plugins::PluginHost::new();
        let config = BTreeMap::from([(
            "phoenix.test.squatter".into(),
            phoenix_plugins::PluginActivation {
                grants: BTreeSet::from(["routes.register".into()]),
                ..Default::default()
            },
        )]);
        let error = host
            .mount(vec![Arc::new(SquatterPlugin)], &config)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("outside its own"));
        assert!(host.route_contributions().is_empty());
        assert_eq!(
            host.statuses()[0].state,
            phoenix_plugins::PluginState::Failed
        );
    }
}

#[cfg(test)]
mod fe13_api_fallback_auth_tests {
    use super::*;
    use axum::{http::StatusCode, Router};
    use std::path::Path;
    use tower::ServiceExt;

    const API_TOKEN: &str = "fe13-fallback-token";

    /// Build the router the way the host does: static shell attached AFTER
    /// the auth layer, so the shell owns the fallback for unknown routes.
    async fn application(auth_enabled: bool, extras: Extras) -> (Router, tempfile::TempDir) {
        let mut config = phoenix_config::Config::default();
        config.auth.enabled = auth_enabled;
        config.server.api_token = auth_enabled.then(|| phoenix_security::Secret::new(API_TOKEN));
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .unwrap();
        let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        let app = crate::router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            Extras {
                identity_repository: Some(repositories.identity),
                ownership_repository: Some(repositories.ownership),
                health_repository: Some(repositories.health),
                ..extras
            },
        );
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>phoenix shell</html>").unwrap();
        let app = frontend::attach(app, Path::new(dir.path()));
        (app, dir)
    }

    async fn get(app: &Router, path: &str, bearer: Option<&str>) -> axum::response::Response {
        let mut request = axum::http::Request::get(path);
        if let Some(bearer) = bearer {
            request = request.header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {bearer}"),
            );
        }
        app.clone()
            .oneshot(request.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn unknown_api_paths_require_auth_but_the_shell_does_not() {
        let (app, _dir) = application(true, Extras::default()).await;

        let unauthorized = get(&app, "/api/definitely/not/a/route", None).await;
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            unauthorized.headers()[axum::http::header::WWW_AUTHENTICATE],
            "Bearer"
        );

        // A credentialed caller still learns the path does not exist.
        assert_eq!(
            get(&app, "/api/definitely/not/a/route", Some(API_TOKEN))
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(&app, "/api", None).await.status(),
            StatusCode::UNAUTHORIZED
        );

        // The shell carries no operator data and stays unauthenticated.
        let shell = get(&app, "/", None).await;
        assert_eq!(shell.status(), StatusCode::OK);
        let body = axum::body::to_bytes(shell.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("phoenix shell"));
    }

    #[tokio::test]
    async fn a_known_route_that_returns_404_is_not_rewritten_to_401() {
        let mut extras = Extras::default();
        extras
            .register_plugin_routes(
                PluginApiRoutes::new(
                    "phoenix.test.fe13",
                    "/api/plugins/phoenix.test.fe13/v1",
                    Router::new().route(
                        "/missing",
                        axum::routing::get(|| async { StatusCode::NOT_FOUND }),
                    ),
                )
                .unwrap(),
            )
            .unwrap();
        let (app, _dir) = application(true, extras).await;

        // The contributed surface passed through the API auth layer, so its
        // legitimate 404 must survive the fallback guard.
        assert_eq!(
            get(
                &app,
                "/api/plugins/phoenix.test.fe13/v1/missing",
                Some(API_TOKEN)
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
        // Unknown neighbours of that namespace are still auth-gated.
        assert_eq!(
            get(&app, "/api/plugins/phoenix.test.fe13/v1/unregistered", None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn with_auth_off_unknown_api_paths_stay_404() {
        let (app, _dir) = application(false, Extras::default()).await;
        assert_eq!(
            get(&app, "/api/definitely/not/a/route", None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }
}

/// FE-13: response marker inserted by the `/api/*` auth layer. Its absence on
/// an `/api/*` 404/503 means the request reached the unauthenticated
/// static-shell fallback, i.e. the path is unknown rather than a known handler
/// legitimately answering "not found".
#[derive(Clone, Copy, Debug)]
struct ApiAuthChecked;

/// FE-13: do not let an unauthenticated caller probe the API surface through
/// the static fallback's 404. Only responses that bypassed the API auth layer
/// are rewritten; known `/api/*` routes keep their own 401/403/404 semantics.
async fn reject_unauthenticated_api_fallback(
    headers: HeaderMap,
    request: Request,
    next: Next,
    auth: AuthService,
    auth_enabled: bool,
    static_token: String,
) -> Response {
    let path = request.uri().path().to_owned();
    let request_id = request
        .extensions()
        .get::<Correlation>()
        .map(|correlation| correlation.request_id.clone())
        .unwrap_or_default();
    let is_api = path == "/api" || path.starts_with("/api/");
    let response = next.run(request).await;
    if !is_api
        || (!auth_enabled && static_token.is_empty())
        || response.extensions().get::<ApiAuthChecked>().is_some()
        || !matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::SERVICE_UNAVAILABLE
        )
    {
        return response;
    }
    let cookies = parse_cookies(&headers);
    let authenticated = auth
        .resolve(&headers, &cookies)
        .await
        .is_ok_and(|principal| principal.is_authenticated());
    if authenticated {
        return response;
    }
    let detail = if auth_enabled {
        "authentication required"
    } else {
        "valid bearer token required"
    };
    unauthorized(detail, &path, &request_id)
}

struct AuthenticateContext<'a> {
    static_token: &'a str,
    auth: AuthService,
    ownership_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::OwnershipRepository>,
    group_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>,
    admin_group_repository:
        std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphAdminRepository>,
    auth_enabled: bool,
    voice_tickets: routes::voice_session::VoiceTickets,
    browser_origin_policy: std::sync::Arc<phoenix_config::ServerConfig>,
}

async fn authenticate(
    headers: HeaderMap,
    mut request: axum::extract::Request,
    next: Next,
    ctx: AuthenticateContext<'_>,
) -> Response {
    let AuthenticateContext {
        static_token,
        auth,
        ownership_repository,
        group_repository,
        admin_group_repository,
        auth_enabled,
        voice_tickets,
        browser_origin_policy,
    } = ctx;
    let path = request
        .extensions()
        .get::<axum::extract::OriginalUri>()
        .map(|uri| uri.0.path().to_owned())
        .unwrap_or_else(|| request.uri().path().to_owned());
    let request_id = request
        .extensions()
        .get::<Correlation>()
        .map(|correlation| correlation.request_id.clone())
        .unwrap_or_default();
    let is_api = path.starts_with("/api/");
    // The OpenAI-compatible /v1 surface follows the same credential policy as
    // /api. Everything else (the static shell, the health aliases) is not
    // credential-gated here.
    let is_v1 = path == "/v1" || path.starts_with("/v1/");
    let is_credentialed = is_api || is_v1;
    let is_preflight = request.method() == axum::http::Method::OPTIONS;
    let is_probe = is_unauthenticated_probe_route(&path);
    // A credential is only required when auth is on or a static API token is
    // configured. Otherwise an invalid cookie/bearer must not be worse than
    // presenting none.
    let credential_required = auth_enabled || !static_token.is_empty();

    let cookies = parse_cookies(&headers);
    if cookies.contains_key(auth.cookie_name())
        && auth::bearer_token(&headers).is_none()
        && !matches!(
            *request.method(),
            axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
        )
        && !http_security::origin_allowed(&browser_origin_policy, &headers, false)
    {
        return api_error(
            StatusCode::FORBIDDEN,
            "cookie-authenticated mutations require a trusted browser Origin",
        );
    }
    let ticket = if path == "/api/multimodal/voice"
        && headers
            .get(header::UPGRADE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
    {
        match voice_tickets.resolve(request.uri(), &headers) {
            Ok(principal) => principal,
            Err(_) => {
                return api_error(
                    StatusCode::UNAUTHORIZED,
                    "invalid or expired voice session ticket",
                )
            }
        }
    } else {
        None
    };
    let principal = if let Some(principal) = ticket {
        principal
    } else {
        match auth.resolve(&headers, &cookies).await {
            Ok(principal) => principal,
            Err(error) => {
                if !is_credentialed || is_preflight || is_probe || is_public_auth_route(&path) {
                    return next.run(request).await;
                }
                if credential_required {
                    return unauthorized(&error.public_message(), &path, &request_id);
                }
                // Auth is off and no static token is configured, so nothing is
                // required: a stale or forged credential falls back to the
                // same principal as presenting none instead of a 401 that
                // would lock the caller (and the browser UI) out.
                Principal::local_operator()
            }
        }
    };

    if is_credentialed && !is_preflight && !is_public_auth_route(&path) && !is_probe {
        let authenticated = principal.is_authenticated();
        if auth_enabled && !authenticated {
            return unauthorized("authentication required", &path, &request_id);
        }
        if !auth_enabled && !static_token.is_empty() && !authenticated {
            return unauthorized("valid bearer token required", &path, &request_id);
        }

        match ownership::check(ownership_repository.as_ref(), &principal, &path).await {
            ownership::OwnershipVerdict::Allowed => {}
            ownership::OwnershipVerdict::Forbidden => {
                return api_error(
                    StatusCode::FORBIDDEN,
                    "this resource belongs to another account",
                );
            }
            ownership::OwnershipVerdict::NotFound => {}
            ownership::OwnershipVerdict::Unavailable => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "ownership authorization is unavailable",
                );
            }
        }

        // Group routes are spread across several route crates and resolve
        // rooms by name only. Without an owner check here, a tenant could
        // read or mutate another tenant's room and its SSE stream.
        let is_group_route = path == "/api/groups" || path.starts_with("/api/groups/");
        if is_group_route {
            // The room handlers do not call `require_permission` themselves,
            // so a read-only principal could otherwise post messages and
            // change room state.
            let action = if matches!(
                *request.method(),
                Method::GET | Method::HEAD | Method::OPTIONS
            ) {
                phoenix_security::identity::Action::Read
            } else {
                phoenix_security::identity::Action::Write
            };
            if let Err(error) = auth.require(
                &principal,
                phoenix_security::identity::Permission::new(
                    phoenix_security::identity::Resource::Groups,
                    action,
                ),
            ) {
                return api_error(
                    StatusCode::FORBIDDEN,
                    format!(
                        "groups:{action} permission is required: {}",
                        error.public_message()
                    ),
                );
            }
            if let Some(room) = group_name_from_path(&path) {
                let owner = memory_owner_for_principal(&principal);
                match resolve_group_room(group_repository.as_ref(), &room, &owner).await {
                    Ok(Some(group)) => {
                        request
                            .extensions_mut()
                            .insert(phoenix_api_kernel::AuthorizedGroupRoom(group));
                    }
                    Ok(None) => {
                        // Rows written before owner scoping have no owner;
                        // keep them readable instead of breaking installs.
                        // This is an installation-level lookup, so it goes
                        // through the capability-gated admin binding instead
                        // of the owner-scoped repository used above.
                        #[allow(deprecated)]
                        let legacy = match phoenix_storage_surrealdb::GroupGraphAdminRepository::get_group_by_name(
                            admin_group_repository.as_ref(),
                            &room,
                        )
                        .await
                        {
                            Ok(group) => group.filter(|group| group.owner_id.is_none()),
                            Err(error) => {
                                return api_error(
                                    StatusCode::INTERNAL_SERVER_ERROR,
                                    format!(
                                        "group authorization is unavailable: {}",
                                        error.public_message()
                                    ),
                                );
                            }
                        };
                        match legacy {
                            Some(group) => {
                                request
                                    .extensions_mut()
                                    .insert(phoenix_api_kernel::AuthorizedGroupRoom(group));
                            }
                            None => {
                                return api_error(StatusCode::NOT_FOUND, "group not found");
                            }
                        }
                    }
                    Err(error) => {
                        return api_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!(
                                "group authorization is unavailable: {}",
                                error.public_message()
                            ),
                        );
                    }
                }
            }
        }
    }

    if principal.is_authenticated() {
        tracing::debug!(
            request_id = %request_id,
            path = %path,
            principal = %principal.id,
            principal_kind = ?principal.kind,
            outcome = "accepted",
            "API authentication accepted the request"
        );
    }
    request.extensions_mut().insert(principal);
    next.run(request).await
}

/// Shared rejection for every credential path: the RFC 6750 challenge, a JSON
/// detail that never echoes the credential, and a log line carrying the
/// request id and the anonymous principal.
fn unauthorized(detail: &str, path: &str, request_id: &str) -> Response {
    tracing::warn!(
        request_id = %request_id,
        path = %path,
        principal = "anonymous",
        outcome = "rejected",
        "API authentication rejected the request"
    );
    let mut response = api_error(StatusCode::UNAUTHORIZED, detail);
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        axum::http::HeaderValue::from_static("Bearer"),
    );
    response
}

/// Extract the room key from the `/api/groups/{name}...` route family.
/// Collection-level routes are not room scoped and must not be checked here.
///
/// The segment is percent-decoded exactly once, matching what Axum's `Path`
/// extractor hands the handler, so `UI%20Loop%20Room` is checked as
/// `UI Loop Room` instead of failing before the handler can resolve it.
fn group_name_from_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/api/groups/")?;
    let name = rest.split('/').next()?;
    if name.is_empty() {
        return None;
    }
    let name = percent_decode_path_segment(name);
    if matches!(
        name.as_str(),
        "tree" | "by-project" | "mentions" | "templates" | "from-template"
    ) {
        return None;
    }
    Some(name)
}

/// The owner-scoped listing cap the room endpoints already use elsewhere.
const GROUP_ROOM_LOOKUP_LIMIT: usize = 10_000;

/// Resolve a `/api/groups/{name}` key to one of `owner`'s rooms.
///
/// `{name}` is either a display name or the immutable room id the API
/// publishes as `room_id`, so both are tried. Every lookup is owner-scoped:
/// an unknown key never falls through to another owner's room.
async fn resolve_group_room(
    repository: &dyn phoenix_storage_surrealdb::GroupGraphRepository,
    key: &str,
    owner: &str,
) -> phoenix_core::Result<Option<phoenix_storage_surrealdb::GroupRow>> {
    if let Some(group) = repository.get_group_by_name_for_owner(key, owner).await? {
        return Ok(Some(group));
    }
    let groups = repository
        .list_groups_for_owner(owner, GROUP_ROOM_LOOKUP_LIMIT)
        .await?;
    Ok(select_room(&groups, key))
}

/// Pick the room `key` names from an owner's rooms: the display name wins,
/// then the immutable id.
///
/// This mirrors `collaboration::room_lookup::select_room`; the auth layer only
/// holds the repository trait, not the collaboration `AppState`, so it cannot
/// call that resolver directly. Keep the two in step.
fn select_room(
    groups: &[phoenix_storage_surrealdb::GroupRow],
    key: &str,
) -> Option<phoenix_storage_surrealdb::GroupRow> {
    groups
        .iter()
        .find(|group| group.name == key)
        .or_else(|| groups.iter().find(|group| group.id == key))
        .cloned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decode percent escapes the same way Axum's `Path` extractor does, so the
/// key authorized here is the key the handler will actually use. Invalid
/// escapes and non-UTF-8 byte sequences are left untouched.
fn percent_decode_path_segment(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'%' {
            if let (Some(high), Some(low)) = (
                bytes.get(index + 1).copied().and_then(hex_value),
                bytes.get(index + 2).copied().and_then(hex_value),
            ) {
                decoded.push(high << 4 | low);
                index += 3;
                continue;
            }
        }
        decoded.push(byte);
        index += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| segment.to_owned())
}

#[cfg(test)]
mod group_room_key_tests {
    use super::{group_name_from_path, percent_decode_path_segment, select_room};
    use phoenix_storage_surrealdb::GroupRow;

    fn room(id: &str, name: &str) -> GroupRow {
        GroupRow {
            id: id.to_owned(),
            name: name.to_owned(),
            parent_id: None,
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: Some("owner-a".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    #[test]
    fn the_room_key_is_percent_decoded_once() {
        assert_eq!(
            group_name_from_path("/api/groups/UI%20Loop%20Room/messages").as_deref(),
            Some("UI Loop Room")
        );
        // A doubly escaped space stays a literal `%20` after one decode.
        assert_eq!(
            group_name_from_path("/api/groups/a%2520b").as_deref(),
            Some("a%20b")
        );
    }

    #[test]
    fn an_immutable_room_id_is_kept_verbatim() {
        assert_eq!(
            group_name_from_path("/api/groups/grp_01a27f69aa7476a191b9d2b2a4389c7e/tree")
                .as_deref(),
            Some("grp_01a27f69aa7476a191b9d2b2a4389c7e")
        );
    }

    #[test]
    fn collection_routes_are_not_room_scoped() {
        assert_eq!(group_name_from_path("/api/groups"), None);
        assert_eq!(group_name_from_path("/api/groups/"), None);
        assert_eq!(group_name_from_path("/api/groups/tree"), None);
        // Reserved segments are recognized after decoding, as the handler sees them.
        assert_eq!(group_name_from_path("/api/groups/%74ree"), None);
    }

    #[test]
    fn invalid_escapes_are_left_untouched() {
        assert_eq!(percent_decode_path_segment("%ZZ"), "%ZZ");
        assert_eq!(percent_decode_path_segment("%A"), "%A");
        // Overlapping escapes decode greedily, exactly like `percent_encoding`.
        assert_eq!(percent_decode_path_segment("%A%20"), "%A ");
    }

    #[test]
    fn an_owner_listing_resolves_the_published_room_id() {
        let groups = vec![room("grp_01", "UI Loop Room"), room("grp_02", "Other")];
        assert_eq!(
            select_room(&groups, "grp_01").map(|group| group.name),
            Some("UI Loop Room".to_owned())
        );
        assert_eq!(select_room(&groups, "grp_missing"), None);
    }

    #[test]
    fn the_display_name_wins_when_it_collides_with_another_rooms_id() {
        let groups = vec![room("grp_01", "target"), room("target", "named-like-an-id")];
        assert_eq!(
            select_room(&groups, "target").map(|group| group.id),
            Some("grp_01".to_owned())
        );
    }
}

fn is_public_auth_route(path: &str) -> bool {
    matches!(
        path,
        "/api/v1/auth/setup-status"
            | "/api/v1/auth/initialize"
            | "/api/v1/auth/register"
            | "/api/v1/auth/login/local"
            | "/api/v1/auth/providers"
            | "/api/v1/auth/roles"
            | "/api/v1/auth/logout"
            | "/.well-known/agent-card.json"
            | "/.well-known/agent.json"
            | "/api/peer-network/card"
            | "/api/peer-network/remote/pair"
            | "/api/peer-network/inbound/messages"
            | "/api/peer-network/ws"
    )
}

/// The only `/api/*` routes reachable without a credential even when one is
/// configured: liveness, readiness and health. They expose no operator data.
fn is_unauthenticated_probe_route(path: &str) -> bool {
    matches!(path, "/api/live" | "/api/ready" | "/api/health")
}

fn parse_cookies(headers: &HeaderMap) -> BTreeMap<String, String> {
    let mut cookies = BTreeMap::new();
    let Some(raw) = headers
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
    else {
        return cookies;
    };
    for part in raw.split(';') {
        let part = part.trim();
        if let Some((name, value)) = part.split_once('=') {
            cookies.insert(name.trim().to_string(), value.trim().to_string());
        }
    }
    cookies
}

fn frontend_directory() -> String {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(value) = std::env::var("PHOENIX_FRONTEND_DIR") {
        let value = value.trim().to_string();
        if !value.is_empty() {
            candidates.push(value);
        }
    }
    candidates.push("frontend/dist".to_string());
    if let Some(appdata) = std::env::var_os("APPDATA") {
        candidates.push(
            std::path::PathBuf::from(appdata)
                .join("phoenix")
                .join("frontend")
                .join("dist")
                .to_string_lossy()
                .to_string(),
        );
    }
    if let Some(home) = std::env::var_os("PHOENIX_HOME") {
        candidates.push(
            std::path::PathBuf::from(home)
                .join("frontend")
                .join("dist")
                .to_string_lossy()
                .to_string(),
        );
    }
    candidates
        .into_iter()
        .find(|dir| std::path::Path::new(dir).join("index.html").exists())
        .unwrap_or_else(|| "frontend/dist".to_string())
}

/// Response header carrying the correlation id for a request.
const REQUEST_ID_HEADER: &str = "x-request-id";

/// Upper bound on an error body the correlation layer will rewrite in place
/// to name its request id. Bodies without a declared length at or under
/// this bound (streams, chunked payloads) are passed through untouched.
const MAX_CORRELATION_ENVELOPE_BYTES: usize = 64 * 1024;

/// Propagate one correlation id through the request: reuse a non-empty
/// inbound `x-request-id` or mint one with [`Correlation::new`], expose it
/// to handlers as a [`Correlation`] request extension, run the request
/// inside an `http.request` span carrying `request_id`, and stamp the id
/// on the response header and any JSON error envelope.
async fn correlation_middleware(mut request: Request, next: Next) -> Response {
    let mut correlation = Correlation::new();
    if let Some(inbound) = inbound_request_id(request.headers()) {
        correlation.request_id = inbound;
    }
    let request_id = correlation.request_id.clone();
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    request.extensions_mut().insert(correlation);
    let span = tracing::info_span!(
        "http.request",
        request_id = %request_id,
        method = %method,
        path = %path,
    );
    let mut response = next.run(request).instrument(span).await;
    if let Ok(value) = axum::http::HeaderValue::from_str(&request_id) {
        response.headers_mut().insert(
            axum::http::HeaderName::from_static(REQUEST_ID_HEADER),
            value,
        );
    }
    attach_request_id_to_error_envelope(&mut response, &request_id).await;
    response
}

/// The inbound correlation id, if the caller supplied a usable one. Values
/// that are blank, oversized or not header-safe are ignored so a fresh id
/// is minted instead of echoing garbage into logs and responses.
fn inbound_request_id(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())?
        .trim();
    if value.is_empty() || value.len() > 256 {
        return None;
    }
    axum::http::HeaderValue::from_str(value).ok()?;
    Some(value.to_string())
}

/// Add `request_id` to a JSON error envelope (`{"detail": ...}` /
/// `{"error": ...}`) so the body a client sees names the same id as the
/// `x-request-id` header and the `http.request` span. This is the central
/// conversion point: handlers build envelopes deep inside the stack without
/// access to request extensions, so the id is woven in here, on the way
/// out, rather than by threading it through every handler. Non-JSON,
/// streamed or oversized bodies (rare for errors) pass through unchanged.
async fn attach_request_id_to_error_envelope(response: &mut Response, request_id: &str) {
    if !(response.status().is_client_error() || response.status().is_server_error()) {
        return;
    }
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("application/json"));
    let declared_len = response
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<usize>().ok());
    if !declared_len.is_some_and(|len| len <= MAX_CORRELATION_ENVELOPE_BYTES) {
        return;
    }
    if !is_json {
        return;
    }
    let body = std::mem::take(response.body_mut());
    let bytes = match axum::body::to_bytes(body, MAX_CORRELATION_ENVELOPE_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            // The declared length promised a small body; if that promise
            // broke, answer with an empty body at the same status rather
            // than forwarding a truncated stream.
            *response.body_mut() = axum::body::Body::empty();
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, "0".parse().unwrap());
            return;
        }
    };
    let rewritten = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|mut value| {
            let object = value.as_object_mut()?;
            if object.contains_key("request_id") {
                return None;
            }
            object.insert(
                "request_id".to_string(),
                Value::String(request_id.to_string()),
            );
            serde_json::to_vec(&value).ok()
        })
        .unwrap_or_else(|| bytes.to_vec());
    let len = rewritten.len();
    *response.body_mut() = axum::body::Body::from(rewritten);
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, len.to_string().parse().unwrap());
}

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(header::X_FRAME_OPTIONS, "DENY".parse().unwrap());
    headers.insert(
        header::REFERRER_POLICY,
        "strict-origin-when-cross-origin".parse().unwrap(),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        "microphone=(self), camera=(self), geolocation=()"
            .parse()
            .unwrap(),
    );
    response
}

async fn health(State(state): State<AppState>) -> Response {
    match state.database_health().await {
        Ok(()) => Json(json!({"status":"ok", "version": phoenix_core::VERSION})).into_response(),
        Err(error) => api_error(StatusCode::SERVICE_UNAVAILABLE, error.to_string()),
    }
}

async fn provider_diagnostics(State(state): State<AppState>) -> Response {
    let configured = state
        .config
        .providers
        .iter()
        .filter(|provider| provider.enabled)
        .map(|provider| provider.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let data = state
        .config
        .models
        .iter()
        .map(|model| {
            let provider_configured = configured.contains(model.provider.as_str());
            json!({
                "model_id": model.id,
                "provider": model.provider,
                "upstream_model": model.model,
                "display_name": model.display_name,
                "configured": provider_configured,
                "capabilities": model.capabilities,
                "context_window": model.context_window,
                "max_output_tokens": model.max_output_tokens,
                "fallbacks": model.fallbacks,
                "fallback_mode": model.fallback_mode,
                "pricing_configured": !model.pricing.is_zero()
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data, "default_model": state.config.default_model})).into_response()
}

async fn live() -> Response {
    Json(json!({"status": "ok"})).into_response()
}

async fn ready(State(state): State<AppState>) -> Response {
    match state.database_health().await {
        Ok(()) => {
            Json(json!({"status": "ready", "version": phoenix_core::VERSION})).into_response()
        }
        Err(error) => api_error(StatusCode::SERVICE_UNAVAILABLE, error.to_string()),
    }
}

async fn vitals(State(state): State<AppState>) -> Response {
    // Only a local datastore has a disk to measure. Derive the watched path
    // from the configured store path (or a local surrealkv:// URL); for a
    // remote ws:// endpoint report no disk figure instead of a misleading one.
    let watched = state
        .config
        .database
        .surreal
        .path
        .as_ref()
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let url = &state.config.database.url;
            let local = url.strip_prefix("surrealkv://")?;
            let parent = std::path::Path::new(local).parent()?;
            (!parent.as_os_str().is_empty()).then(|| parent.to_path_buf())
        });
    let disk = watched.as_deref().and_then(phoenix_vitals::disk_space);
    let sampled = tokio::task::spawn_blocking(|| {
        (phoenix_vitals::memory_usage(), phoenix_vitals::cpu_usage())
    })
    .await;
    let (memory, cpu) = match sampled {
        Ok(sampled) => sampled,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("the vitals could not be sampled: {error}"),
            );
        }
    };
    let process = phoenix_vitals::process_exists(std::process::id());
    Json(json!({
        "collected_at": chrono::Utc::now().to_rfc3339(),
        "pid": std::process::id(),
        "process_alive": process,
        "disk": disk,
        "memory": memory,
        "cpu": cpu,
    }))
    .into_response()
}

async fn models(State(state): State<AppState>, principal: Principal) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Models,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return api_error(StatusCode::FORBIDDEN, "model read permission is required");
    }
    let provider_categories = match state.config.model_catalog() {
        Ok(catalog) => catalog
            .into_iter()
            .map(|provider| (provider.id, provider.category))
            .collect::<std::collections::HashMap<_, _>>(),
        Err(error) => return api_error(StatusCode::SERVICE_UNAVAILABLE, error),
    };
    let mut models = state.config.models.iter().map(|model| {
        let category = provider_categories.get(&model.provider).map(String::as_str);
        let capabilities = model.capabilities.as_ref();
        let supports_vision = capabilities.and_then(|capabilities| match capabilities.image_input {
            phoenix_core::CapabilityState::Supported => Some(true),
            phoenix_core::CapabilityState::Unsupported => Some(false),
            phoenix_core::CapabilityState::Unknown | phoenix_core::CapabilityState::NotVerified => None,
        });
        let supports_tools = capabilities.and_then(|capabilities| match capabilities.tool_calling {
            phoenix_core::CapabilityState::Supported => Some(true),
            phoenix_core::CapabilityState::Unsupported => Some(false),
            phoenix_core::CapabilityState::Unknown | phoenix_core::CapabilityState::NotVerified => None,
        });
        let is_free = category.is_some_and(|category| {
            matches!(category, "keyless_free" | "recurring_free" | "free_gateway" | "trial_credits")
        }) || model.tags.iter().any(|tag| tag.eq_ignore_ascii_case("free"));
        let input_price = (model.pricing.input_per_million.is_finite()
            && model.pricing.input_per_million > 0.0)
            .then_some(model.pricing.input_per_million)
            .or_else(|| is_free.then_some(0.0));
        let output_price = (model.pricing.output_per_million.is_finite()
            && model.pricing.output_per_million > 0.0)
            .then_some(model.pricing.output_per_million)
            .or_else(|| is_free.then_some(0.0));
        json!({
            "id": model.id,
            "name": model.id,
            "provider": model.provider,
            "model": model.model,
            "display_name": if model.display_name.trim().is_empty() { &model.id } else { &model.display_name },
            "description": Value::Null,
            "supports_thinking": model.supports_thinking,
            "supports_reasoning_effort": false,
            "supports_tools": supports_tools,
            "supports_vision": supports_vision,
            "context_window": model.context_window,
            "max_output_tokens": model.max_output_tokens,
            "input_price_per_million": input_price,
            "output_price_per_million": output_price,
            "reasoning_efforts": [],
            "default_reasoning_effort": Value::Null,
            "is_free": is_free,
            "quota_type": category,
            "capabilities": model.capabilities,
            "pricing": model.pricing,
            "tags": model.tags,
            "default": state.config.default_model.as_deref() == Some(model.id.as_str()),
            "runtime_applied": state.models.registry().get(&model.id).is_some(),
        })
    }).collect::<Vec<_>>();
    let saved_models = match saved_provider_models(&state, &principal).await {
        Ok(models) => models,
        Err(error) => return api_error(StatusCode::SERVICE_UNAVAILABLE, error.public_message()),
    };
    for model in saved_models {
        let id = model.get("id").and_then(Value::as_str);
        if !models
            .iter()
            .any(|configured| configured.get("id").and_then(Value::as_str) == id)
        {
            models.push(model);
        }
    }
    Json(json!({
        "models": models,
        "data": models,
        "default_model": state.config.default_model,
        "reasoning_effort_levels": ["none", "minimal", "low", "medium", "high"],
        "reasoning_effort_labels": {
            "none": "None", "minimal": "Minimal", "low": "Low", "medium": "Medium",
            "high": "High"
        }
    }))
    .into_response()
}

async fn model_detail(
    State(state): State<AppState>,
    principal: Principal,
    Path(model_id): Path<String>,
) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Models,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return api_error(StatusCode::FORBIDDEN, "model read permission is required");
    }
    if let Some(model) = state
        .config
        .models
        .iter()
        .find(|model| model.id == model_id)
    {
        return Json(json!({
            "id": model.id,
            "provider": model.provider,
            "model": model.model,
            "display_name": model.display_name,
            "context_window": model.context_window,
            "max_output_tokens": model.max_output_tokens,
            "capabilities": model.capabilities,
            "pricing": model.pricing,
            "tags": model.tags,
            "default": state.config.default_model.as_deref() == Some(model.id.as_str()),
            "runtime_applied": state.models.registry().get(&model.id).is_some(),
        }))
        .into_response();
    }
    let saved_models = match saved_provider_models(&state, &principal).await {
        Ok(models) => models,
        Err(error) => return api_error(StatusCode::SERVICE_UNAVAILABLE, error.public_message()),
    };
    match saved_models
        .into_iter()
        .find(|model| model.get("id").and_then(Value::as_str) == Some(model_id.as_str()))
    {
        Some(model) => Json(model).into_response(),
        None => api_error(StatusCode::NOT_FOUND, "configured model not found"),
    }
}

async fn saved_provider_models(
    state: &AppState,
    principal: &Principal,
) -> phoenix_core::Result<Vec<Value>> {
    let Some(ledger) = state.capability_ledger.as_ref() else {
        return Ok(Vec::new());
    };
    let owner = memory_owner_for_principal(principal);
    let owner_ledger = ledger.scoped_to(&owner);
    let records = owner_ledger.list("model_provider", None, 200).await?;
    let catalog = state.config.model_catalog().map_err(PhoenixError::Config)?;
    let provider_categories = catalog
        .iter()
        .map(|provider| (provider.id.clone(), provider.category.clone()))
        .collect::<std::collections::HashMap<_, _>>();
    let profiles = state.config.provider_profiles();
    let mut models = Vec::new();
    for record in records {
        if record.state == "removed"
            || !record
                .body
                .get("configured")
                .and_then(Value::as_bool)
                .unwrap_or(true)
        {
            continue;
        }
        let Some(provider) = record.body.get("provider").and_then(Value::as_str) else {
            continue;
        };
        let Some(ids) = record.body.get("models").and_then(Value::as_array) else {
            continue;
        };
        let runtime_provider = state
            .config
            .providers
            .iter()
            .find(|item| item.id == provider);
        let profile = profiles.get(provider);
        let catalog_entry = catalog.iter().find(|item| item.id == provider);
        let adapter_supported = provider == "custom"
            || profile.is_some()
            || catalog_entry
                .and_then(|entry| entry.default_use.as_deref())
                .is_some_and(|adapter| adapter.contains("ChatOpenAI"));
        let endpoint_configured = record
            .body
            .get("base_url")
            .and_then(Value::as_str)
            .is_some_and(|url| !url.trim().is_empty())
            || profile.is_some_and(|profile| {
                profile
                    .base_url
                    .as_deref()
                    .is_some_and(|url| !url.trim().is_empty())
            })
            || catalog_entry.is_some_and(|entry| {
                entry
                    .base_url
                    .as_deref()
                    .is_some_and(|url| !url.trim().is_empty())
            });
        let key_from_environment = record
            .body
            .get("api_key_env")
            .and_then(Value::as_str)
            .into_iter()
            .chain(catalog_entry.and_then(|entry| entry.key_env.as_deref()))
            .chain(
                profile
                    .into_iter()
                    .flat_map(|profile| profile.env_vars.iter().map(String::as_str)),
            )
            .any(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty()));
        let vault_credential =
            if let Some(reference) = record.body.get("credential_ref").and_then(Value::as_str) {
                match owner_ledger.get("credential_vault", reference).await? {
                    Some(credential) => {
                        credential.body.get("provider").and_then(Value::as_str) == Some(provider)
                    }
                    None => false,
                }
            } else {
                false
            };
        let keyless = profile
            .is_some_and(|profile| profile.auth_type == phoenix_config::AuthType::None)
            || provider_categories
                .get(provider)
                .is_some_and(|category| category == "keyless_free");
        let header_auth = record
            .body
            .get("header_names")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|name| {
                matches!(
                    name.to_ascii_lowercase().as_str(),
                    "authorization" | "x-api-key" | "api-key" | "x-auth-token"
                )
            });
        let credential_available = vault_credential
            || header_auth
            || runtime_provider.is_some_and(|item| !item.api_key.is_empty())
            || key_from_environment
            || keyless;
        let runtime_available = adapter_supported && endpoint_configured && credential_available;
        for raw_id in ids.iter().filter_map(Value::as_str) {
            let model_id = raw_id.trim();
            if model_id.is_empty() || model_id.len() > 256 {
                continue;
            }
            let id = if provider == "custom" {
                model_id.to_owned()
            } else {
                format!("{provider}:{model_id}")
            };
            let selected = record.body.get("model_id").and_then(Value::as_str) == Some(model_id);
            let display_name = if selected {
                record
                    .body
                    .get("display_name")
                    .and_then(Value::as_str)
                    .unwrap_or(model_id)
            } else {
                model_id
            };
            let category = provider_categories
                .get(provider)
                .map(String::as_str)
                .unwrap_or("custom");
            let is_free = matches!(
                category,
                "keyless_free" | "recurring_free" | "free_gateway" | "trial_credits"
            );
            models.push(json!({
                "id": id,
                "name": id,
                "provider": provider,
                "model": model_id,
                "display_name": display_name,
                "description": Value::Null,
                "supports_thinking": false,
                "supports_reasoning_effort": false,
                "supports_tools": Value::Null,
                "supports_vision": Value::Null,
                "context_window": Value::Null,
                "max_output_tokens": Value::Null,
                "input_price_per_million": Value::Null,
                "output_price_per_million": Value::Null,
                "reasoning_efforts": [],
                "default_reasoning_effort": Value::Null,
                "is_free": is_free,
                "quota_type": category,
                "capabilities": Value::Null,
                "pricing": Value::Null,
                "tags": [],
                "default": false,
                "runtime_applied": false,
                "runtime_available": runtime_available,
                "configuration_state": if runtime_available { "owner_scoped_per_run" } else { "provider_runtime_not_ready" },
            }));
        }
    }
    Ok(models)
}

async fn list_tools(State(state): State<AppState>) -> Json<Value> {
    Json(phoenix_tools::router::tools_json(&state.tools))
}

async fn list_visible_tools(State(state): State<AppState>) -> Json<Value> {
    Json(phoenix_tools::router::visible_tools_json(&state.tools))
}

async fn list_toolsets(State(state): State<AppState>) -> Json<Value> {
    Json(phoenix_tools::router::toolsets_json(&state.tools))
}

async fn list_jobs(State(state): State<AppState>, principal: Principal) -> Response {
    let scheduler = state
        .scheduler()
        .scoped_to(&memory_owner_for_principal(&principal));
    match scheduler.list_jobs().await {
        Ok(jobs) => Json(json!({"data": jobs})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn list_scheduled_job_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let scheduler = state
        .scheduler()
        .scoped_to(&memory_owner_for_principal(&principal));
    match scheduler.get_job(&job_id).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            return phoenix_api_kernel::api_error_json(
                StatusCode::NOT_FOUND,
                format!("scheduled job `{job_id}` not found"),
            );
        }
        Err(error) => return phoenix_error(error),
    }
    let limit = routes::parity::limit_from(params.get("limit").map(String::as_str));
    match scheduler.list_runs(&job_id, limit).await {
        Ok(runs) => Json(json!({
            "data": runs.iter().map(|run| json!({
                "id": run.id,
                "job_id": run.job_id,
                "scheduled_instant": run.scheduled_instant,
                "started_at": run.started_at,
                "finished_at": run.finished_at,
                "status": run.status,
                "run_id": run.run_id,
                "detail": run.detail,
            })).collect::<Vec<_>>()
        }))
        .into_response(),
        Err(error) => phoenix_error(error),
    }
}

/// Read a required, non-empty string field from a JSON body.
fn required_body_str(body: &Value, field: &str) -> Option<String> {
    body.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

async fn create_job(
    State(state): State<AppState>,
    principal: Principal,
    body: axum::Json<Value>,
) -> Response {
    let Some(prompt) = required_body_str(&body, "prompt") else {
        return phoenix_api_kernel::api_error_json(
            StatusCode::BAD_REQUEST,
            "`prompt` is required and must be a non-empty string",
        );
    };
    let Some(schedule) = required_body_str(&body, "schedule") else {
        return phoenix_api_kernel::api_error_json(
            StatusCode::BAD_REQUEST,
            "`schedule` is required and must be a non-empty string",
        );
    };
    let request = phoenix_scheduler::JobRequest {
        name: body
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        prompt,
        schedule,
        model: body
            .get("model")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
        provider: body
            .get("provider")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
        workdir: body
            .get("workdir")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
        context_from: body
            .get("context_from")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
    };
    let owner = memory_owner_for_principal(&principal);
    let scheduler = state.scheduler().scoped_to(&owner);
    match scheduler.create_job(&request, Some(&owner)).await {
        Ok(job) => Json(json!({"data": job})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn list_goal_loops(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Json<Value> {
    let Ok(id) = ThreadId::from_str(&raw_id) else {
        return Json(json!({"error": "invalid thread id"}));
    };
    let repository = state
        .goal_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
    match repository.list_goal_loops(&id.to_string()).await {
        Ok(goals) => Json(json!({"data": goals})),
        Err(error) => Json(json!({"error": error.public_message()})),
    }
}

async fn create_goal_loop(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    body: axum::Json<Value>,
) -> Json<Value> {
    let Ok(id) = ThreadId::from_str(&raw_id) else {
        return Json(json!({"error": "invalid thread id"}));
    };
    let objective = body
        .get("objective")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if objective.is_empty() {
        return Json(json!({"error": "a goal requires an objective"}));
    }
    let acceptance: Vec<String> = body
        .get("acceptance")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let max_turns = body
        .get("max_turns")
        .and_then(Value::as_u64)
        .unwrap_or(8)
        .clamp(1, 100) as u32;
    let repository = state
        .goal_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
    match repository
        .create_goal_loop(&id.to_string(), &objective, &acceptance, max_turns, None)
        .await
    {
        Ok(goal_id) => match repository.get_goal_loop(&goal_id).await {
            Ok(Some(goal)) => Json(json!({"data": goal})),
            _ => Json(json!({"data": {"id": goal_id}})),
        },
        Err(error) => Json(json!({"error": error.public_message()})),
    }
}

async fn run_evals(State(state): State<AppState>) -> Json<Value> {
    let catalogue: Vec<String> = state
        .tools
        .specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    let visible: Vec<String> = state
        .tools
        .visible_specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    let deferred: Vec<String> = state
        .tools
        .tool_search_plan()
        .deferred
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    let usage = match state.usage_repository.as_ref() {
        Some(repository) => repository.usage_totals(None).await,
        None => state.store.usage_totals(None).await,
    }
    .ok();
    Json(phoenix_evals::live_report(
        &catalogue, &visible, &deferred, usage,
    ))
}

async fn search_sessions(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Query(params): axum::extract::Query<SessionSearchParams>,
) -> Json<Value> {
    let request = phoenix_storage_surrealdb::SearchQuery {
        query: params.query,
        session_id: params.session_id,
        around_message_id: params.around_message_id,
        limit: params.limit.map(|value| value as usize),
        after: params.after,
        before: params.before,
        include_demoted: params.include_demoted.unwrap_or(false),
    };
    let repository = state.session_search_repository.clone().unwrap_or_else(|| {
        std::sync::Arc::new(state.store.clone())
            as std::sync::Arc<dyn phoenix_storage_surrealdb::SessionSearchRepository>
    });
    let owner = memory_owner_for_principal(&principal);
    let result = repository.scoped_to(&owner).search_sessions(&request).await;
    match result {
        Ok(results) => Json(json!({"data": results})),
        Err(error) => Json(json!({"error": error.to_string()})),
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct SessionSearchParams {
    pub query: Option<String>,
    pub session_id: Option<String>,
    pub around_message_id: Option<String>,
    pub limit: Option<u64>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub include_demoted: Option<bool>,
}
async fn list_learning_graph(State(state): State<AppState>) -> Json<Value> {
    let Some(root) = state
        .config
        .security
        .workspace_roots
        .first()
        .map(|path| path.as_path())
    else {
        return Json(json!({"data": {"nodes": [], "edges": [], "stats": {}}}));
    };
    let graph = phoenix_learning::workspace_learning_graph(root);
    Json(json!({"data": graph}))
}

async fn list_plugins(
    State(state): State<AppState>,
    route_report: Option<Extension<RouteAssemblyReport>>,
) -> Json<Value> {
    let (health, health_available, seams, seams_available) =
        match state.plugin_health_checker.clone() {
            Some(checker) => (
                checker.check().await,
                true,
                checker.seam_inventory().to_vec(),
                true,
            ),
            None => (Vec::new(), false, Vec::new(), false),
        };
    let routes = match route_report {
        Some(Extension(report)) => report.to_json(),
        None => json!({
            "available": false,
            "reason": "the router was assembled outside the recording path",
        }),
    };
    Json(json!({
        "data": state.plugin_statuses,
        "health": health,
        "health_available": health_available,
        "seams": seams,
        "seams_available": seams_available,
        "routes": routes,
    }))
}

async fn list_agents(State(state): State<AppState>, principal: Principal) -> Response {
    let roles = [
        phoenix_core::SpecialistRole::General,
        phoenix_core::SpecialistRole::Researcher,
        phoenix_core::SpecialistRole::Planner,
        phoenix_core::SpecialistRole::Architect,
        phoenix_core::SpecialistRole::Coder,
        phoenix_core::SpecialistRole::Reviewer,
        phoenix_core::SpecialistRole::Tester,
    ];
    let custom_agents =
        match routes::parity::agents_ext::custom_agent_catalog(&state, &principal).await {
            Ok(agents) => agents,
            Err(error) => return phoenix_error(error),
        };
    Json(json!({
        "data": roles.into_iter().map(|role| json!({
            "id": role.as_str(),
            "role": role.as_str(),
            "instruction": role.instruction(),
            "execution_enabled": state.config.orchestrator.enable_subagents,
            "tool_permissions": "inherited from the host tool policy; the role grants none",
        })).collect::<Vec<_>>(),
        "agents": custom_agents,
        "max_concurrency": state.config.orchestrator.max_concurrency,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MemoryCreateRequest {
    kind: MemoryKind,
    content: String,
    summary: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default = "default_memory_confidence")]
    confidence: f64,
    #[serde(default = "default_memory_salience")]
    salience: f64,
}

#[derive(Debug, Deserialize)]
struct MemorySearchQuery {
    q: Option<String>,
    limit: Option<usize>,
}

fn default_memory_confidence() -> f64 {
    0.5
}

fn default_memory_salience() -> f64 {
    0.5
}

async fn search_memory(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Query(query): axum::extract::Query<MemorySearchQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(20).clamp(1, 50);
    let memory = if state.memory_repository_injected {
        state
            .memory
            .for_owner(&memory_owner_for_principal(&principal))
    } else {
        state.memory.clone()
    };
    let owned = if state.memory_repository_injected {
        None
    } else {
        owned_ids(
            &state,
            &principal,
            phoenix_storage_surrealdb::OwnedResource::Memories,
        )
        .await
    };
    let result = match query.q.as_deref().filter(|q| !q.trim().is_empty()) {
        Some(q) => memory.search(q, Some("workspace"), limit).await.map(|hits| {
            json!({"data":hits.into_iter().filter(|hit| owned.as_ref().is_none_or(|ids| ids.contains(&hit.item.id.to_string()))).map(|hit| json!({"item":hit.item,"relevance":hit.score})).collect::<Vec<_>>()})
        }),
        None => memory
            .list("workspace", limit)
            .await
            .map(|items| {
                json!({"data":items.into_iter().filter(|item| owned.as_ref().is_none_or(|ids| ids.contains(&item.id.to_string()))).collect::<Vec<_>>()})
            }),
    };
    match result {
        Ok(body) => Json(body).into_response(),
        Err(PhoenixError::Invalid(message)) => api_error(StatusCode::BAD_REQUEST, message),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn create_memory(
    State(state): State<AppState>,
    principal: Principal,
    Json(request): Json<MemoryCreateRequest>,
) -> Response {
    if request.tags.len() > 32 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "at most 32 memory tags are allowed",
        );
    }
    let tags = request.tags.iter().map(String::as_str).collect::<Vec<_>>();
    let memory = if state.memory_repository_injected {
        state
            .memory
            .for_owner(&memory_owner_for_principal(&principal))
    } else {
        state.memory.clone()
    };
    let id = match memory
        .add_with_source(phoenix_memory::MemoryAddInput {
            kind: request.kind.as_str().to_string(),
            scope: "workspace".to_string(),
            content: request.content,
            summary: request.summary,
            tags: &tags,
            confidence: request.confidence,
            salience: request.salience,
            source_kind: "operator_api",
        })
        .await
    {
        Ok(id) => id,
        Err(PhoenixError::Invalid(message)) => return api_error(StatusCode::BAD_REQUEST, message),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    if !state.memory_repository_injected {
        if let Some(owner) = resolve_owner(&state, &principal).await {
            if let Err(error) = state
                .ownership_repository
                .set_resource_owner(
                    phoenix_storage_surrealdb::OwnedResource::Memories,
                    &id.to_string(),
                    &owner,
                )
                .await
            {
                tracing::warn!(%error, "failed to record memory ownership");
            }
        }
    }
    match memory.get(&id).await {
        Ok(Some(item)) => (StatusCode::CREATED, Json(json!({"data":item}))).into_response(),
        Ok(None) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "created memory could not be read back",
        ),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn delete_memory(
    State(state): State<AppState>,
    principal: Principal,
    Path(memory_id): Path<String>,
) -> Response {
    if memory_id.trim().is_empty() || memory_id.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "invalid memory ID");
    }
    let memory = if state.memory_repository_injected {
        state
            .memory
            .for_owner(&memory_owner_for_principal(&principal))
    } else {
        state.memory.clone()
    };
    match memory.get(&memory_id).await {
        Ok(None) => api_error(StatusCode::NOT_FOUND, "memory not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        Ok(Some(_)) => match memory.forget(&memory_id).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        },
    }
}

#[derive(Deserialize)]
struct UsageQuery {
    run_id: Option<String>,
    limit: Option<usize>,
}

async fn list_usage(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Query(query): axum::extract::Query<UsageQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let run_filter = match query.run_id.as_deref() {
        None => None,
        Some(raw) => match RunId::from_str(raw) {
            Ok(id) => Some(id.to_string()),
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
        },
    };
    let owned_runs = owned_ids(
        &state,
        &principal,
        phoenix_storage_surrealdb::OwnedResource::Runs,
    )
    .await;
    if let (Some(run_id), Some(owned)) = (run_filter.as_ref(), owned_runs.as_ref()) {
        if !owned.iter().any(|id| id == run_id) {
            return api_error(StatusCode::FORBIDDEN, "the run belongs to another account");
        }
    }
    let usage_repository = state.usage_repository.as_ref().map(|repository| {
        if principal.can_own_resources() {
            repository.scoped_to(&principal.id.to_string())
        } else {
            repository.clone()
        }
    });
    let totals_result = match usage_repository.as_ref() {
        Some(repository) => repository.usage_totals(run_filter.clone()).await,
        None => state.store.usage_totals(run_filter.clone()).await,
    };
    let totals = match totals_result {
        Ok(totals) => totals,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    let records_result = match usage_repository.as_ref() {
        Some(repository) => {
            repository
                .list_usage_records(run_filter.clone(), limit)
                .await
        }
        None => {
            state
                .store
                .list_usage_records(run_filter.clone(), limit)
                .await
        }
    };
    let records = match records_result {
        Ok(records) => records,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    let records: Vec<_> = records
        .into_iter()
        .filter(|record| match &owned_runs {
            None => true,
            Some(ids) => record
                .run_id
                .as_ref()
                .is_some_and(|run_id| ids.iter().any(|id| id == run_id)),
        })
        .collect();
    Json(phoenix_models::usage_response_json(
        run_filter, totals, records,
    ))
    .into_response()
}

#[derive(Deserialize)]
struct RoutingQuery {
    limit: Option<usize>,
}

async fn list_routing_decisions(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<RoutingQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let repository = state
        .routing_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    match repository.list_routing_decisions(limit).await {
        Ok(decisions) => Json(phoenix_workforce::routing_decisions_json(decisions)).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn list_run_tool_invocations(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let run_id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let owner = memory_owner_for_principal(&principal);
    let run = match state.run_repository.as_ref() {
        Some(repository) => repository.scoped_to(&owner).get_run(run_id).await,
        None => state.store.get_run(run_id).await,
    };
    match run {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        Ok(Some(_)) => {}
    }
    let invocations = match state.tool_ledger_repository.as_ref() {
        Some(repository) => {
            repository
                .scoped_to(&owner)
                .list_tool_invocations(run_id)
                .await
        }
        None => state.store.list_tool_invocations(run_id).await,
    };
    match invocations {
        Ok(invocations) => {
            phoenix_agent::runs_surface::run_tool_invocations_response(run_id, invocations)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

#[derive(Deserialize)]
struct ToolEffectReconciliationRequest {
    disposition: String,
    reason: String,
    evidence: Option<Value>,
}

async fn create_tool_effect_reconciliation(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_run_id, call_id)): Path<(String, String)>,
    Json(request): Json<ToolEffectReconciliationRequest>,
) -> Response {
    let evidence = request.evidence.unwrap_or(Value::Null);
    if !matches!(
        request.disposition.as_str(),
        "applied" | "not_applied" | "still_uncertain"
    ) || request.reason.trim().is_empty()
        || request.reason.len() > 2_000
        || serde_json::to_vec(&evidence).map_or(true, |bytes| bytes.len() > 8_000)
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid tool-effect reconciliation decision",
        );
    }
    let run_id = match RunId::from_str(&raw_run_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let owner = memory_owner_for_principal(&principal);
    let run = match state.run_repository.as_ref() {
        Some(repository) => repository.scoped_to(&owner).get_run(run_id).await,
        None => state.store.get_run(run_id).await,
    };
    match run {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        Ok(Some(_)) => {}
    }
    let Some(repository) = state.tool_ledger_repository.as_ref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "tool-effect reconciliation requires the SurrealDB primary backend",
        );
    };
    match repository
        .scoped_to(&owner)
        .reconcile_indeterminate_invocation(
            run_id,
            &call_id,
            &request.disposition,
            &owner,
            &request.reason,
            &evidence,
        )
        .await
    {
        Ok(record) => (
            StatusCode::CREATED,
            Json(json!({
                "data": {
                    "id": record.id,
                    "run_id": record.run_id,
                    "call_id": record.call_id,
                    "disposition": record.disposition,
                    "reviewer": record.reviewer,
                    "reason": record.reason,
                    "evidence": record.evidence,
                    "created_at": record.created_at,
                },
                "replay_enabled": false,
            })),
        )
            .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn list_tool_effect_reconciliations(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_run_id, call_id)): Path<(String, String)>,
) -> Response {
    let run_id = match RunId::from_str(&raw_run_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let owner = memory_owner_for_principal(&principal);
    let run = match state.run_repository.as_ref() {
        Some(repository) => repository.scoped_to(&owner).get_run(run_id).await,
        None => state.store.get_run(run_id).await,
    };
    match run {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        Ok(Some(_)) => {}
    }
    let Some(repository) = state.tool_ledger_repository.as_ref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "tool-effect reconciliation requires the SurrealDB primary backend",
        );
    };
    match repository
        .scoped_to(&owner)
        .list_tool_effect_reconciliations(run_id, &call_id)
        .await
    {
        Ok(records) => Json(json!({
            "run_id": run_id.to_string(),
            "call_id": call_id,
            "data": records.into_iter().map(|record| json!({
                "id": record.id,
                "disposition": record.disposition,
                "reviewer": record.reviewer,
                "reason": record.reason,
                "evidence": record.evidence,
                "created_at": record.created_at,
            })).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn list_thread_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let thread_id = match ThreadId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };

    let runs = match (
        state.conversation_repository.as_ref(),
        state.run_repository.as_ref(),
    ) {
        (None, None) => {
            match state.store.get_thread(thread_id).await {
                Ok(None) => return api_error(StatusCode::NOT_FOUND, "thread not found"),
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
                }
                Ok(Some(_)) => {}
            }
            state.store.list_runs_for_thread(thread_id, 100).await
        }
        (Some(conversations), Some(runs)) => {
            let owner = memory_owner_for_principal(&principal);
            match conversations.scoped_to(&owner).get_thread(thread_id).await {
                Ok(None) => return api_error(StatusCode::NOT_FOUND, "thread not found"),
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
                }
                Ok(Some(_)) => {}
            }
            runs.scoped_to(&owner)
                .list_runs_for_thread(thread_id, 100)
                .await
        }
        _ => {
            return api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "thread and run storage repositories must be configured together",
            );
        }
    };
    match runs {
        Ok(rows) => Json(json!({"data":rows.into_iter().map(|run| json!({
            "id":run.id,"thread_id":run.thread_id,"state":run.state,"model":run.model,"output":run.output,
            "created_at":run.created_at,"started_at":run.started_at,"ended_at":run.ended_at,
            "steps":run.steps,"tokens_in":run.tokens_in,"tokens_out":run.tokens_out,
            "cost_micros":run.cost_micros,"cancel_requested":run.cancel_requested,
            "error":run.error,"failure_class":run.failure_class,
        })).collect::<Vec<_>>()}))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn list_active_runs(State(state): State<AppState>, principal: Principal) -> Response {
    let rows = if let Some(repository) = state.run_repository.as_ref() {
        repository
            .scoped_to(&memory_owner_for_principal(&principal))
            .list_active_runs()
            .await
    } else {
        let owned = owned_ids(
            &state,
            &principal,
            phoenix_storage_surrealdb::OwnedResource::Runs,
        )
        .await;
        state.store.list_active_runs().await.map(|rows| {
            rows.into_iter()
                .filter(|run| owned.as_ref().is_none_or(|ids| ids.contains(&run.id)))
                .collect()
        })
    };
    match rows {
        Ok(rows) => phoenix_agent::runs_surface::active_runs_response(rows),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn run_recovery_snapshot(State(state): State<AppState>, principal: Principal) -> Response {
    let Some(repository) = state.run_repository.as_ref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "durable run recovery requires the selected run repository",
        );
    };
    let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
    let runs = match repository.list_active_runs().await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    let mut data = Vec::with_capacity(runs.len());
    for run in runs {
        let Ok(id) = RunId::from_str(&run.id) else {
            continue;
        };
        let latest = match repository.latest_event_seq(id).await {
            Ok(seq) if seq > 0 => repository
                .list_events_after(id, seq - 1, 1)
                .await
                .ok()
                .and_then(|mut rows| rows.pop()),
            _ => None,
        };
        data.push(json!({
            "id": run.id,
            "thread_id": run.thread_id,
            "state": run.state,
            "model": run.model,
            "created_at": run.created_at,
            "started_at": run.started_at,
            "cancel_requested": run.cancel_requested,
            "error": run.error,
            "failure_class": run.failure_class,
            "latest_event": latest.map(|event| json!({
                "sequence": event.seq,
                "kind": event.kind,
                "severity": event.severity,
                "message": event.message,
                "created_at": event.created_at,
            })),
        }));
    }
    Json(json!({"data": data})).into_response()
}

async fn cancel_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Cancel,
    ) {
        return response;
    }
    let id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    // Resolve the run before the cancellation write so an unknown id is a
    // typed 404 and an already-settled run is a typed 409, not a 500 from the
    // storage layer's record error. A run whose cancellation was already
    // requested stays idempotent (202 below), matching the storage contract
    // that checks `cancel_requested` before the terminal state.
    let repository: std::sync::Arc<dyn RunRepository> = state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(&principal));
    match repository.get_run(id).await {
        Ok(Some(run)) if run.cancel_requested => {}
        Ok(Some(run)) => {
            if phoenix_core::RunState::parse(&run.state).is_some_and(|state| state.is_terminal()) {
                return api_error(
                    StatusCode::CONFLICT,
                    format!("run is already settled in state `{}`", run.state),
                );
            }
        }
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return phoenix_error(error),
    }
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&memory_owner_for_principal(&principal));
    match request_run_cancellation_retrying(&agent, id).await {
        Ok(()) => (
            StatusCode::ACCEPTED,
            Json(json!({"run_id":id,"cancel_requested":true})),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

/// Request cancellation of one run, retrying a transient run-event write
/// conflict.
///
/// The running turn appends its own run events while the cancellation record is
/// written, and the run-event sequence is assigned in a read-then-create
/// transaction, so a concurrent commit can conflict. Cancellation is the
/// explicit boundary and is idempotent in storage (a second request returns
/// early once `cancel_requested` is set), so retrying cannot double-cancel; the
/// error text is the only conflict classification the flattened
/// `PhoenixError::Storage` variant preserves.
async fn request_run_cancellation_retrying(
    agent: &AgentRunner,
    run_id: RunId,
) -> phoenix_core::Result<()> {
    const ATTEMPTS: u32 = 4;
    for attempt in 1..=ATTEMPTS {
        match agent.request_run_cancellation(run_id).await {
            Ok(()) => return Ok(()),
            Err(error) if attempt < ATTEMPTS && is_transient_run_event_conflict(&error) => {
                tokio::time::sleep(std::time::Duration::from_millis(50 * u64::from(attempt))).await;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn is_transient_run_event_conflict(error: &PhoenixError) -> bool {
    match error {
        PhoenixError::Storage(message) => {
            let message = message.to_ascii_lowercase();
            [
                "write conflict",
                "transaction conflict",
                "can be retried",
                "concurrent transaction",
                "too many concurrent",
            ]
            .iter()
            .any(|needle| message.contains(needle))
        }
        _ => false,
    }
}

async fn cancel_thread_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_thread_id, raw_run_id)): Path<(String, String)>,
) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Cancel,
    ) {
        return response;
    }
    let thread_id = match ThreadId::from_str(&raw_thread_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let run_id = match RunId::from_str(&raw_run_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let repository: std::sync::Arc<dyn RunRepository> = state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(&principal));
    match repository.get_run(run_id).await {
        Ok(Some(run)) if run.thread_id == thread_id.to_string() => {}
        Ok(Some(_)) => return api_error(StatusCode::NOT_FOUND, "run not found for this thread"),
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return phoenix_error(error),
    }
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&memory_owner_for_principal(&principal));
    match request_run_cancellation_retrying(&agent, run_id).await {
        Ok(()) => (
            StatusCode::ACCEPTED,
            Json(json!({"run_id":run_id,"cancel_requested":true})),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn resume_thread_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_thread_id, raw_run_id)): Path<(String, String)>,
) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Execute,
    ) {
        return response;
    }
    let thread_id = match ThreadId::from_str(&raw_thread_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let run_id = match RunId::from_str(&raw_run_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let repository: std::sync::Arc<dyn RunRepository> = state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    match repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .get_run(run_id)
        .await
    {
        Ok(Some(run)) if run.thread_id == thread_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "run not found for this thread"),
        Err(error) => return phoenix_error(error),
    }
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&memory_owner_for_principal(&principal));
    match agent.resume_interrupted_run(run_id).await {
        Ok(row) => (StatusCode::OK, Json(message_json(row))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn resume_interrupted_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Execute,
    ) {
        return response;
    }
    let id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&memory_owner_for_principal(&principal));
    match agent.resume_interrupted_run(id).await {
        Ok(row) => (StatusCode::OK, Json(message_json(row))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn list_pending_approvals(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Approvals,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let repository = state
        .approval_repository
        .scoped_to(&memory_owner_for_principal(&principal));
    match repository.list_pending_approvals(100).await {
        Ok(rows) => Json(json!({"data":rows.into_iter().map(approval_json).collect::<Vec<_>>()}))
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn list_resumable_approvals(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Approvals,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let repository = state
        .approval_repository
        .scoped_to(&memory_owner_for_principal(&principal));
    match repository.list_resumable_approvals(200).await {
        Ok(rows) => Json(json!({"data": rows.into_iter().map(approval_json).collect::<Vec<_>>()}))
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalDecisionInput {
    allow: bool,
    note: Option<String>,
    scope: Option<String>,
}

async fn decide_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<ApprovalDecisionInput>,
) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Approvals,
        phoenix_security::identity::Action::Write,
    ) {
        return response;
    }
    if ApprovalId::from_str(&raw_id).is_err() {
        return api_error(StatusCode::BAD_REQUEST, "invalid approval id");
    }
    let scope = match input.scope.as_deref() {
        None | Some("once") => None,
        Some("session") => Some("session"),
        Some(_) => return api_error(StatusCode::BAD_REQUEST, "scope must be `once` or `session`"),
    };
    let repository = state
        .approval_repository
        .scoped_to(&memory_owner_for_principal(&principal));
    let actor = if principal.can_own_resources() {
        principal.id.to_string()
    } else {
        "local-operator".into()
    };
    match repository
        .decide_tool_approval(&raw_id, input.allow, &actor, input.note.as_deref(), scope)
        .await
    {
        Ok(row) => (StatusCode::OK, Json(approval_json(row))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalRevokeInput {
    reason: String,
}

async fn revoke_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<ApprovalRevokeInput>,
) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Approvals,
        phoenix_security::identity::Action::Write,
    ) {
        return response;
    }
    if ApprovalId::from_str(&raw_id).is_err() {
        return api_error(StatusCode::BAD_REQUEST, "invalid approval id");
    }
    let reason = input.reason.trim();
    if reason.is_empty() || reason.len() > 1024 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "revocation reason must contain 1 to 1024 bytes",
        );
    }
    let repository = state
        .approval_repository
        .scoped_to(&memory_owner_for_principal(&principal));
    match repository.get_approval(&raw_id).await {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "approval not found"),
        Ok(Some(row)) if row.state == "approved" => {}
        Ok(Some(row)) => {
            return api_error(
                StatusCode::CONFLICT,
                format!("approval is {} and cannot be revoked", row.state),
            );
        }
        Err(error) => return phoenix_error(error),
    }
    match repository.revoke_tool_approval(&raw_id, reason).await {
        Ok(()) => Json(json!({"id": raw_id, "revoked": true})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn expire_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    if let Err(response) = routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Approvals,
        phoenix_security::identity::Action::Write,
    ) {
        return response;
    }
    if ApprovalId::from_str(&raw_id).is_err() {
        return api_error(StatusCode::BAD_REQUEST, "invalid approval id");
    }
    let repository = state
        .approval_repository
        .scoped_to(&memory_owner_for_principal(&principal));
    match repository.get_approval(&raw_id).await {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "approval not found"),
        Ok(Some(row)) if matches!(row.state.as_str(), "pending" | "approved") => {}
        Ok(Some(row)) => {
            return api_error(
                StatusCode::CONFLICT,
                format!("approval is {} and cannot expire", row.state),
            );
        }
        Err(error) => return phoenix_error(error),
    }
    match repository.expire_tool_approval(&raw_id).await {
        Ok(true) => Json(json!({"id": raw_id, "expired": true})).into_response(),
        Ok(false) => api_error(StatusCode::CONFLICT, "approval is not past its expiry"),
        Err(error) => phoenix_error(error),
    }
}

async fn resume_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    for resource in [
        phoenix_security::identity::Resource::Approvals,
        phoenix_security::identity::Resource::Runs,
    ] {
        if let Err(response) = routes::browser::require_permission(
            &state,
            &principal,
            resource,
            phoenix_security::identity::Action::Execute,
        ) {
            return response;
        }
    }
    let id = match ApprovalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid approval id"),
    };
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&memory_owner_for_principal(&principal));
    match agent.resume_approved_call(id).await {
        Ok(row) => (StatusCode::OK, Json(message_json(row))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn get_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Runs,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return api_error(StatusCode::FORBIDDEN, "run read permission is required");
    }
    let id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let repository: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository> = state
        .run_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)))
        .unwrap_or_else(|| {
            state
                .store
                .repositories()
                .runs
                .scoped_to(&memory_owner_for_principal(&principal))
        });
    match repository.get_run(id).await {
        Ok(found) => phoenix_agent::runs_surface::run_detail_response(found),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn list_run_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let owner_id = memory_owner_for_principal(&principal);
    if state.run_repository.is_some() != state.conversation_repository.is_some() {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run and conversation storage repositories must be configured together",
        );
    }
    let runs: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository> = state
        .run_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&owner_id))
        .unwrap_or_else(|| {
            let repository: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository> =
                std::sync::Arc::new(state.store.clone());
            repository.scoped_to(&owner_id)
        });
    match runs.get_run(id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
    let conversations: std::sync::Arc<dyn phoenix_storage_surrealdb::ConversationRepository> =
        state
            .conversation_repository
            .as_ref()
            .map(|repository| repository.scoped_to(&owner_id))
            .unwrap_or_else(|| {
                let repository: std::sync::Arc<
                    dyn phoenix_storage_surrealdb::ConversationRepository,
                > = std::sync::Arc::new(state.store.clone());
                repository.scoped_to(&owner_id)
            });
    match conversations.list_run_messages(&id.to_string(), 5000).await {
        Ok(rows) => phoenix_agent::runs_surface::run_messages_response(rows),
        Err(error) => phoenix_error(error),
    }
}

async fn list_child_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    if let Some(repository) = state.run_repository.as_ref() {
        let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
        return match repository.list_child_run_activity(id, 128).await {
            Ok(children) => phoenix_agent::runs_surface::child_runs_response(children),
            Err(error) => phoenix_error(error),
        };
    }
    match state.store.get_run(id).await {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        Ok(Some(_)) => {}
    }
    match state.store.list_child_run_activity(id, 128).await {
        Ok(children) => phoenix_agent::runs_surface::child_runs_response(children),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn list_run_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    if let Some(repository) = state.run_repository.as_ref() {
        let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
        match repository.get_run(id).await {
            Ok(Some(_)) => {}
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
            Err(error) => {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
            }
        }
        return match repository.list_events_after(id, 0, 200).await {
            Ok(rows) => phoenix_agent::runs_surface::run_events_response(rows),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        };
    }
    match state.store.get_run(id).await {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        Ok(Some(_)) => {}
    }
    match state.store.list_events(id, 200).await {
        Ok(rows) => phoenix_agent::runs_surface::run_events_response(rows),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn stream_run_events(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    principal: Principal,
    headers: HeaderMap,
) -> Response {
    let id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Runs,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return api_error(StatusCode::FORBIDDEN, "run read permission is required");
    }
    let repository: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository> = state
        .run_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)))
        .unwrap_or_else(|| {
            state
                .store
                .repositories()
                .runs
                .scoped_to(&memory_owner_for_principal(&principal))
        });
    match repository.get_run(id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
    let header_cursor = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok());
    let query_cursor = headers
        .get("x-phoenix-event-cursor")
        .and_then(|value| value.to_str().ok());
    phoenix_agent::runs_surface::run_events_stream_response(
        repository,
        id,
        header_cursor,
        query_cursor,
    )
    .await
}

async fn stream_thread_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_thread_id, raw_run_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Runs,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return api_error(StatusCode::FORBIDDEN, "run read permission is required");
    }
    let thread_id = match ThreadId::from_str(&raw_thread_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let run_id = match RunId::from_str(&raw_run_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let repository: std::sync::Arc<dyn RunRepository> = state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    match repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .get_run(run_id)
        .await
    {
        Ok(Some(run)) if run.thread_id == thread_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "run not found for this thread"),
        Err(error) => return phoenix_error(error),
    }
    stream_run_events(State(state), Path(raw_run_id), principal, headers).await
}

#[derive(Deserialize)]
struct ThreadRunStreamControl {
    action: Option<String>,
    wait: Option<u8>,
}

async fn control_thread_run_stream(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_thread_id, raw_run_id)): Path<(String, String)>,
    Query(control): Query<ThreadRunStreamControl>,
    headers: HeaderMap,
) -> Response {
    let action = if control.action.is_some() {
        phoenix_security::identity::Action::Execute
    } else {
        phoenix_security::identity::Action::Read
    };
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Runs,
            action,
        ),
    ) {
        return api_error(
            StatusCode::FORBIDDEN,
            if action == phoenix_security::identity::Action::Execute {
                "run cancellation permission is required"
            } else {
                "run read permission is required"
            },
        );
    }
    let thread_id = match ThreadId::from_str(&raw_thread_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let run_id = match RunId::from_str(&raw_run_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let repository: std::sync::Arc<dyn RunRepository> = state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    match repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .get_run(run_id)
        .await
    {
        Ok(Some(run)) if run.thread_id == thread_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "run not found for this thread"),
        Err(error) => return phoenix_error(error),
    }
    if control.action.is_none() {
        if control.wait.unwrap_or(0) > 0 {
            return api_error(
                StatusCode::BAD_REQUEST,
                "wait requires a cancellation action",
            );
        }
        return stream_run_events(State(state), Path(raw_run_id), principal, headers).await;
    }
    match control.action.as_deref() {
        Some("interrupt") => {}
        Some("rollback") => {
            return api_error(
                StatusCode::NOT_IMPLEMENTED,
                "run rollback requires the checkpoint restore capability",
            );
        }
        Some(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "action must be interrupt or rollback",
            )
        }
        None => return api_error(StatusCode::BAD_REQUEST, "action is required"),
    }
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&memory_owner_for_principal(&principal));
    if let Err(error) = request_run_cancellation_retrying(&agent, run_id).await {
        return phoenix_error(error);
    }
    if control.wait.unwrap_or(0) > 0 {
        let started = tokio::time::Instant::now();
        loop {
            match repository
                .scoped_to(&memory_owner_for_principal(&principal))
                .get_run(run_id)
                .await
            {
                Ok(Some(run))
                    if matches!(run.state.as_str(), "completed" | "failed" | "cancelled") =>
                {
                    return StatusCode::NO_CONTENT.into_response();
                }
                Ok(Some(_)) => {}
                Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
                Err(error) => return phoenix_error(error),
            }
            if started.elapsed() >= std::time::Duration::from_secs(30) {
                return StatusCode::ACCEPTED.into_response();
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    stream_run_events(State(state), Path(raw_run_id), principal, headers).await
}
async fn list_threads(State(state): State<AppState>, principal: Principal) -> Response {
    if let Some(repository) = state.conversation_repository.as_ref() {
        let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
        return match repository.list_threads(200).await {
            Ok(rows) => {
                Json(json!({"data": rows.into_iter().map(thread_json).collect::<Vec<_>>()}))
                    .into_response()
            }
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        };
    }
    match state.store.list_threads(200).await {
        Ok(rows) => {
            let owned = owned_ids(
                &state,
                &principal,
                phoenix_storage_surrealdb::OwnedResource::Threads,
            )
            .await;
            let data = rows
                .into_iter()
                .filter(|row| owned.as_ref().is_none_or(|ids| ids.contains(&row.id)))
                .map(thread_json)
                .collect::<Vec<_>>();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

async fn owned_ids(
    state: &AppState,
    principal: &Principal,
    resource: phoenix_storage_surrealdb::OwnedResource,
) -> Option<Vec<String>> {
    if !principal.can_own_resources() {
        return None;
    }
    match state
        .ownership_repository
        .list_owned_ids(resource, &principal.id.to_string(), 10_000)
        .await
    {
        Ok(ids) => Some(ids),
        Err(error) => {
            tracing::warn!(%error, "failed to list owned resources");
            Some(Vec::new())
        }
    }
}

async fn list_goals(State(state): State<AppState>, principal: Principal) -> Response {
    if let Some(repository) = &state.task_repository {
        let scoped = repository.scoped_to(&memory_owner_for_principal(&principal));
        return match scoped.list_goals(200).await {
            Ok(rows) => Json(json!({"data": rows.into_iter().map(goal_json).collect::<Vec<_>>()}))
                .into_response(),
            Err(error) => phoenix_error(error),
        };
    }
    match state.store.list_goals(200).await {
        Ok(rows) => {
            let owned = owned_ids(
                &state,
                &principal,
                phoenix_storage_surrealdb::OwnedResource::Goals,
            )
            .await;
            let data = rows
                .into_iter()
                .filter(|row| owned.as_ref().is_none_or(|ids| ids.contains(&row.id)))
                .map(goal_json)
                .collect::<Vec<_>>();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

#[derive(Deserialize)]
struct CreateGoal {
    title: String,
    description: Option<String>,
    plan: Option<String>,
}

async fn create_goal(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<CreateGoal>,
) -> Response {
    let title = input.title.trim();
    if title.is_empty()
        || title.len() > 512
        || input
            .description
            .as_ref()
            .is_some_and(|v| v.len() > 16 * 1024)
        || input.plan.as_ref().is_some_and(|v| v.len() > 64 * 1024)
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "title must be 1–512 bytes; description and plan are bounded to 16 KiB and 64 KiB",
        );
    }
    let goal = GoalRow {
        id: GoalId::new().to_string(),
        title: title.to_owned(),
        description: input.description,
        state: phoenix_core::GoalState::Draft.as_str().into(),
        plan: input.plan,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
        budget: None,
        result: None,
    };
    if let Some(repository) = &state.task_repository {
        let scoped = repository.scoped_to(&memory_owner_for_principal(&principal));
        return match scoped.insert_goal(&goal).await {
            Ok(()) => (StatusCode::CREATED, Json(goal_json(goal))).into_response(),
            Err(error) => phoenix_error(error),
        };
    }
    match state.store.insert_goal(&goal).await {
        Ok(()) => {
            if let Some(owner) = resolve_owner(&state, &principal).await {
                if let Err(error) = state
                    .ownership_repository
                    .set_resource_owner(
                        phoenix_storage_surrealdb::OwnedResource::Goals,
                        &goal.id,
                        &owner,
                    )
                    .await
                {
                    tracing::warn!(%error, "failed to record goal ownership");
                }
            }
            (StatusCode::CREATED, Json(goal_json(goal))).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn get_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    if let Some(repository) = &state.task_repository {
        return match repository
            .scoped_to(&memory_owner_for_principal(&principal))
            .get_goal(id)
            .await
        {
            Ok(Some(goal)) => Json(goal_json(goal)).into_response(),
            Ok(None) => api_error(StatusCode::NOT_FOUND, "goal not found"),
            Err(error) => phoenix_error(error),
        };
    }
    match state.store.get_goal(id).await {
        Ok(Some(goal)) => Json(goal_json(goal)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

#[derive(Deserialize)]
struct StateUpdate {
    state: String,
}

async fn update_goal_state(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<StateUpdate>,
) -> Response {
    let id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let next = match phoenix_core::GoalState::parse(&input.state) {
        Some(next) => next,
        None => return api_error(StatusCode::BAD_REQUEST, "unknown goal state"),
    };
    let goal_repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    if next == phoenix_core::GoalState::Completed {
        let integrity = if let Some(repository) = state.goal_contract_repository.as_ref() {
            repository
                .scoped_to(&memory_owner_for_principal(&principal))
                .check_goal_integrity(id)
                .await
        } else if goal_repository.is_some() {
            return api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "goal integrity checks are unavailable for the configured storage backend",
            );
        } else {
            state.store.check_goal_integrity(id).await
        };
        let integrity = match integrity {
            Ok(integrity) => integrity,
            Err(error) => return phoenix_error(error),
        };
        if !integrity.complete {
            let goal = match if let Some(repository) = &goal_repository {
                repository.get_goal(id).await
            } else {
                state.store.get_goal(id).await
            } {
                Ok(Some(goal)) => goal,
                Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
                Err(error) => return phoenix_error(error),
            };
            return Json(json!({
                "data": goal_json(goal),
                "integrity": {
                    "met": integrity.met,
                    "unmet": integrity.unmet,
                    "tasks_without_result": integrity.tasks_without_result,
                    "complete": false,
                },
            }))
            .into_response();
        }
    }
    let update = if let Some(repository) = &goal_repository {
        repository.update_goal_state(id, next).await
    } else {
        state.store.update_goal_state(id, next).await
    };
    if let Err(error) = update {
        return phoenix_error(error);
    }
    let goal = match if let Some(repository) = &goal_repository {
        repository.get_goal(id).await
    } else {
        state.store.get_goal(id).await
    } {
        Ok(Some(goal)) => goal,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    Json(goal_json(goal)).into_response()
}

async fn list_goal_tasks(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let task_repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    if let Some(repository) = &task_repository {
        match repository.get_goal(id).await {
            Ok(Some(_)) => {}
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
            Err(error) => return phoenix_error(error),
        }
        return match repository.list_tasks_by_goal(id).await {
            Ok(tasks) => {
                Json(json!({"data": tasks.into_iter().map(task_json).collect::<Vec<_>>()}))
                    .into_response()
            }
            Err(error) => phoenix_error(error),
        };
    }
    match state.store.get_goal(id).await {
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        Ok(Some(_)) => {}
    }
    match state.store.list_tasks_by_goal(id).await {
        Ok(tasks) => Json(json!({"data":tasks.into_iter().map(task_json).collect::<Vec<_>>()}))
            .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn analyze_persisted_goal_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    match if let Some(repository) = &repository {
        repository.get_goal(goal_id).await
    } else {
        state.store.get_goal(goal_id).await
    } {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => return phoenix_error(error),
    };
    let tasks = match if let Some(repository) = &repository {
        repository.list_goal_task_graph_rows(goal_id).await
    } else {
        state.store.list_goal_task_graph_rows(goal_id).await
    } {
        Ok(tasks) => tasks,
        Err(error) => return phoenix_error(error),
    };
    if tasks.is_empty() {
        return api_error(StatusCode::CONFLICT, "goal has no persisted task plan");
    }
    if tasks.len() > phoenix_orchestrator::graph::MAX_GRAPH_NODES {
        return api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "plan exceeds graph analysis node limit",
        );
    }
    let edges = match if let Some(repository) = &repository {
        repository.list_goal_task_dependency_edges(goal_id).await
    } else {
        state.store.list_goal_task_dependency_edges(goal_id).await
    } {
        Ok(edges) => edges,
        Err(error) => return phoenix_error(error),
    };
    let routes = match if let Some(repository) = &repository {
        repository.list_goal_task_routes(goal_id).await
    } else {
        state.store.list_goal_task_routes(goal_id).await
    } {
        Ok(routes) => routes,
        Err(error) => return phoenix_error(error),
    };
    match phoenix_orchestrator::inspect_goal_plan(&tasks, &edges, &routes) {
        Ok(graph) => Json(json!({"workflow": graph.analysis})).into_response(),
        Err(error) => api_error(StatusCode::UNPROCESSABLE_ENTITY, error.public_message()),
    }
}

#[derive(Deserialize)]
struct TaskQuery {
    state: Option<String>,
    limit: Option<usize>,
}

async fn list_tasks(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Query(query): axum::extract::Query<TaskQuery>,
) -> Response {
    let raw_state = query.state.as_deref().unwrap_or("verifying");
    let task_state = match phoenix_core::TaskState::parse(raw_state) {
        Some(task_state) => task_state,
        None => return api_error(StatusCode::BAD_REQUEST, "unknown task state"),
    };
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    if let Some(repository) = &state.task_repository {
        return match repository
            .scoped_to(&memory_owner_for_principal(&principal))
            .list_tasks_by_state(task_state, limit)
            .await
        {
            Ok(tasks) => Json(json!({"data":tasks.into_iter().map(task_json).collect::<Vec<_>>()}))
                .into_response(),
            Err(error) => phoenix_error(error),
        };
    }
    match state.store.list_tasks_by_state(task_state, limit).await {
        Ok(tasks) => Json(json!({"data":tasks.into_iter().map(task_json).collect::<Vec<_>>()}))
            .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerClaimRequest {
    worker_id: String,
    #[serde(default = "default_worker_concurrency")]
    max_concurrency: usize,
    #[serde(default = "default_worker_lease")]
    lease_seconds: u64,
}

fn default_worker_concurrency() -> usize {
    1
}
fn default_worker_lease() -> u64 {
    60
}

async fn claim_worker_task(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Json(input): Json<WorkerClaimRequest>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authenticated worker identity required",
        );
    }
    let worker_id = input.worker_id.trim();
    if worker_id.is_empty() || worker_id.len() > 128 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "worker_id must contain 1 to 128 bytes",
        );
    }
    if !(1..=128).contains(&input.max_concurrency) || !(5..=3600).contains(&input.lease_seconds) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "max_concurrency must be 1..128 and lease_seconds 5..3600",
        );
    }
    match state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .claim_next_task(worker_id, input.max_concurrency, input.lease_seconds)
        .await
    {
        Ok(Some(claim)) => {
            Json(json!({"data": task_json(claim.task), "lease_expires_at": claim.lease_expires_at}))
                .into_response()
        }
        Ok(None) => (StatusCode::NO_CONTENT, "").into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn renew_worker_lease(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(raw_task_id): Path<String>,
    Json(input): Json<WorkerLeaseRenewRequest>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authenticated worker identity required",
        );
    }
    let task_id = match TaskId::from_str(&raw_task_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid task id"),
    };
    let worker_id = input.worker_id.trim();
    if worker_id.is_empty() || worker_id.len() > 128 || !(5..=3600).contains(&input.lease_seconds) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "worker_id must contain 1 to 128 bytes and lease_seconds must be 5..3600",
        );
    }
    match state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .renew_task_lease(task_id, worker_id, input.lease_seconds)
        .await
    {
        Ok(Some(lease_expires_at)) => {
            Json(json!({"task_id":task_id,"lease_expires_at":lease_expires_at})).into_response()
        }
        Ok(None) => api_error(
            StatusCode::CONFLICT,
            "task lease is not owned by this worker or has expired",
        ),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerLeaseRenewRequest {
    worker_id: String,
    #[serde(default = "default_worker_lease")]
    lease_seconds: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerTaskResultRequest {
    worker_id: String,
    result: String,
    #[serde(default)]
    evidence: Value,
}

async fn complete_worker_task(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(raw_task_id): Path<String>,
    Json(input): Json<WorkerTaskResultRequest>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authenticated worker identity required",
        );
    }
    let task_id = match TaskId::from_str(&raw_task_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid task id"),
    };
    if input.worker_id.trim().is_empty()
        || input.worker_id.len() > 128
        || input.result.len() > 1_000_000
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "worker_id and result exceed allowed bounds",
        );
    }
    match state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .complete_task_claim(
            task_id,
            input.worker_id.trim(),
            &input.result,
            &input.evidence,
        )
        .await
    {
        Ok(()) => Json(json!({"task_id":task_id,"accepted":true})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerTaskFailureRequest {
    worker_id: String,
    error: String,
}

async fn fail_worker_task(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(raw_task_id): Path<String>,
    Json(input): Json<WorkerTaskFailureRequest>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authenticated worker identity required",
        );
    }
    let task_id = match TaskId::from_str(&raw_task_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid task id"),
    };
    if input.worker_id.trim().is_empty()
        || input.worker_id.len() > 128
        || input.error.len() > 16_384
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "worker_id and error exceed allowed bounds",
        );
    }
    match state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .fail_task_claim(task_id, input.worker_id.trim(), &input.error)
        .await
    {
        Ok(next) => {
            Json(json!({"task_id":task_id,"failed":true,"state":next.as_str()})).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerCancellationQuery {
    worker_id: String,
    attempt: i64,
}

async fn worker_cancellation_status(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(raw_task_id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<WorkerCancellationQuery>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authenticated worker identity required",
        );
    }
    let task_id = match TaskId::from_str(&raw_task_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid task id"),
    };
    if query.worker_id.trim().is_empty() || query.worker_id.len() > 128 || query.attempt < 1 {
        return api_error(StatusCode::BAD_REQUEST, "worker_id and attempt are invalid");
    }
    match state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .task_cancellation_requested(task_id, query.worker_id.trim(), query.attempt)
        .await
    {
        Ok(requested) => Json(
            json!({"task_id":task_id,"attempt":query.attempt,"cancellation_requested":requested}),
        )
        .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn acknowledge_worker_cancellation(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(raw_task_id): Path<String>,
    Json(query): Json<WorkerCancellationQuery>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authenticated worker identity required",
        );
    }
    let task_id = match TaskId::from_str(&raw_task_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid task id"),
    };
    if query.worker_id.trim().is_empty() || query.worker_id.len() > 128 || query.attempt < 1 {
        return api_error(StatusCode::BAD_REQUEST, "worker_id and attempt are invalid");
    }
    match state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .finish_task_cancellation(task_id, query.worker_id.trim(), query.attempt)
        .await
    {
        Ok(()) => Json(json!({"task_id":task_id,"attempt":query.attempt,"acknowledged":true}))
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn recover_worker_leases(state: ScopedAppState, principal: Principal) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authenticated owner identity required",
        );
    }
    match state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .recover_expired_task_leases()
        .await
    {
        Ok(recovered) => Json(json!({"recovered":recovered})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
struct CreateGoalTask {
    title: String,
    description: Option<String>,
    parent_id: Option<String>,
    priority: Option<i64>,
    acceptance: Option<String>,
    max_attempts: Option<i64>,
    role: Option<String>,
}

async fn apply_goal_hierarchical_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<phoenix_orchestrator::hierarchical_plan::HierarchicalPlan>,
) -> Response {
    let compiled = match phoenix_orchestrator::hierarchical_plan::compile_hierarchical_plan(&input)
    {
        Ok(compiled) => compiled,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, error.public_message()),
    };
    let metadata =
        match phoenix_orchestrator::hierarchical_plan::hierarchy_metadata(&input, &compiled) {
            Ok(metadata) => metadata,
            Err(error) => return api_error(StatusCode::BAD_REQUEST, error.public_message()),
        };
    let plan = GoalPlanRequest {
        summary: compiled.summary,
        tasks: compiled
            .tasks
            .into_iter()
            .map(|task| PlannedTask {
                key: task.key,
                title: task.title,
                description: task.description,
                role: task.role,
                depends_on: task.depends_on,
                acceptance: task.acceptance,
                priority: Some(task.priority),
            })
            .collect(),
        routes: None,
        workflow_analysis: None,
        plan_metadata: Some(metadata),
    };
    apply_goal_plan(State(state), principal, Path(raw_id), Json(plan)).await
}

async fn get_hierarchical_goal_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    let goal = match if let Some(repository) = &repository {
        repository.get_goal(goal_id).await
    } else {
        state.store.get_goal(goal_id).await
    } {
        Ok(Some(goal)) => goal,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => return phoenix_error(error),
    };
    let Some(plan_json) = goal.plan.as_deref() else {
        return api_error(StatusCode::CONFLICT, "goal has no persisted plan");
    };
    let plan: Value = match serde_json::from_str(plan_json) {
        Ok(plan) => plan,
        Err(_) => return api_error(StatusCode::CONFLICT, "persisted goal plan is invalid"),
    };
    let Some(hierarchy) = plan.get("hierarchy") else {
        return api_error(
            StatusCode::NOT_FOUND,
            "goal plan has no phase/lane hierarchy",
        );
    };
    let tasks = match if let Some(repository) = &repository {
        repository.list_tasks_by_goal(goal_id).await
    } else {
        state.store.list_tasks_by_goal(goal_id).await
    } {
        Ok(tasks) => tasks,
        Err(error) => return phoenix_error(error),
    };
    let task_by_id: std::collections::HashMap<_, _> = tasks
        .into_iter()
        .map(|task| (task.id.clone(), task))
        .collect();
    let mut links = hierarchy
        .get("task_links")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for link in links.values_mut() {
        let task_id = link.get("task_id").and_then(Value::as_str);
        let task = task_id.and_then(|id| task_by_id.get(id));
        link["task"] = task
            .map(|task| {
                json!({
                    "id": task.id,
                    "title": task.title,
                    "state": task.state,
                    "attempts": task.attempts,
                    "owner_agent": task.owner_agent,
                    "started_at": task.started_at,
                    "ended_at": task.ended_at,
                })
            })
            .unwrap_or(Value::Null);
    }
    let mut hierarchy = hierarchy.clone();
    hierarchy["task_links"] = Value::Object(links);
    Json(json!({
        "goal_id": goal_id.to_string(),
        "summary": plan.get("summary").cloned().unwrap_or(Value::Null),
        "hierarchy": hierarchy,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GoalFlowPlanRequest {
    summary: String,
    flow: String,
    tasks: BTreeMap<String, phoenix_orchestrator::flow::FlowTaskDefinition>,
}

async fn apply_goal_flow(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<GoalFlowPlanRequest>,
) -> Response {
    let compiled = match phoenix_orchestrator::flow::compile_flow(&input.flow, &input.tasks) {
        Ok(compiled) => compiled,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, error.public_message()),
    };
    let workflow_analysis = compiled.analysis;
    let plan = GoalPlanRequest {
        summary: input.summary,
        tasks: compiled
            .tasks
            .into_iter()
            .map(|task| PlannedTask {
                key: task.key,
                title: task.title,
                description: task.description,
                role: task.role,
                depends_on: task.depends_on,
                acceptance: task.acceptance,
                priority: Some(task.priority),
            })
            .collect(),
        routes: None,
        workflow_analysis: Some(workflow_analysis),
        plan_metadata: None,
    };
    apply_goal_plan(State(state), principal, Path(raw_id), Json(plan)).await
}

async fn project_goal_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    let tasks = match if let Some(repository) = &repository {
        repository.list_tasks_by_goal(goal_id).await
    } else {
        state.store.list_tasks_by_goal(goal_id).await
    } {
        Ok(tasks) => tasks,
        Err(error) => return phoenix_error(error),
    };
    if tasks.is_empty() {
        return api_error(StatusCode::CONFLICT, "the goal has no persisted plan");
    }
    let mut plan = Vec::with_capacity(tasks.len());
    for task in &tasks {
        let Ok(task_id) = task.id.parse::<phoenix_core::TaskId>() else {
            return api_error(
                StatusCode::CONFLICT,
                "the plan holds a task with an invalid id",
            );
        };
        let dependencies = match if let Some(repository) = &repository {
            repository.list_task_dependencies(task_id).await
        } else {
            state.store.list_task_dependencies(task_id).await
        } {
            Ok(dependencies) => dependencies,
            Err(error) => return phoenix_error(error),
        };
        plan.push(phoenix_orchestrator::projection::PlanTask {
            id: task.id.clone(),
            title: task.title.clone(),
            depends_on: dependencies.into_iter().map(|id| id.to_string()).collect(),
            role: task.role.clone(),
            acceptance: task.acceptance.clone(),
        });
    }
    let projection = match phoenix_orchestrator::projection::PlanProjection::of(&plan) {
        Ok(projection) => projection,
        Err(reason) => return api_error(StatusCode::CONFLICT, &reason),
    };
    let workspace = state.config.security.workspace_roots.first().cloned();
    let findings = phoenix_orchestrator::projection::lint_plan(&plan, workspace.as_deref());
    Json(json!({
        "goal_id": goal_id.to_string(),
        "projection": projection,
        "lint": findings,
        "refused": phoenix_orchestrator::projection::refuses(&findings),
    }))
    .into_response()
}

async fn create_goal_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<CreateGoalTask>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let task_repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    let goal_result = if let Some(repository) = &task_repository {
        repository.get_goal(goal_id).await
    } else {
        state.store.get_goal(goal_id).await
    };
    let goal = match goal_result {
        Ok(Some(goal)) => goal,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    let title = input.title.trim();
    let priority = input.priority.unwrap_or(0);
    let max_attempts = input.max_attempts.unwrap_or(1);
    let role = match input.role.as_deref() {
        Some(raw) => match phoenix_core::SpecialistRole::parse(raw) {
            Some(role) => Some(role.as_str().to_owned()),
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "unknown specialist role; query /api/agents for available roles",
                );
            }
        },
        None => None,
    };
    if title.is_empty()
        || title.len() > 512
        || !(-100..=100).contains(&priority)
        || !(1..=10).contains(&max_attempts)
        || input
            .description
            .as_ref()
            .is_some_and(|v| v.len() > 16 * 1024)
        || input
            .acceptance
            .as_ref()
            .is_some_and(|v| v.len() > 16 * 1024)
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid task fields: title is 1–512 bytes, priority is -100..100, attempts are 1..10, and text fields are bounded to 16 KiB",
        );
    }
    let parent_id = match input.parent_id {
        Some(raw_parent) => {
            let parent = match TaskId::from_str(&raw_parent) {
                Ok(parent) => parent,
                Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid parent task id"),
            };
            let parent_result = if let Some(repository) = &task_repository {
                repository.get_task(parent).await
            } else {
                state.store.get_task(parent).await
            };
            match parent_result {
                Ok(Some(task)) if task.goal_id == goal.id => Some(parent.to_string()),
                Ok(Some(_)) => {
                    return api_error(
                        StatusCode::BAD_REQUEST,
                        "parent task belongs to a different goal",
                    );
                }
                Ok(None) => return api_error(StatusCode::NOT_FOUND, "parent task not found"),
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
                }
            }
        }
        None => None,
    };
    let task = TaskRow {
        id: TaskId::new().to_string(),
        goal_id: goal.id,
        parent_id,
        title: title.to_owned(),
        description: input.description,
        role,
        state: phoenix_core::TaskState::Pending.as_str().into(),
        priority,
        acceptance: input.acceptance,
        result: None,
        error: None,
        attempts: 0,
        max_attempts,
        model: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        owner_agent: None,
        ..Default::default()
    };
    let insert_result = if let Some(repository) = &task_repository {
        repository.insert_task(&task).await
    } else {
        state.store.insert_task(&task).await
    };
    match insert_result {
        Ok(()) => (StatusCode::CREATED, Json(task_json(task))).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

async fn update_goal_task_state(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, raw_task_id)): Path<(String, String)>,
    Json(input): Json<StateUpdate>,
) -> Response {
    let (goal_id, task_id) = match parse_goal_task_ids(&raw_goal_id, &raw_task_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let next = match phoenix_core::TaskState::parse(&input.state) {
        Some(next) => next,
        None => return api_error(StatusCode::BAD_REQUEST, "unknown task state"),
    };
    let repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    match if let Some(repository) = &repository {
        repository.get_task(task_id).await
    } else {
        state.store.get_task(task_id).await
    } {
        Ok(Some(task)) if task.goal_id == goal_id.to_string() => {}
        Ok(Some(_)) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return phoenix_error(error),
    }
    let update = if let Some(repository) = &repository {
        repository.update_task_state(task_id, next).await
    } else {
        state.store.update_task_state(task_id, next).await
    };
    match update {
        Ok(()) => match if let Some(repository) = &repository {
            repository.get_task(task_id).await
        } else {
            state.store.get_task(task_id).await
        } {
            Ok(Some(updated)) => Json(task_json(updated)).into_response(),
            Ok(None) => api_error(StatusCode::NOT_FOUND, "task not found"),
            Err(error) => phoenix_error(error),
        },
        Err(error) => phoenix_error(error),
    }
}

async fn cancel_goal_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, raw_task_id)): Path<(String, String)>,
) -> Response {
    let (goal_id, task_id) = match parse_goal_task_ids(&raw_goal_id, &raw_task_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let task_repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    let task_result = if let Some(repository) = &task_repository {
        repository.get_task(task_id).await
    } else {
        state.store.get_task(task_id).await
    };
    match task_result {
        Ok(Some(task)) if task.goal_id == goal_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
    let cancellation_result = if let Some(repository) = &task_repository {
        repository.request_task_cancellation(task_id).await
    } else {
        state.store.request_task_cancellation(task_id).await
    };
    match cancellation_result {
        Ok(phoenix_storage_surrealdb::TaskCancellationStatus::Requested) => (
            StatusCode::ACCEPTED,
            Json(json!({"task_id":task_id,"status":"cancellation_requested"})),
        )
            .into_response(),
        Ok(phoenix_storage_surrealdb::TaskCancellationStatus::Cancelled) => (
            StatusCode::OK,
            Json(json!({"task_id":task_id,"status":"cancelled"})),
        )
            .into_response(),
        Ok(phoenix_storage_surrealdb::TaskCancellationStatus::AlreadyCancelled) => (
            StatusCode::OK,
            Json(json!({"task_id":task_id,"status":"already_cancelled"})),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

/// Delete one task. This removes only the task row: child tasks keep their
/// `parent_id` (detach) and the goal itself is untouched, which matches
/// `TaskRepository::delete_task` rather than inventing a cascade in the API.
async fn delete_goal_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, raw_task_id)): Path<(String, String)>,
) -> Response {
    let (goal_id, task_id) = match parse_goal_task_ids(&raw_goal_id, &raw_task_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let repository = state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(&principal));
    match repository.get_task(task_id).await {
        Ok(Some(task)) if task.goal_id == goal_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return phoenix_error(error),
    }
    match repository.delete_task(&task_id.to_string()).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => phoenix_error(error),
    }
}

async fn get_goal_task_dependencies(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, raw_task_id)): Path<(String, String)>,
) -> Response {
    let (goal_id, task_id) = match parse_goal_task_ids(&raw_goal_id, &raw_task_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    match if let Some(repository) = &repository {
        repository.get_task(task_id).await
    } else {
        state.store.get_task(task_id).await
    } {
        Ok(Some(task)) if task.goal_id == goal_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return phoenix_error(error),
    }
    match if let Some(repository) = &repository {
        repository.list_task_dependencies(task_id).await
    } else {
        state.store.list_task_dependencies(task_id).await
    } {
        Ok(dependencies) => {
            Json(json!({"task_id":task_id,"depends_on":dependencies})).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
struct SetTaskDependencies {
    #[serde(default)]
    depends_on: Vec<String>,
}

async fn set_goal_task_dependencies(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, raw_task_id)): Path<(String, String)>,
    Json(input): Json<SetTaskDependencies>,
) -> Response {
    let (goal_id, task_id) = match parse_goal_task_ids(&raw_goal_id, &raw_task_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    if input.depends_on.len() > 50 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "a task may have at most 50 direct dependencies",
        );
    }
    let repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    match if let Some(repository) = &repository {
        repository.get_task(task_id).await
    } else {
        state.store.get_task(task_id).await
    } {
        Ok(Some(task)) if task.goal_id == goal_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return phoenix_error(error),
    }
    let mut dependencies = Vec::with_capacity(input.depends_on.len());
    for raw_dependency in input.depends_on {
        match TaskId::from_str(&raw_dependency) {
            Ok(id) => dependencies.push(id),
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid dependency task id"),
        }
    }
    match if let Some(repository) = &repository {
        repository
            .replace_task_dependencies(task_id, dependencies)
            .await
    } else {
        state
            .store
            .set_task_dependencies(task_id, dependencies)
            .await
    } {
        Ok(()) => match if let Some(repository) = &repository {
            repository.list_task_dependencies(task_id).await
        } else {
            state.store.list_task_dependencies(task_id).await
        } {
            Ok(dependencies) => {
                Json(json!({"task_id":task_id,"depends_on":dependencies})).into_response()
            }
            Err(error) => phoenix_error(error),
        },
        Err(error) => phoenix_error(error),
    }
}

async fn get_goal_task_events(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, raw_task_id)): Path<(String, String)>,
) -> Response {
    let (goal_id, task_id) = match parse_goal_task_ids(&raw_goal_id, &raw_task_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    match if let Some(repository) = &repository {
        repository.get_task(task_id).await
    } else {
        state.store.get_task(task_id).await
    } {
        Ok(Some(task)) if task.goal_id == goal_id.to_string() => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return phoenix_error(error),
    }
    match if let Some(repository) = &repository {
        repository.list_task_events(task_id, 200).await
    } else {
        state.store.list_task_events(task_id, 200).await
    } {
        Ok(events) => Json(json!({"data":events.into_iter().map(|event| {
            let detail = serde_json::from_str::<Value>(&event.detail).unwrap_or(Value::Null);
            json!({"id":event.id,"task_id":event.task_id,"seq":event.seq,"kind":event.kind,
                "from_state":event.from_state,"to_state":event.to_state,"worker_id":event.worker_id,
                "detail":detail,"created_at":event.created_at})
        }).collect::<Vec<_>>()}))
        .into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskReviewRequest {
    decision: String,
    reason: Option<String>,
    evidence: Option<Value>,
    reviewer: Option<String>,
}

async fn resolve_goal_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, raw_task_id)): Path<(String, String)>,
    Json(input): Json<TaskReviewRequest>,
) -> Response {
    let (goal_id, task_id) = match parse_goal_task_ids(&raw_goal_id, &raw_task_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let decision = match phoenix_storage_surrealdb::TaskReviewDecision::parse(input.decision.trim())
    {
        Some(decision) => decision,
        None => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "decision must be `accept` or `reject`",
            );
        }
    };
    let task_repository = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&memory_owner_for_principal(&principal)));
    let task_result = if let Some(repository) = &task_repository {
        repository.get_task(task_id).await
    } else {
        state.store.get_task(task_id).await
    };
    match task_result {
        Ok(Some(task)) if task.goal_id == goal_id.to_string() => {
            if task.state != "verifying" {
                return api_error(
                    StatusCode::CONFLICT,
                    "only tasks awaiting verification can be resolved",
                );
            }
        }
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "task not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
    if input
        .reason
        .as_ref()
        .is_some_and(|reason| reason.len() > 4096)
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "review reason must be at most 4096 bytes",
        );
    }
    let reviewer = input
        .reviewer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("local_operator");
    let reason = input.reason.unwrap_or_default();
    let evidence = input
        .evidence
        .unwrap_or_else(|| json!({"kind": "operator_review"}));
    let review_result = if let Some(repository) = &task_repository {
        repository
            .resolve_task_review(task_id, decision, reviewer, &reason, &evidence)
            .await
    } else {
        state
            .store
            .resolve_task_review(task_id, decision, reviewer, &reason, evidence)
            .await
    };
    match review_result {
        Ok(next) => {
            let updated_result = if let Some(repository) = &task_repository {
                repository.get_task(task_id).await
            } else {
                state.store.get_task(task_id).await
            };
            match updated_result {
                Ok(Some(updated)) => Json(json!({
                    "task": task_json(updated),
                    "next_state": next.as_str(),
                }))
                .into_response(),
                Ok(None) => api_error(StatusCode::NOT_FOUND, "task not found"),
                Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
            }
        }
        Err(error) => phoenix_error(error),
    }
}

pub(crate) fn goal_json(goal: GoalRow) -> Value {
    json!({"id":goal.id,"title":goal.title,"description":goal.description,"state":goal.state,"plan":goal.plan,"created_at":goal.created_at,"updated_at":goal.updated_at,"completed_at":goal.completed_at,"budget":goal.budget,"result":goal.result})
}

fn task_json(task: TaskRow) -> Value {
    json!({"id":task.id,"goal_id":task.goal_id,"parent_id":task.parent_id,"title":task.title,"description":task.description,"role":task.role,"state":task.state,"priority":task.priority,"acceptance":task.acceptance,"result":task.result,"error":task.error,"attempts":task.attempts,"max_attempts":task.max_attempts,"model":task.model,"created_at":task.created_at,"updated_at":task.updated_at,"started_at":task.started_at,"ended_at":task.ended_at,"tokens_in":task.tokens_in,"tokens_out":task.tokens_out,"cost_micros":task.cost_micros,"owner_agent":task.owner_agent})
}

#[derive(Deserialize)]
struct CreateThread {
    title: Option<String>,
    workspace: Option<String>,
}

async fn create_thread(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<CreateThread>,
) -> Response {
    let id = ThreadId::new();
    if let Some(repository) = state.conversation_repository.as_ref() {
        let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
        return match repository
            .create_thread(id, input.title.as_deref(), input.workspace.as_deref())
            .await
        {
            Ok(()) => match repository.get_thread(id).await {
                Ok(Some(row)) => (StatusCode::CREATED, Json(thread_json(row))).into_response(),
                Ok(None) => api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "created thread could not be read back",
                ),
                Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
            },
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
        };
    }
    match state
        .store
        .create_thread(id, input.title.as_deref(), input.workspace.as_deref())
        .await
    {
        Ok(()) => {
            if let Some(owner) = resolve_owner(&state, &principal).await {
                if let Err(error) = state
                    .ownership_repository
                    .set_resource_owner(
                        phoenix_storage_surrealdb::OwnedResource::Threads,
                        &id.to_string(),
                        &owner,
                    )
                    .await
                {
                    tracing::warn!(%error, "failed to record thread ownership");
                }
            }
            match state.store.get_thread(id).await {
                Ok(Some(row)) => (StatusCode::CREATED, Json(thread_json(row))).into_response(),
                Ok(None) => api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "created thread could not be read back",
                ),
                Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
            }
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

async fn list_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let id = match ThreadId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let repository: std::sync::Arc<dyn phoenix_storage_surrealdb::ConversationRepository> = state
        .conversation_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    let repository = repository.scoped_to(&memory_owner_for_principal(&principal));
    match repository.get_thread(id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "thread not found"),
        Err(error) => return phoenix_error(error),
    }
    let rows = match repository.list_messages(id, 500).await {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    match messages_with_tool_receipts(&state, &principal, &rows).await {
        Ok(data) => Json(json!({"data": data})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
struct NewMessage {
    content: String,
}

#[derive(Deserialize)]
struct NewThreadRun {
    #[serde(default)]
    assistant_id: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    input: Option<Value>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    context: Option<Value>,
    #[serde(default)]
    config: Option<Value>,
    #[serde(default)]
    reasoning_effort: Option<String>,
    #[serde(default)]
    autonomous: Option<bool>,
    #[serde(default)]
    checkpoint: Option<Value>,
    #[serde(default)]
    metadata: Option<Value>,
}

fn thread_run_content(input: &NewThreadRun) -> Result<String, Response> {
    let content = input
        .content
        .as_deref()
        .map(str::to_owned)
        .or_else(|| extract_latest_user_input(input.input.as_ref()));
    let Some(content) = content else {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "input must include a non-empty user message",
        ));
    };
    if content.trim().is_empty() || content.len() > 64 * 1024 {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "content must be non-empty and at most 64 KiB",
        ));
    }
    Ok(content)
}

#[derive(Default)]
struct RunSettings {
    model: Option<String>,
    reasoning_effort: Option<String>,
    autonomous: Option<bool>,
}

/// The composer's "Default (auto-routed)" choice sends the literal sentinel
/// `default`, not a model id. It means "no explicit override": the run uses the
/// configured default model and its ordered fallback chain. A model genuinely
/// configured under that name still resolves normally, and an empty string is
/// never a model.
const AUTO_MODEL_SENTINEL: &str = "default";

fn normalize_model_choice(
    model: Option<String>,
    is_configured: impl Fn(&str) -> bool,
) -> Option<String> {
    model.filter(|model| {
        let trimmed = model.trim();
        !trimmed.is_empty() && !(trimmed == AUTO_MODEL_SENTINEL && !is_configured(trimmed))
    })
}

#[cfg(test)]
mod auto_model_tests {
    use super::*;

    #[test]
    fn the_default_sentinel_is_not_a_model_override() {
        assert_eq!(
            normalize_model_choice(Some("default".into()), |_| false),
            None
        );
    }

    #[test]
    fn a_real_model_named_default_still_resolves() {
        assert_eq!(
            normalize_model_choice(Some("default".into()), |model| model == "default"),
            Some("default".to_string())
        );
    }

    #[test]
    fn explicit_models_are_kept_and_blank_choices_are_dropped() {
        assert_eq!(
            normalize_model_choice(Some("ovhcloud-anonymous/gpt-oss-120b".into()), |_| false),
            Some("ovhcloud-anonymous/gpt-oss-120b".to_string())
        );
        assert_eq!(normalize_model_choice(Some("  ".into()), |_| true), None);
        assert_eq!(normalize_model_choice(None, |_| true), None);
    }
}

fn requested_run_settings(input: &NewThreadRun) -> Result<RunSettings, Response> {
    let mut settings = RunSettings {
        model: input.model.clone(),
        ..RunSettings::default()
    };
    if let Some(context) = input.context.as_ref() {
        let Value::Object(context) = context else {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "`context` must be an object",
            ));
        };
        for key in context.keys() {
            if key != "model_name" {
                return Err(api_error(
                    StatusCode::NOT_IMPLEMENTED,
                    format!(
                        "thread runs do not support `context.{key}`; send run options in `config.configurable`"
                    ),
                ));
            }
        }
        match context.get("model_name") {
            None | Some(Value::Null) => {}
            Some(Value::String(model)) => settings.model = Some(model.clone()),
            Some(_) => {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "`context.model_name` must be a string",
                ))
            }
        }
    }
    if let Some(config) = input.config.as_ref() {
        let Value::Object(config) = config else {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "`config` must be an object",
            ));
        };
        for key in config.keys() {
            if key != "configurable" {
                return Err(api_error(
                    StatusCode::NOT_IMPLEMENTED,
                    format!("thread runs do not support `config.{key}`"),
                ));
            }
        }
        match config.get("configurable") {
            None | Some(Value::Null) => {}
            Some(Value::Object(configurable)) => {
                for (key, value) in configurable {
                    match key.as_str() {
                        "model_name" => {
                            let Some(model) = value.as_str() else {
                                return Err(api_error(
                                    StatusCode::BAD_REQUEST,
                                    "`config.configurable.model_name` must be a string",
                                ));
                            };
                            settings.model = Some(model.to_owned());
                        }
                        "reasoning_effort" => {
                            let Some(effort) = value.as_str() else {
                                return Err(api_error(
                                    StatusCode::BAD_REQUEST,
                                    "`config.configurable.reasoning_effort` must be a string",
                                ));
                            };
                            settings.reasoning_effort = Some(effort.to_owned());
                        }
                        "is_plan_mode" => {
                            if value.as_bool().unwrap_or(true) {
                                return Err(api_error(
                                    StatusCode::NOT_IMPLEMENTED,
                                    "per-run `is_plan_mode` is not implemented; set the durable execution mode with POST /api/plan-mode/mode",
                                ));
                            }
                        }
                        other => {
                            return Err(api_error(
                                StatusCode::NOT_IMPLEMENTED,
                                format!("thread runs do not support `config.configurable.{other}`"),
                            ));
                        }
                    }
                }
            }
            Some(_) => {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "`config.configurable` must be an object",
                ))
            }
        }
    }
    if let Some(effort) = input.reasoning_effort.as_ref() {
        settings.reasoning_effort = Some(effort.clone());
    }
    settings.autonomous = input.autonomous;
    if input.checkpoint.is_some() || input.metadata.is_some() {
        return Err(api_error(
            StatusCode::NOT_IMPLEMENTED,
            "replay with `checkpoint`/`metadata` is not implemented; Phoenix has no checkpoint fork on the run path",
        ));
    }
    Ok(settings)
}

async fn agent_for_run(
    state: &AppState,
    principal: &Principal,
    assistant_id: Option<&str>,
    model: Option<&str>,
    reasoning_effort: Option<&str>,
    autonomous: Option<bool>,
) -> Result<AgentRunner, Response> {
    let owner = memory_owner_for_principal(principal);
    let mut agent = state.agent.clone().with_memory_owner(&owner);
    let mut run_model = model.map(str::to_owned);
    let assistant_id = match assistant_id {
        Some(value) if value.trim().is_empty() => {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "assistant_id must not be empty",
            ));
        }
        Some(value) => Some(value.trim()),
        None => None,
    };
    if let Some(reference) = assistant_id.filter(|reference| {
        !matches!(
            reference.to_ascii_lowercase().as_str(),
            "lead_agent" | "default"
        )
    }) {
        let bots = state.bots().scoped_to(&owner);
        let bot = match bots.get_bot(reference).await {
            Ok(Some(bot)) => Some(bot),
            Ok(None) => match bots.get_bot_by_name(reference).await {
                Ok(bot) => bot,
                Err(error) => return Err(phoenix_error(error)),
            },
            Err(error) => return Err(phoenix_error(error)),
        };
        let Some(bot) = bot else {
            return Err(api_error(
                StatusCode::NOT_FOUND,
                format!("unknown assistant `{reference}`"),
            ));
        };
        if run_model.is_none() {
            run_model = bot.model.clone();
        }
        agent = agent.specialize_for_bot(&bot).map_err(phoenix_error)?;
    }
    // A bot or caller may store the same auto sentinel; it still means "use
    // the configured default", never a literal model id.
    let run_model = normalize_model_choice(run_model, |model| {
        state.config.resolve_model_id(model).is_some()
    });
    if let Some(model) = run_model.as_deref() {
        if state.config.resolve_model_id(model).is_none() {
            let Some((config, models)) = saved_model_runtime(state, principal, model).await? else {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    format!("unknown configured model `{model}`"),
                ));
            };
            agent = agent.with_model_runtime(config, models);
        }
        agent = agent.with_model_override(model).map_err(phoenix_error)?;
    }
    agent = agent
        .with_reasoning_effort(reasoning_effort.map(str::to_owned))
        .map_err(phoenix_error)?;
    agent = agent.with_autonomous(autonomous);
    Ok(agent)
}

async fn saved_model_runtime(
    state: &AppState,
    principal: &Principal,
    requested_model: &str,
) -> Result<Option<(Config, ModelRouter)>, Response> {
    let Some(ledger) = state.capability_ledger.as_ref() else {
        return Ok(None);
    };
    let owner = memory_owner_for_principal(principal);
    let owner_ledger = ledger.scoped_to(&owner);
    let records = match owner_ledger.list("model_provider", None, 200).await {
        Ok(records) => records,
        Err(error) => return Err(routes::parity::map_error(error)),
    };
    for record in records {
        if record.state == "removed"
            || !record
                .body
                .get("configured")
                .and_then(Value::as_bool)
                .unwrap_or(true)
        {
            continue;
        }
        let Some(provider_id) = record.body.get("provider").and_then(Value::as_str) else {
            continue;
        };
        let Some(model_ids) = record.body.get("models").and_then(Value::as_array) else {
            continue;
        };
        let model_id = model_ids.iter().filter_map(Value::as_str).find(|model_id| {
            let canonical = if provider_id == "custom" {
                (*model_id).to_owned()
            } else {
                format!("{provider_id}:{model_id}")
            };
            canonical == requested_model
        });
        let Some(model_id) = model_id else {
            continue;
        };

        let mut config = state.config.clone();
        let mut pinned_endpoint = None;
        let provider_index = if let Some(index) = config
            .providers
            .iter()
            .position(|provider| provider.id == provider_id)
        {
            if !config.providers[index].enabled {
                return Err(api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!(
                        "provider `{provider_id}` is disabled by Phoenix runtime configuration"
                    ),
                ));
            }
            index
        } else {
            let profiles = config.provider_profiles();
            let profile = profiles.get(provider_id).cloned();
            let catalog_entry = config
                .model_catalog()
                .map_err(|error| api_error(StatusCode::SERVICE_UNAVAILABLE, error))?
                .into_iter()
                .find(|entry| entry.id == provider_id);
            let catalog_declares_openai_compat = catalog_entry
                .as_ref()
                .and_then(|entry| entry.default_use.as_deref())
                .is_some_and(|adapter| adapter.contains("ChatOpenAI"));
            if provider_id != "custom" && profile.is_none() && !catalog_declares_openai_compat {
                return Err(api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!(
                        "Phoenix has no supported provider adapter profile for `{provider_id}`"
                    ),
                ));
            }
            let saved_base_url = record
                .body
                .get("base_url")
                .and_then(Value::as_str)
                .filter(|url| !url.trim().is_empty());
            let base_url = saved_base_url
                .map(str::to_owned)
                .or_else(|| {
                    profile
                        .as_ref()
                        .and_then(|profile| profile.base_url.clone())
                })
                .or_else(|| {
                    catalog_entry
                        .as_ref()
                        .and_then(|entry| entry.base_url.clone())
                })
                .ok_or_else(|| {
                    api_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "saved provider has no runtime endpoint",
                    )
                })?;
            let saved_kind = record
                .body
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("remote");
            if !matches!(saved_kind, "remote" | "local") {
                return Err(api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "saved provider kind is invalid",
                ));
            }
            let allow_local = saved_kind == "local"
                || profile
                    .as_ref()
                    .is_some_and(|profile| profile.auth_type == phoenix_config::AuthType::None);
            let egress = config.egress_policy();
            let (hostname, addresses) =
                routes::parity::surfaces::resolve_provider_runtime_addresses(
                    &base_url,
                    allow_local,
                    &egress,
                )
                .await
                .map_err(|error| api_error(StatusCode::BAD_REQUEST, error))?;
            let profile_name = profile.as_ref().map(|profile| profile.name.clone());
            let kind = profile
                .as_ref()
                .map(|profile| profile.wire_api.kind())
                .unwrap_or(phoenix_core::ProviderKind::OpenAiCompatible);
            let wire_api = profile
                .as_ref()
                .map(|profile| match profile.wire_api {
                    phoenix_config::ProfileWireApi::Responses => phoenix_config::WireApi::Responses,
                    _ => phoenix_config::WireApi::ChatCompletions,
                })
                .unwrap_or_default();
            config.providers.push(phoenix_config::ProviderConfig {
                id: provider_id.to_owned(),
                enabled: true,
                kind,
                wire_api,
                profile: profile_name,
                base_url,
                ..phoenix_config::ProviderConfig::default()
            });
            pinned_endpoint = Some((hostname, addresses));
            config.providers.len() - 1
        };
        let resolved_provider = config
            .resolve_providers()
            .map_err(|error| api_error(StatusCode::SERVICE_UNAVAILABLE, error))?
            .into_iter()
            .find(|provider| provider.id == provider_id)
            .ok_or_else(|| {
                api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "configured provider could not be resolved",
                )
            })?;
        if pinned_endpoint.is_none() {
            if let Some(saved_base_url) = record.body.get("base_url").and_then(Value::as_str) {
                let saved = saved_base_url.trim_end_matches('/');
                let configured = resolved_provider.base_url.trim_end_matches('/');
                if !saved.is_empty() && saved != configured {
                    return Err(api_error(
                    StatusCode::CONFLICT,
                    "saved provider endpoint differs from the operator-enabled runtime endpoint",
                ));
                }
            }
        }

        if let Some(credential_ref) = record.body.get("credential_ref").and_then(Value::as_str) {
            let credential = match owner_ledger.get("credential_vault", credential_ref).await {
                Ok(Some(credential)) => credential,
                Ok(None) => {
                    return Err(api_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "saved provider credential is missing",
                    ))
                }
                Err(error) => return Err(routes::parity::map_error(error)),
            };
            if credential.body.get("provider").and_then(Value::as_str) != Some(provider_id) {
                return Err(api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "saved provider credential does not match its provider",
                ));
            }
            config.providers[provider_index].api_key =
                routes::operations::resolve_credential_ref(state, principal, credential_ref)
                    .await?;
        }
        if let Some(env_name) = record.body.get("api_key_env").and_then(Value::as_str) {
            let value = std::env::var(env_name)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    api_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        format!(
                            "provider credential environment variable {} is unavailable",
                            env_name
                        ),
                    )
                })?;
            config.providers[provider_index].api_key = phoenix_security::Secret::new(value);
        }
        if let Some(headers_ref) = record.body.get("headers_ref").and_then(Value::as_str) {
            let header_record = match owner_ledger.get("credential_vault", headers_ref).await {
                Ok(Some(header_record)) => header_record,
                Ok(None) => {
                    return Err(api_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "saved provider headers are missing",
                    ))
                }
                Err(error) => return Err(routes::parity::map_error(error)),
            };
            if header_record.body.get("provider").and_then(Value::as_str) != Some(provider_id)
                || header_record.body.get("name").and_then(Value::as_str)
                    != Some("endpoint_headers")
            {
                return Err(api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "saved provider header reference is invalid",
                ));
            }
            let encrypted_headers =
                routes::operations::resolve_credential_ref(state, principal, headers_ref).await?;
            let value: Value = serde_json::from_str(encrypted_headers.expose()).map_err(|_| {
                api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "saved provider headers are not valid JSON",
                )
            })?;
            let headers =
                routes::parity::surfaces::validate_provider_headers(&value).map_err(|_| {
                    api_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "saved provider headers failed validation",
                    )
                })?;
            config.providers[provider_index].headers.extend(headers);
        }
        if config.providers[provider_index].api_key.is_empty() {
            let profile = config.provider_profiles().get(provider_id).cloned();
            let env_name = state
                .config
                .model_catalog()
                .map_err(|error| api_error(StatusCode::SERVICE_UNAVAILABLE, error))?
                .into_iter()
                .find(|entry| entry.id == provider_id)
                .and_then(|entry| entry.key_env)
                .into_iter()
                .chain(profile.into_iter().flat_map(|profile| profile.env_vars))
                .find(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty()));
            if let Some(env_name) = env_name {
                if let Ok(value) = std::env::var(env_name) {
                    config.providers[provider_index].api_key = phoenix_security::Secret::new(value);
                }
            }
        }
        let profile = config.provider_profiles().get(provider_id).cloned();
        let keyless = profile
            .as_ref()
            .is_some_and(|profile| profile.auth_type == phoenix_config::AuthType::None)
            || state
                .config
                .model_catalog()
                .map_err(|error| api_error(StatusCode::SERVICE_UNAVAILABLE, error))?
                .iter()
                .any(|entry| entry.id == provider_id && entry.category == "keyless_free");
        let header_auth = config.providers[provider_index].headers.keys().any(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "authorization" | "x-api-key" | "api-key" | "x-auth-token"
            )
        });
        if config.providers[provider_index].api_key.is_empty() && !keyless && !header_auth {
            return Err(api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("provider `{provider_id}` has no usable API credential"),
            ));
        }

        let runtime_model_id = if provider_id == "custom" {
            model_id.to_owned()
        } else {
            format!("{provider_id}:{model_id}")
        };
        if !config
            .models
            .iter()
            .any(|model| model.id == runtime_model_id)
        {
            let display_name =
                if record.body.get("model_id").and_then(Value::as_str) == Some(model_id) {
                    record
                        .body
                        .get("display_name")
                        .and_then(Value::as_str)
                        .unwrap_or(model_id)
                } else {
                    model_id
                };
            config.models.push(phoenix_config::ModelConfig {
                id: runtime_model_id,
                provider: provider_id.to_owned(),
                model: model_id.to_owned(),
                display_name: display_name.to_owned(),
                ..phoenix_config::ModelConfig::default()
            });
        }
        let router = if let Some((hostname, addresses)) = pinned_endpoint.as_ref() {
            state
                .models
                .with_runtime_config_pinned(&config, provider_id, hostname, addresses)
        } else {
            state.models.with_runtime_config(&config)
        }
        .map_err(phoenix_error)?;
        return Ok(Some((config, router)));
    }
    Ok(None)
}

/// One validated thread-run request: the same content, settings and agent the
/// admitted-run (`POST .../runs`), wait (`.../runs/wait`) and SSE
/// (`.../runs/stream`) entry points all use. Keeping one preparation function
/// is what stops the SSE route from starting a second, differently configured
/// execution path.
struct PreparedThreadRun {
    thread_id: ThreadId,
    content: String,
    settings: RunSettings,
    agent: AgentRunner,
}

async fn prepare_thread_run(
    state: &AppState,
    principal: &Principal,
    raw_id: &str,
    input: &NewThreadRun,
) -> Result<PreparedThreadRun, Response> {
    if !state.auth.allows(
        principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Threads,
            phoenix_security::identity::Action::Execute,
        ),
    ) {
        return Err(api_error(
            StatusCode::FORBIDDEN,
            "thread execution permission is required",
        ));
    }
    let mut settings = requested_run_settings(input)?;
    // "Default (auto-routed)" is a sentinel, not a model id: drop it so the
    // configured default and its fallback chain resolve the run.
    settings.model = normalize_model_choice(settings.model, |model| {
        state.config.resolve_model_id(model).is_some()
    });
    let thread_id = ThreadId::from_str(raw_id)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid thread id"))?;
    let content = thread_run_content(input)?;
    let conversations = state
        .conversation_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(principal));
    let thread_lookup = async {
        let started = std::time::Instant::now();
        let result = conversations.get_thread(thread_id).await;
        (result, started.elapsed().as_millis() as u64)
    };
    // Own the settings fields the selection reads: the future is pinned until
    // the end of the function, so borrowing `settings` here would keep it
    // borrowed past the point where it is moved into the prepared run.
    let model_choice = settings.model.clone();
    let reasoning_effort = settings.reasoning_effort.clone();
    let autonomous = settings.autonomous;
    let agent_selection = async {
        let started = std::time::Instant::now();
        let result = agent_for_run(
            state,
            principal,
            input.assistant_id.as_deref(),
            model_choice.as_deref(),
            reasoning_effort.as_deref(),
            autonomous,
        )
        .await;
        (result, started.elapsed().as_millis() as u64)
    };
    // These reads do not depend on each other. Await both, then retain the
    // established error precedence: an unknown thread stays a 404 even when
    // assistant selection also fails.
    tokio::pin!(thread_lookup, agent_selection);
    let mut agent_result = None;
    let (thread_result, thread_lookup_ms) = tokio::select! {
        thread = &mut thread_lookup => thread,
        agent = &mut agent_selection => {
            agent_result = Some(agent);
            thread_lookup.await
        }
    };
    tracing::debug!(
        thread_lookup_ms,
        agent_selection_ms = agent_result.as_ref().map(|(_, elapsed_ms)| *elapsed_ms),
        "thread run preparation reads completed"
    );
    match thread_result {
        Ok(Some(_)) => tracing::debug!(thread_lookup_ms, "thread run target loaded"),
        Ok(None) => {
            tracing::debug!(thread_lookup_ms, "thread run target was not found");
            return Err(api_error(StatusCode::NOT_FOUND, "thread not found"));
        }
        Err(error) => {
            tracing::debug!(thread_lookup_ms, "thread run target lookup failed");
            return Err(phoenix_error(error));
        }
    }
    let agent = match agent_result {
        Some((result, _)) => result?,
        None => agent_selection.await.0?,
    };
    Ok(PreparedThreadRun {
        thread_id,
        content,
        settings,
        agent,
    })
}

async fn start_thread_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<NewThreadRun>,
) -> Response {
    let prepared = match prepare_thread_run(&state, &principal, &raw_id, &input).await {
        Ok(prepared) => prepared,
        Err(response) => return response,
    };
    let run_id = RunId::new();
    match prepared
        .agent
        .start_api_run(
            run_id,
            prepared.thread_id,
            prepared.content,
            prepared.settings.model,
        )
        .await
    {
        Ok(created) => {
            let runs: std::sync::Arc<dyn RunRepository> = state
                .run_repository
                .clone()
                .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
            match runs
                .scoped_to(&memory_owner_for_principal(&principal))
                .get_run(run_id)
                .await
            {
                Ok(Some(run)) => (
                    StatusCode::ACCEPTED,
                    Json(json!({
                        "run_id": run.id,
                        "thread_id": run.thread_id,
                        "assistant_id": input.assistant_id,
                        "status": run.state,
                        "metadata": {},
                        "kwargs": {},
                        "multitask_strategy": "reject",
                        "created_at": run.created_at.clone(),
                        "updated_at": run.ended_at.clone().unwrap_or_else(|| run.created_at.clone()),
                        "model": run.model,
                        "error": run.error,
                        "total_input_tokens": run.tokens_in,
                        "total_output_tokens": run.tokens_out,
                        "total_tokens": run.tokens_in.saturating_add(run.tokens_out),
                        "token_usage_by_model": Value::Null,
                        "created": created,
                        "events_url": format!("/api/runs/{run_id}/events/stream"),
                    })),
                )
                    .into_response(),
                Ok(None) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "admitted run was not persisted"),
                Err(error) => phoenix_error(error),
            }
        }
        Err(error) => phoenix_error(error),
    }
}

async fn wait_thread_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<NewThreadRun>,
) -> Response {
    let prepared = match prepare_thread_run(&state, &principal, &raw_id, &input).await {
        Ok(prepared) => prepared,
        Err(response) => return response,
    };
    let message = match prepared
        .agent
        .execute_turn(prepared.thread_id, &prepared.content)
        .await
    {
        Ok(message) => message,
        Err(error) => return phoenix_error(error),
    };
    let run_id = match message
        .run_id
        .as_deref()
        .and_then(|raw| RunId::from_str(raw).ok())
    {
        Some(run_id) => run_id,
        None => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "completed turn has no run identifier",
            )
        }
    };
    let runs: std::sync::Arc<dyn RunRepository> = state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    match runs
        .scoped_to(&memory_owner_for_principal(&principal))
        .get_run(run_id)
        .await
    {
        Ok(Some(run)) if run.thread_id == prepared.thread_id.to_string() => Json(json!({
            "run_id": run.id,
            "thread_id": run.thread_id,
            "assistant_id": input.assistant_id,
            "status": run.state,
            "metadata": {},
            "kwargs": {},
            "multitask_strategy": "reject",
            "created_at": run.created_at.clone(),
            "updated_at": run.ended_at.clone().unwrap_or_else(|| run.created_at.clone()),
            "model": run.model,
            "error": run.error,
            "total_input_tokens": run.tokens_in,
            "total_output_tokens": run.tokens_out,
            "total_tokens": run.tokens_in.saturating_add(run.tokens_out),
            "message": message_json(message),
        }))
        .into_response(),
        Ok(_) => api_error(StatusCode::NOT_FOUND, "run not found for this thread"),
        Err(error) => phoenix_error(error),
    }
}

fn extract_latest_user_input(input: Option<&Value>) -> Option<String> {
    let messages = input?.get("messages")?.as_array()?;
    let message = messages.iter().rev().find(|message| {
        matches!(
            message.get("role").and_then(Value::as_str),
            Some("user" | "human")
        )
    })?;
    let content = message.get("content")?;
    if let Some(text) = content.as_str() {
        let text = text.trim();
        return (!text.is_empty()).then(|| text.to_owned());
    }
    let parts = content.as_array()?;
    let text = parts
        .iter()
        .filter_map(|part| {
            part.get("text")
                .and_then(Value::as_str)
                .or_else(|| part.get("content").and_then(Value::as_str))
        })
        .collect::<Vec<_>>()
        .join("\n");
    (!text.trim().is_empty()).then_some(text)
}

async fn add_message(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(input): Json<NewMessage>,
) -> Response {
    let id = match ThreadId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    if input.content.trim().is_empty() || input.content.len() > 64 * 1024 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "content must be non-empty and at most 64 KiB",
        );
    }
    let queued = if let Some(repository) = state.conversation_repository.as_ref() {
        repository
            .scoped_to(&memory_owner_for_principal(&principal))
            .take_queued_messages(id)
            .await
    } else {
        state.store.take_queued_messages(id).await
    };
    let content = match queued {
        Ok(queued) if !queued.is_empty() => {
            let mut content = input.content.clone();
            for entry in queued {
                content.push_str("\n\n");
                content.push_str(&entry.content);
            }
            content
        }
        Ok(_) => input.content.clone(),
        Err(error) => return phoenix_error(error),
    };
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&memory_owner_for_principal(&principal));
    match agent.execute_turn(id, &content).await {
        Ok(row) => (StatusCode::CREATED, Json(message_json(row))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

/// Outer bound on how long the chat SSE stream tolerates silence while a
/// tool is running. Tool calls carry their own per-call deadlines (up to ten
/// minutes); this only keeps a wedged stream from staying open forever.
const CHAT_STREAM_TOOL_DEADLINE: std::time::Duration = std::time::Duration::from_secs(900);

/// Guarantees the chat SSE stream ends with exactly one terminal event
/// (`completed` or `error`) and then closes.
///
/// The agent normally reports its own terminal event, but two paths used to
/// leave the client hanging: a producer that ends without one (the channel
/// closes silently) and a stuck provider request that never returns. Silence
/// is bounded by the same `agent.request_timeout_seconds` the agent applies to
/// a model request; a running tool gets [`CHAT_STREAM_TOOL_DEADLINE`] instead so
/// a legitimately long tool is not killed. When the bound expires the error
/// event is emitted and `cancellation` is cancelled - that token is the
/// observer's token, never the durable run's, so a silent or disconnected
/// client cannot cancel admitted work. Re-attach through the run journal.
fn terminal_event_stream(
    mut events: tokio::sync::mpsc::Receiver<phoenix_agent::AgentStreamEvent>,
    cancellation: tokio_util::sync::CancellationToken,
    request_timeout: std::time::Duration,
    tool_timeout: std::time::Duration,
) -> impl futures_util::Stream<Item = phoenix_agent::AgentStreamEvent> {
    async_stream::stream! {
        let mut tool_running = false;
        loop {
            let silence = if tool_running { tool_timeout } else { request_timeout };
            let item = tokio::select! {
                item = events.recv() => item,
                _ = tokio::time::sleep(silence) => {
                    cancellation.cancel();
                    yield phoenix_agent::AgentStreamEvent::Error {
                        message: format!(
                            "the run stream timed out after {}s without events; the durable run continues and can be re-attached",
                            silence.as_secs()
                        ),
                        cancelled: false,
                    };
                    break;
                }
            };
            match item {
                Some(event) => {
                    let terminal = matches!(
                        &event,
                        phoenix_agent::AgentStreamEvent::Completed { .. }
                            | phoenix_agent::AgentStreamEvent::Error { .. }
                    );
                    tool_running = matches!(
                        &event,
                        phoenix_agent::AgentStreamEvent::ToolCallStarted { .. }
                    );
                    yield event;
                    if terminal {
                        break;
                    }
                }
                None => {
                    yield phoenix_agent::AgentStreamEvent::Error {
                        message: "the run stream ended without a terminal event".to_string(),
                        cancelled: false,
                    };
                    break;
                }
            }
        }
    }
}

/// Kind of the durable run-journal rows that carry the agent's live SSE
/// events. Each row's payload is one serialized
/// [`phoenix_agent::AgentStreamEvent`].
const CHAT_STREAM_EVENT_KIND: &str = "chat.stream";
/// Recovery poll cadence for the durable chat-stream subscription. In-process
/// journal commits notify observers immediately; this poll still finds events
/// after a notification is lost or the process restarts.
const CHAT_STREAM_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);
/// Once the run reaches a terminal state the journaler may still be flushing
/// its last events; allow this long before closing the observation stream.
const CHAT_STREAM_TERMINAL_GRACE: std::time::Duration = std::time::Duration::from_secs(5);
/// How long the terminal event is held back after the last journal progress.
/// Run-event sequence numbers come from a read-then-create transaction, so a
/// row committed late can carry a lower sequence than one already read; the
/// settle window gives those rows a chance to arrive before the stream closes.
const CHAT_STREAM_TERMINAL_SETTLE: std::time::Duration = std::time::Duration::from_millis(400);
/// How far behind the newest sequence the subscription re-reads. The window is
/// far larger than the number of concurrent run-event writers, so a row that
/// committed late with an already-seen sequence is re-read and de-duplicated
/// by record id instead of being skipped forever.
const CHAT_STREAM_CURSOR_LAG: i64 = 32;
/// Bounded retries for one journal append. The run-event sequence is assigned
/// in a transaction; a concurrent writer (the run loop itself, or an explicit
/// cancel) can make the commit conflict. A conflict must not silently drop an
/// event from the observation journal.
const CHAT_STREAM_APPEND_ATTEMPTS: u32 = 5;
/// Text deltas are coalesced into journal rows of at most this size (or one
/// flush interval) so a token-by-token provider stream does not turn into one
/// database write per token. Coalescing preserves order and text exactly.
const CHAT_STREAM_TEXT_BATCH_BYTES: usize = 4096;
const CHAT_STREAM_TEXT_FLUSH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(80);

static CHAT_STREAM_NOTIFIERS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, tokio::sync::watch::Sender<u64>>>,
> = std::sync::OnceLock::new();

fn begin_chat_stream_notifications(run_id: RunId) {
    let notifiers = CHAT_STREAM_NOTIFIERS
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut notifiers = notifiers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    notifiers
        .entry(run_id.to_string())
        .or_insert_with(|| tokio::sync::watch::channel(0).0);
}

fn chat_stream_subscribe(run_id: RunId) -> Option<tokio::sync::watch::Receiver<u64>> {
    let notifiers = CHAT_STREAM_NOTIFIERS.get()?;
    let notifiers = notifiers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    notifiers
        .get(&run_id.to_string())
        .map(|sender| sender.subscribe())
}

fn notify_chat_stream_observers(run_id: RunId) {
    let Some(notifiers) = CHAT_STREAM_NOTIFIERS.get() else {
        return;
    };
    let notifiers = notifiers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(notifier) = notifiers.get(&run_id.to_string()) {
        notifier.send_modify(|revision| *revision = revision.saturating_add(1));
    }
}

fn finish_chat_stream_notifications(run_id: RunId) {
    let Some(notifiers) = CHAT_STREAM_NOTIFIERS.get() else {
        return;
    };
    drop(
        notifiers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&run_id.to_string()),
    );
}

async fn wait_for_chat_stream_update(
    notifications: Option<&mut tokio::sync::watch::Receiver<u64>>,
) {
    let wait = tokio::time::sleep(CHAT_STREAM_POLL_INTERVAL);
    tokio::pin!(wait);
    if let Some(notifications) = notifications {
        tokio::select! {
            changed = notifications.changed() => {
                if changed.is_err() {
                    wait.await;
                }
            }
            _ = &mut wait => {}
        }
    } else {
        wait.await;
    }
}

fn run_repository_for(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn RunRepository> {
    state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(principal))
}

fn chat_stream_event_is_terminal(event: &phoenix_agent::AgentStreamEvent) -> bool {
    matches!(
        event,
        phoenix_agent::AgentStreamEvent::Completed { .. }
            | phoenix_agent::AgentStreamEvent::Error { .. }
    )
}

/// Append one agent stream event to the durable run journal. A failed write is
/// retried on the transient transaction conflicts of the shared run-event
/// sequence, then reported; it never stops the run, which stays authoritative.
async fn append_chat_stream_event(
    repository: &std::sync::Arc<dyn RunRepository>,
    run_id: RunId,
    event: &phoenix_agent::AgentStreamEvent,
) {
    let payload = match serde_json::to_string(event) {
        Ok(payload) => payload,
        Err(error) => {
            tracing::warn!(%error, %run_id, "an agent stream event could not be serialized");
            return;
        }
    };
    let event_type = match serde_json::to_value(event) {
        Ok(value) => value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned(),
        Err(error) => {
            tracing::warn!(%error, %run_id, "an agent stream event type could not be serialized");
            "unknown".to_owned()
        }
    };
    let row = phoenix_storage_surrealdb::EventRow {
        id: phoenix_core::EventId::new().to_string(),
        run_id: run_id.to_string(),
        seq: 0,
        kind: CHAT_STREAM_EVENT_KIND.to_string(),
        severity: phoenix_core::Severity::Info.as_str().to_string(),
        message: format!("Agent stream event: {event_type}"),
        payload,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let append_started = std::time::Instant::now();
    for attempt in 1..=CHAT_STREAM_APPEND_ATTEMPTS {
        match repository.append_event(&row).await {
            Ok(_) => {
                notify_chat_stream_observers(run_id);
                tracing::debug!(
                    %run_id,
                    event_type = %event_type,
                    append_attempt = attempt,
                    chat_stream_journal_append_ms = append_started.elapsed().as_millis() as u64,
                    "chat stream event committed to the durable journal"
                );
                return;
            }
            Err(error) if attempt < CHAT_STREAM_APPEND_ATTEMPTS => {
                tracing::debug!(
                    %error, %run_id, attempt,
                    "the run stream event append conflicted; retrying"
                );
                tokio::time::sleep(std::time::Duration::from_millis(20 * u64::from(attempt))).await;
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    %run_id,
                    event_type = %event_type,
                    append_attempt = attempt,
                    chat_stream_journal_append_ms = append_started.elapsed().as_millis() as u64,
                    "an agent stream event could not be journaled"
                );
                return;
            }
        }
    }
}

async fn flush_chat_stream_text(
    repository: &std::sync::Arc<dyn RunRepository>,
    run_id: RunId,
    pending: &mut String,
) {
    if pending.is_empty() {
        return;
    }
    let text = std::mem::take(pending);
    append_chat_stream_event(
        repository,
        run_id,
        &phoenix_agent::AgentStreamEvent::TextDelta {
            run_id: run_id.to_string(),
            text,
        },
    )
    .await;
}

struct ChatStreamNotificationGuard(RunId);

impl Drop for ChatStreamNotificationGuard {
    fn drop(&mut self) {
        finish_chat_stream_notifications(self.0);
    }
}

/// Drain the admitted run's live events into its durable journal. This task
/// owns the receiver for the whole run, independent of any HTTP connection:
/// a disconnected SSE client cannot close the channel and therefore cannot
/// cancel the turn. Cancellation is the explicit cancel operation only.
async fn journal_chat_stream(
    repository: std::sync::Arc<dyn RunRepository>,
    run_id: RunId,
    mut events: tokio::sync::mpsc::Receiver<phoenix_agent::AgentStreamEvent>,
) {
    let _notification_guard = ChatStreamNotificationGuard(run_id);
    let mut pending_text = String::new();
    let mut flush = tokio::time::interval(CHAT_STREAM_TEXT_FLUSH_INTERVAL);
    flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(phoenix_agent::AgentStreamEvent::TextDelta { text, .. }) => {
                    pending_text.push_str(&text);
                    if pending_text.len() >= CHAT_STREAM_TEXT_BATCH_BYTES {
                        flush_chat_stream_text(&repository, run_id, &mut pending_text).await;
                    }
                }
                Some(event) => {
                    flush_chat_stream_text(&repository, run_id, &mut pending_text).await;
                    append_chat_stream_event(&repository, run_id, &event).await;
                }
                None => {
                    flush_chat_stream_text(&repository, run_id, &mut pending_text).await;
                    return;
                }
            },
            _ = flush.tick(), if !pending_text.is_empty() => {
                flush_chat_stream_text(&repository, run_id, &mut pending_text).await;
            }
        }
    }
}

/// Resume cursor carried by the standard SSE `Last-Event-ID` header. The event
/// id is `<run_id>:<number of chat stream events already delivered>`; the
/// journal is append-only, so counting the same rows again is a stable replay
/// position. A present but malformed header is a client error, never a reason
/// to silently start a second run.
fn chat_stream_resume_cursor(headers: &HeaderMap) -> Result<Option<(RunId, usize)>, Response> {
    let Some(value) = headers.get("last-event-id") else {
        return Ok(None);
    };
    let Some(raw) = value.to_str().ok() else {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Last-Event-ID must be ASCII",
        ));
    };
    let parsed = raw
        .rsplit_once(':')
        .and_then(|(run, index)| Some((RunId::from_str(run).ok()?, index.parse::<usize>().ok()?)));
    match parsed {
        Some(cursor) => Ok(Some(cursor)),
        None => Err(api_error(
            StatusCode::BAD_REQUEST,
            "Last-Event-ID must be `<run_id>:<event index>`",
        )),
    }
}

/// Forward the run's journaled chat events to one observer, starting after
/// `skip` already-delivered events. Only reads: dropping the receiver (a
/// client disconnect) ends this task and leaves the run untouched.
async fn pump_journaled_chat_stream(
    repository: std::sync::Arc<dyn RunRepository>,
    run_id: RunId,
    skip: usize,
    sender: tokio::sync::mpsc::Sender<phoenix_agent::AgentStreamEvent>,
) {
    let mut notifications = chat_stream_subscribe(run_id);
    let observer_started_at = std::time::Instant::now();
    let mut high_water = 0i64;
    let mut delivered_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen = 0usize;
    let mut terminal: Option<phoenix_agent::AgentStreamEvent> = None;
    let mut last_progress = tokio::time::Instant::now();
    let mut first_text_observed = false;
    loop {
        let after = (high_water - CHAT_STREAM_CURSOR_LAG).max(0);
        let journal_read_started = std::time::Instant::now();
        let rows_result = repository.list_events_after(run_id, after, 256).await;
        let journal_read_ms = journal_read_started.elapsed().as_millis() as u64;
        let rows = match rows_result {
            Ok(rows) => rows,
            Err(error) => {
                let terminal = phoenix_agent::AgentStreamEvent::Error {
                    message: format!(
                        "the run event journal could not be read: {}",
                        error.public_message()
                    ),
                    cancelled: false,
                };
                if sender.send(terminal).await.is_err() {
                    tracing::debug!(%run_id, "the chat stream observer disconnected");
                }
                return;
            }
        };
        tracing::debug!(
            %run_id,
            journal_read_ms,
            journal_rows_read = rows.len(),
            "chat stream observer read the durable journal"
        );
        let mut progressed = false;
        for row in rows {
            if row.seq > high_water {
                high_water = row.seq;
                progressed = true;
            }
            if row.kind != CHAT_STREAM_EVENT_KIND || !delivered_ids.insert(row.id.clone()) {
                continue;
            }
            let Ok(event) = serde_json::from_str::<phoenix_agent::AgentStreamEvent>(&row.payload)
            else {
                tracing::warn!(
                    run_id = %run_id,
                    seq = row.seq,
                    "a journaled chat stream event was not decodable"
                );
                continue;
            };
            seen = seen.saturating_add(1);
            // The terminal event is re-delivered even when the resume cursor
            // already covers it: a resumed observation must still end with a
            // terminal frame instead of a synthesized "ended without a
            // terminal event" error.
            if chat_stream_event_is_terminal(&event) {
                terminal = Some(event);
                progressed = true;
                continue;
            }
            if seen <= skip {
                continue;
            }
            let first_text = !first_text_observed
                && matches!(&event, phoenix_agent::AgentStreamEvent::TextDelta { .. });
            if sender.send(event).await.is_err() {
                return;
            }
            if first_text {
                first_text_observed = true;
                tracing::debug!(
                    run_id = %run_id,
                    observer_to_first_text_ms = observer_started_at.elapsed().as_millis() as u64,
                    "first journaled text reached the active chat observer"
                );
            }
        }
        if progressed {
            last_progress = tokio::time::Instant::now();
        }
        if terminal.is_some() {
            if last_progress.elapsed() >= CHAT_STREAM_TERMINAL_SETTLE {
                if let Some(event) = terminal.take() {
                    if sender.send(event).await.is_err() {
                        return;
                    }
                }
                return;
            }
            wait_for_chat_stream_update(notifications.as_mut()).await;
            continue;
        }
        if !progressed {
            let run_terminal = match repository.get_run(run_id).await {
                Ok(Some(run)) => phoenix_core::RunState::parse(&run.state)
                    .is_some_and(|state| state.is_terminal()),
                Ok(None) => return,
                Err(_) => false,
            };
            if run_terminal && last_progress.elapsed() >= CHAT_STREAM_TERMINAL_GRACE {
                return;
            }
            wait_for_chat_stream_update(notifications.as_mut()).await;
        }
    }
}

/// Direct thread run over SSE.
///
/// The request is admitted exactly like `POST .../runs` (same run id, policy,
/// model and usage accounting), and the response observes that run through its
/// durable event journal. A client disconnect only ends the observation: the
/// run keeps executing and can be re-attached with `Last-Event-ID` (or through
/// `GET /api/runs/{run_id}/events/stream`). Cancellation is exclusively the
/// explicit cancel operation (`POST /api/runs/{run_id}/cancel`,
/// `POST /api/threads/{thread_id}/runs/{run_id}/cancel`, or
/// `POST /api/threads/{thread_id}/runs/{run_id}/stream?action=interrupt`).
async fn stream_message(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<NewThreadRun>,
) -> Response {
    let repository = run_repository_for(&state, &principal);
    let (run_id, skip) = match chat_stream_resume_cursor(&headers) {
        Ok(Some((run_id, skip))) => {
            if !state.auth.allows(
                &principal,
                phoenix_security::identity::Permission::new(
                    phoenix_security::identity::Resource::Runs,
                    phoenix_security::identity::Action::Read,
                ),
            ) {
                return api_error(StatusCode::FORBIDDEN, "run read permission is required");
            }
            let thread_id = match ThreadId::from_str(&raw_id) {
                Ok(id) => id,
                Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
            };
            match repository.get_run(run_id).await {
                Ok(Some(run)) if run.thread_id == thread_id.to_string() => {}
                Ok(_) => return api_error(StatusCode::NOT_FOUND, "run not found for this thread"),
                Err(error) => return phoenix_error(error),
            }
            (run_id, skip)
        }
        Ok(None) => {
            let prepared = match prepare_thread_run(&state, &principal, &raw_id, &input).await {
                Ok(prepared) => prepared,
                Err(response) => return response,
            };
            let run_id = RunId::new();
            match prepared
                .agent
                .start_api_run_with_events(
                    run_id,
                    prepared.thread_id,
                    prepared.content,
                    prepared.settings.model,
                )
                .await
            {
                Ok(Some(events)) => {
                    begin_chat_stream_notifications(run_id);
                    tokio::spawn(journal_chat_stream(repository.clone(), run_id, events));
                }
                Ok(None) => {
                    return api_error(
                        StatusCode::CONFLICT,
                        "run id was already admitted for this thread and input",
                    )
                }
                Err(error) => return phoenix_error(error),
            }
            (run_id, 0)
        }
        Err(response) => return response,
    };
    let request_timeout =
        std::time::Duration::from_secs(state.config.agent.request_timeout_seconds.max(1));
    chat_stream_observation(repository, run_id, skip, request_timeout)
}

/// Build the SSE observation of one admitted chat run.
///
/// `skip` is the number of chat-stream events an earlier connection already
/// delivered, so a reconnect resumes exactly after them. The event id is
/// `<run_id>:<delivered>` - the value [`chat_stream_resume_cursor`] parses - and
/// the payload is the serialized [`phoenix_agent::AgentStreamEvent`] the durable
/// journal holds, so a reconnecting client sees the same frames it would have
/// seen on the first connection.
fn chat_stream_observation(
    repository: std::sync::Arc<dyn RunRepository>,
    run_id: RunId,
    skip: usize,
    request_timeout: std::time::Duration,
) -> Response {
    let (sender, receiver) = tokio::sync::mpsc::channel(32);
    tokio::spawn(pump_journaled_chat_stream(repository, run_id, skip, sender));
    // The cancellation token handed to the terminal-event helper belongs to
    // this observation only. It is never the run's token, so neither a client
    // disconnect nor a silent-stream timeout can cancel admitted work.
    let mut delivered = skip;
    let body = terminal_event_stream(
        receiver,
        tokio_util::sync::CancellationToken::new(),
        request_timeout,
        CHAT_STREAM_TOOL_DEADLINE,
    )
    .map(move |event| {
        delivered = delivered.saturating_add(1);
        // The terminal frame is named as well as typed: a client that reads
        // the SSE grammar (not just the JSON payload) must be able to tell a
        // finished stream from a dropped connection. `end` closes a completed
        // run, `error` reports a failed one; every other frame stays unnamed.
        let terminal = match &event {
            phoenix_agent::AgentStreamEvent::Completed { .. } => Some("end"),
            phoenix_agent::AgentStreamEvent::Error { .. } => Some("error"),
            _ => None,
        };
        let mut frame = Event::default()
            // The id is exactly the Last-Event-ID value the reconnect
            // branch above parses: run identity plus replay position.
            .id(format!("{run_id}:{delivered}"));
        if let Some(terminal) = terminal {
            frame = frame.event(terminal);
        }
        Ok::<_, std::convert::Infallible>(frame.json_data(event).unwrap_or_else(|_| {
            Event::default()
                .event("error")
                .data("{\"type\":\"error\",\"message\":\"event serialization failed\"}")
        }))
    });
    let mut response = Sse::new(body)
        .keep_alive(KeepAlive::default())
        .into_response();
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache"),
    );
    response.headers_mut().insert(
        "x-accel-buffering",
        axum::http::HeaderValue::from_static("no"),
    );
    response
}

/// Whether the request accepts an SSE response.
///
/// The join route keeps its historical JSON summary for every other caller, so
/// this decides only which representation is served - never whether the run is
/// readable.
fn accepts_event_stream(headers: &HeaderMap) -> bool {
    headers
        .get(axum::http::header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(',').any(|entry| {
                entry
                    .split(';')
                    .next()
                    .is_some_and(|media| media.trim().eq_ignore_ascii_case("text/event-stream"))
            })
        })
}

/// Re-attach to an already admitted run: the reconnect endpoint of the chat
/// stream.
///
/// A dropped SSE connection ends only the observation, never the run, so the
/// client reconnects here with the last event id it saw. An `Accept:
/// text/event-stream` caller gets the same journal-backed SSE the original
/// `POST .../runs/stream` served, resumed after that id. Every other caller
/// keeps the pre-existing JSON run summary.
async fn join_thread_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_thread_id, raw_run_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let thread_id = match ThreadId::from_str(&raw_thread_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let run_id = match RunId::from_str(&raw_run_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    // Joining a run - its state, output or event journal - is a run read
    // whichever representation the caller accepts, so the policy check comes
    // before the lookup and before the JSON/SSE split.
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Runs,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return api_error(StatusCode::FORBIDDEN, "run read permission is required");
    }
    let repository = run_repository_for(&state, &principal);
    let run = match repository.get_run(run_id).await {
        Ok(Some(run)) if run.thread_id == thread_id.to_string() => run,
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "run not found for this thread"),
        Err(error) => return phoenix_error(error),
    };
    if !accepts_event_stream(&headers) {
        return Json(json!({
            "run_id": run.id,
            "thread_id": run.thread_id,
            "state": run.state,
            "output": run.output,
        }))
        .into_response();
    }
    let skip = match chat_stream_resume_cursor(&headers) {
        Ok(Some((cursor_run, skip))) if cursor_run == run_id => skip,
        Ok(Some(_)) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "Last-Event-ID does not identify the joined run",
            )
        }
        Ok(None) => 0,
        Err(response) => return response,
    };
    let request_timeout =
        std::time::Duration::from_secs(state.config.agent.request_timeout_seconds.max(1));
    chat_stream_observation(repository, run_id, skip, request_timeout)
}

fn thread_json(row: phoenix_storage_surrealdb::ThreadRow) -> Value {
    json!({"id":row.id,"title":row.title,"workspace":row.workspace,"created_at":row.created_at,"updated_at":row.updated_at})
}

// Moved to `phoenix-api-kernel`; kept here under the historical path.
pub(crate) use phoenix_api_kernel::messages_with_tool_receipts;

pub use phoenix_api_kernel::phoenix_error;

async fn require_memory_plugin(
    State(available): State<bool>,
    request: Request,
    next: Next,
) -> Response {
    if available {
        next.run(request).await
    } else {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the core memory plugin is not active in this server composition",
        )
    }
}

pub use phoenix_api_kernel::api_error;

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use axum::body::{to_bytes, Body};
    use http::Request;
    use phoenix_core::{FinishReason, ProviderKind};
    use phoenix_models::{
        build_router, ChatChunk, ChatProvider, ChatRequest, ChatResponse, ChatStream,
        ModelRegistry, UpstreamModel,
    };
    use std::path::PathBuf;
    use tempfile::tempdir;
    use tower::ServiceExt;

    /// A boot configuration with one resolvable model, so the boot snapshot
    /// and candidates derived from it pass whole-candidate validation: the
    /// adapter itself does not validate, but `ConfigCoordinator::apply` does.
    fn runtime_config_fixture() -> Config {
        use phoenix_config::{ModelConfig, ProviderConfig};

        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "local".into(),
            kind: ProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".into(),
            ..ProviderConfig::default()
        });
        config.models.push(ModelConfig {
            id: "local/llama".into(),
            provider: "local".into(),
            model: "llama".into(),
            display_name: "Llama".into(),
            ..ModelConfig::default()
        });
        config.default_model = Some("local/llama".into());
        config
    }

    /// The `Some(coordinator)` arm of [`runtime_config_state`]: the adapter
    /// follows the live coordinator, including reloads published after it was
    /// built.
    #[test]
    fn runtime_config_state_uses_the_coordinator_when_present() {
        use phoenix_config::runtime_config::{ConfigCoordinator, ReloadSource, RuntimeConfig};

        let config = runtime_config_fixture();
        let coordinator =
            std::sync::Arc::new(ConfigCoordinator::new(RuntimeConfig::from_boot(&config)));
        let extras = Extras {
            runtime_config: Some(std::sync::Arc::clone(&coordinator)),
            ..Extras::default()
        };
        let state = runtime_config_state(&extras, &config);

        let mut candidate = RuntimeConfig::from_boot(&config);
        candidate.workspace.toolsets.insert(
            "coordinator-toolset".to_string(),
            phoenix_config::ToolsetConfig::default(),
        );
        coordinator
            .apply(candidate, ReloadSource::AdminApi)
            .expect("the candidate is valid");

        assert_eq!(state.handle().version(), coordinator.version());
        assert!(
            state
                .view()
                .toolsets()
                .snapshot()
                .is_some_and(|toolsets| toolsets.contains_key("coordinator-toolset")),
            "a published reload is visible through the state"
        );
    }

    /// The `None` arm rebuilds the adapter from the boot configuration.
    #[test]
    fn runtime_config_state_rebuilds_from_boot_without_a_coordinator() {
        let mut config = runtime_config_fixture();
        config.server.port = 19445;

        let state = runtime_config_state(&Extras::default(), &config);

        assert_eq!(
            state.legacy_config().expect("boot view").server.port,
            19445,
            "the boot configuration is attached as the fallback"
        );
        assert_eq!(
            state.default_model().as_deref(),
            Some("local/llama"),
            "the boot snapshot is the only authority when no coordinator exists"
        );
        assert_eq!(
            state.handle().version(),
            0,
            "the boot snapshot was never swapped"
        );
    }

    #[tokio::test]
    async fn committed_stream_notifications_wake_current_and_late_observers(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let run_id = RunId::new();
        begin_chat_stream_notifications(run_id);
        let mut observer =
            chat_stream_subscribe(run_id).ok_or("stream notification channel was not created")?;
        notify_chat_stream_observers(run_id);
        observer.changed().await?;
        assert_eq!(*observer.borrow(), 1);

        let late_observer =
            chat_stream_subscribe(run_id).ok_or("stream notification channel was removed early")?;
        assert_eq!(*late_observer.borrow(), 1);
        finish_chat_stream_notifications(run_id);
        assert!(observer.changed().await.is_err());
        Ok(())
    }

    /// One span captured by [`SpanCapture`]: its name and stringified fields.
    #[derive(Clone, Debug)]
    struct CapturedSpanEvent {
        name: String,
        fields: BTreeMap<String, String>,
    }

    /// Visitor that stringifies every recorded field. `%`-formatted values
    /// arrive via `record_debug` (whose `Debug` impl forwards to `Display`),
    /// plain strings via `record_str`; both land unquoted.
    struct FieldCapture<'a>(&'a mut BTreeMap<String, String>);

    impl tracing::field::Visit for FieldCapture<'_> {
        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            self.0.insert(field.name().to_string(), value.to_string());
        }

        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0
                .insert(field.name().to_string(), format!("{value:?}"));
        }
    }

    #[derive(Default)]
    struct SpanCaptureInner {
        active: std::sync::Mutex<BTreeMap<u64, CapturedSpanEvent>>,
        finished: std::sync::Mutex<Vec<CapturedSpanEvent>>,
    }

    /// Minimal in-memory `tracing` subscriber: keeps every span's fields so
    /// tests can assert on log/span context without a subscriber dependency.
    /// Installed once as the global default (a test binary allows only one);
    /// spans from sibling tests are captured too and simply ignored.
    #[derive(Clone, Default)]
    struct SpanCapture {
        inner: std::sync::Arc<SpanCaptureInner>,
    }

    static NEXT_CAPTURED_SPAN_ID: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);

    impl SpanCapture {
        fn captured_events(&self) -> Vec<CapturedSpanEvent> {
            let mut events = self.inner.finished.lock().unwrap().clone();
            events.extend(self.inner.active.lock().unwrap().values().cloned());
            events
        }
    }

    impl tracing::Subscriber for SpanCapture {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() <= tracing::Level::INFO
        }

        fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            let raw = NEXT_CAPTURED_SPAN_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut fields = BTreeMap::new();
            span.record(&mut FieldCapture(&mut fields));
            self.inner.active.lock().unwrap().insert(
                raw,
                CapturedSpanEvent {
                    name: span.metadata().name().to_string(),
                    fields,
                },
            );
            tracing::span::Id::from_u64(raw)
        }

        fn record(&self, span: &tracing::span::Id, values: &tracing::span::Record<'_>) {
            if let Some(captured) = self.inner.active.lock().unwrap().get_mut(&span.into_u64()) {
                values.record(&mut FieldCapture(&mut captured.fields));
            }
        }

        fn record_follows_from(
            &self,
            _span: &tracing::span::Id,
            _follows_from: &tracing::span::Id,
        ) {
        }

        fn event(&self, _event: &tracing::Event<'_>) {}

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}

        fn try_close(&self, id: tracing::span::Id) -> bool {
            if let Some(captured) = self.inner.active.lock().unwrap().remove(&id.into_u64()) {
                self.inner.finished.lock().unwrap().push(captured);
            }
            true
        }
    }

    #[tokio::test]
    async fn an_error_response_carries_the_request_id_from_its_span() {
        let capture = SpanCapture::default();
        // Only the first install wins; this module installs no other
        // subscriber and this test runs once per binary.
        let _ = tracing::subscriber::set_global_default(capture.clone());
        // Sibling tests may have evaluated the `http.request` callsite
        // before this subscriber existed; force interest to re-evaluate.
        tracing::callsite::rebuild_interest_cache();

        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/does-not-exist")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let header = response
            .headers()
            .get("x-request-id")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(!header.is_empty());
        assert!(
            capture
                .captured_events()
                .iter()
                .any(|event| event.name == "http.request"
                    && event.fields.get("request_id") == Some(&header)),
            "a captured http.request span must carry the response header id {header}: {:?}",
            capture.captured_events()
        );

        // The JSON error envelope names the same id, and a usable inbound
        // id is reused instead of being reminted.
        let app = Router::new()
            .route(
                "/boom",
                get(|| async { api_error(StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
            )
            .layer(middleware::from_fn(correlation_middleware));
        let response = app
            .oneshot(
                Request::get("/boom")
                    .header("x-request-id", "req_inbound_123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.headers().get("x-request-id").unwrap(),
            "req_inbound_123"
        );
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let envelope: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(envelope["request_id"], "req_inbound_123");
        assert_eq!(envelope["detail"], "boom");
    }

    #[test]
    fn thread_run_content_normalizes_supported_shapes_and_limits() {
        let direct = NewThreadRun {
            assistant_id: None,
            content: Some("direct text".into()),
            input: None,
            model: None,
            context: None,
            config: None,
            reasoning_effort: None,
            autonomous: None,
            checkpoint: None,
            metadata: None,
        };
        assert_eq!(thread_run_content(&direct).unwrap(), "direct text");

        let alpha_shape = NewThreadRun {
            assistant_id: None,
            content: None,
            input: Some(json!({"messages":[{"role":"user","content":"latest text"}]})),
            model: None,
            context: None,
            config: None,
            reasoning_effort: None,
            autonomous: None,
            checkpoint: None,
            metadata: None,
        };
        assert_eq!(thread_run_content(&alpha_shape).unwrap(), "latest text");

        let empty = NewThreadRun {
            assistant_id: None,
            content: None,
            input: Some(json!({"messages":[]})),
            model: None,
            context: None,
            config: None,
            reasoning_effort: None,
            autonomous: None,
            checkpoint: None,
            metadata: None,
        };
        assert!(thread_run_content(&empty).is_err());

        let too_large = NewThreadRun {
            assistant_id: None,
            content: Some("x".repeat(64 * 1024 + 1)),
            input: None,
            model: None,
            context: None,
            config: None,
            reasoning_effort: None,
            autonomous: None,
            checkpoint: None,
            metadata: None,
        };
        assert!(thread_run_content(&too_large).is_err());
    }

    #[tokio::test]
    async fn the_router_is_built_without_a_route_collision() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let _app = router(store, config, models, tools);
    }

    #[tokio::test]
    async fn auth_probes_answer_without_a_credential() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.server.api_token = Some(phoenix_security::Secret::new("phoenix-test-token-123456"));
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        for path in ["/api/live", "/api/ready"] {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::OK,
                "{path} answers without a credential"
            );
        }

        // Health is a probe too: it must stay reachable without a credential
        // even when a token is configured, while data routes stay guarded.
        let health = app
            .clone()
            .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_ne!(health.status(), StatusCode::UNAUTHORIZED);

        let vitals = app
            .clone()
            .oneshot(Request::get("/api/vitals").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(vitals.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn auth_off_without_a_token_keeps_the_local_operator_principal() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        assert!(config.server.api_token.is_none());
        assert!(!config.auth.enabled);
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        // A model detail requires models:read, which the operator principal
        // holds; anonymous would answer 403 instead of reaching the handler.
        let response = app
            .oneshot(
                Request::get("/api/models/not-configured")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "with no token configured the loopback caller is still the local operator"
        );
    }

    #[tokio::test]
    async fn the_command_catalog_lists_every_family_and_dispatches_the_new_ones() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.commands.enabled = true;
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .clone()
            .oneshot(Request::get("/api/commands").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        let catalog: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let commands = catalog["commands"].as_array().unwrap();
        let find = |name: &str| {
            commands
                .iter()
                .find(|command| command["name"] == json!(name))
                .unwrap_or_else(|| panic!("command /{name} missing from the catalog"))
        };
        for name in [
            "loop:start",
            "loop:status",
            "loop:pause",
            "loop:resume",
            "goal:pause",
            "goal:resume",
            "goal:cancel",
            "goal:list",
            "schedule:list",
            "schedule:pause",
            "schedule:resume",
            "schedule:remove",
            "schedule:runs",
            "memory:remember",
            "memory:forget",
            "memory:search",
            "session:list",
            "session:new",
            "swarm",
            "research",
            "code",
            "verify",
            "browser",
            "mcp",
        ] {
            let command = find(name);
            assert_eq!(
                command["has_handler"], true,
                "/{name} must report a native handler"
            );
            assert_eq!(
                command["executable"], true,
                "/{name} must be executable with the catalog enabled"
            );
        }

        let execute = |app: axum::Router, line: serde_json::Value| async move {
            app.oneshot(
                Request::post("/api/commands/execute")
                    .header(http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(line.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
        };

        let response = execute(
            app.clone(),
            json!({
                "command": "/loop start ship the port",
                "context": {"thread_id": "01900000-0000-7000-8000-000000000000"},
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let outcome: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(outcome["command"], "/loop start");
        assert_eq!(
            outcome["data"]["created_goal_record"], false,
            "the fixture has no goal repository, so the handler must refuse honestly"
        );

        let response = execute(app.clone(), json!({"command": "/loop"})).await;
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let outcome: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(outcome["command"], "/loop status");

        let response = execute(app.clone(), json!({"command": "/schedule list"})).await;
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let outcome: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(outcome["command"], "/schedule list");

        let response = execute(
            app,
            json!({"command": "/schedule */15 * * * * list the queue"}),
        )
        .await;
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let outcome: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(outcome["command"], "/schedule");
    }

    #[tokio::test]
    async fn auth_bearer_token_protects_api_and_rejects_invalid_credentials() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.server.api_token = Some(phoenix_security::Secret::new("phoenix-test-token-123456"));
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let web = app
            .clone()
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(web.status(), StatusCode::OK);

        let missing = app
            .clone()
            .oneshot(Request::get("/api/vitals").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            missing.headers().get(header::WWW_AUTHENTICATE).unwrap(),
            "Bearer"
        );
        let body = to_bytes(missing.into_body(), 4096).await.unwrap();
        let envelope: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(envelope["detail"], "valid bearer token required");
        assert!(
            !String::from_utf8_lossy(&body).contains("phoenix-test-token-123456"),
            "a rejection must never echo the configured token"
        );

        let wrong = app
            .clone()
            .oneshot(
                Request::get("/api/vitals")
                    .header(header::AUTHORIZATION, "Bearer wrong-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

        let valid = app
            .oneshot(
                Request::get("/api/vitals")
                    .header(header::AUTHORIZATION, "Bearer phoenix-test-token-123456")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(valid.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn scheduled_job_http_routes_isolate_authenticated_owners_on_both_surfaces() {
        use phoenix_storage_surrealdb::{
            ScheduledJobRepository, SurrealEngine, SurrealIdentityRepository,
            SurrealScheduledJobRepository,
        };

        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = std::sync::Arc::new(SurrealScheduledJobRepository::new(engine.clone()));
        let identity_repository = std::sync::Arc::new(SurrealIdentityRepository::new(engine));
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.allow_registration = true;
        let auth = AuthService::with_repository(&config, identity_repository.clone()).unwrap();
        let owner_a_id = auth
            .initialize("owner-a@example.test", "correct horse battery", None)
            .await
            .unwrap();
        let owner_b_id = auth
            .register("owner-b@example.test", "correct horse battery", None)
            .await
            .unwrap();
        let (owner_a_token, _) = auth
            .login("owner-a@example.test", "correct horse battery")
            .await
            .unwrap();
        let (owner_b_token, _) = auth
            .login("owner-b@example.test", "correct horse battery")
            .await
            .unwrap();

        let create = |id: &str, name: &str| phoenix_storage_surrealdb::scheduled::NewScheduledJob {
            id: id.to_owned(),
            name: name.to_owned(),
            prompt: format!("run {name}"),
            schedule: "every 3600 seconds".into(),
            schedule_kind: "every".into(),
            schedule_interval_seconds: Some(3600),
            schedule_instant: None,
            schedule_cron: None,
            next_run_at: chrono::Utc::now().to_rfc3339(),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
            owner_id: None,
        };
        repository
            .scoped_to(&owner_a_id.to_string())
            .create_scheduled_job(&create("http-owner-a", "owner a task"))
            .await
            .unwrap();
        repository
            .scoped_to(&owner_b_id.to_string())
            .create_scheduled_job(&create("http-owner-b", "owner b task"))
            .await
            .unwrap();
        let occurrence_time = chrono::Utc::now();
        let occurrence = repository
            .scoped_to(&owner_a_id.to_string())
            .claim_due_occurrence(
                "http-owner-a",
                &occurrence_time.to_rfc3339(),
                Some(&(occurrence_time + chrono::Duration::hours(1)).to_rfc3339()),
            )
            .await
            .unwrap()
            .expect("the test occurrence is claimed");
        repository
            .scoped_to(&owner_a_id.to_string())
            .finish_scheduled_run(
                "http-owner-a",
                &occurrence.instant,
                "succeeded",
                Some("run-test"),
                Some("verified result"),
            )
            .await
            .unwrap();
        let extras = Extras {
            scheduled_job_repository: Some(repository.clone()),
            identity_repository: Some(identity_repository),
            ..Default::default()
        };
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router_with_extras(store, config, models, tools, Vec::new(), extras);

        for (token, visible, hidden) in [
            (&owner_a_token, "owner a task", "owner b task"),
            (&owner_b_token, "owner b task", "owner a task"),
        ] {
            for path in ["/api/scheduled-jobs", "/api/scheduled-tasks"] {
                let response = app
                    .clone()
                    .oneshot(
                        Request::get(path)
                            .header(header::AUTHORIZATION, format!("Bearer {token}"))
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK, "{path}");
                let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
                let body = String::from_utf8(body.to_vec()).unwrap();
                assert!(body.contains(visible), "{path}: {body}");
                assert!(
                    !body.contains(hidden),
                    "{path} leaked another owner: {body}"
                );
            }
        }

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/scheduled-jobs/http-owner-a/runs")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("run-test"), "{body}");
        assert!(body.contains("verified result"), "{body}");

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/scheduled-tasks")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"title":"UI shaped schedule","prompt":"return acceptance marker","schedule_type":"interval","schedule_spec":{"every_seconds":60},"timezone":"UTC"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let created_job_id = body["id"]
            .as_str()
            .or_else(|| body["data"]["id"].as_str())
            .expect("created scheduled job id")
            .to_owned();
        let created_job = repository
            .scoped_to(&owner_a_id.to_string())
            .get_scheduled_job(&created_job_id)
            .await
            .unwrap()
            .expect("frontend schedule persisted");
        assert_eq!(created_job.schedule_kind, "every");
        assert_eq!(created_job.schedule_interval_seconds, Some(60));

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/scheduled-tasks/{created_job_id}/trigger"))
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["queued"], true);
        assert!(
            repository
                .scoped_to(&owner_a_id.to_string())
                .list_scheduled_runs(&created_job_id, 10)
                .await
                .unwrap()
                .is_empty(),
            "the API queues work instead of forging a running row"
        );

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/scheduled-tasks/{created_job_id}/trigger"))
                    .header(header::AUTHORIZATION, format!("Bearer {owner_b_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        assert!(
            !repository
                .scoped_to(&owner_b_id.to_string())
                .queue_scheduled_job_now(&created_job_id, &chrono::Utc::now().to_rfc3339())
                .await
                .unwrap(),
            "owner B cannot queue owner A's job"
        );

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/scheduled-tasks")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"title":"Cron shaped schedule","prompt":"run daily digest","schedule_type":"cron","schedule_spec":{"cron":"0 9 * * *"},"timezone":"UTC"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let cron_job_id = body["id"]
            .as_str()
            .or_else(|| body["data"]["id"].as_str())
            .expect("created cron scheduled job id")
            .to_owned();
        let cron_job = repository
            .scoped_to(&owner_a_id.to_string())
            .get_scheduled_job(&cron_job_id)
            .await
            .unwrap()
            .expect("cron schedule persisted");
        assert_eq!(cron_job.schedule_kind, "cron");
        assert!(
            cron_job.schedule_cron.is_some(),
            "cron fields must be persisted for worker execution"
        );

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/scheduled-tasks/preview-cron")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"expression":"0 9 * * *","timezone":"UTC","count":5}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["upcoming"].as_array().map(Vec::len), Some(5));

        // A non-UTC editor timezone is refused instead of silently dropped.
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/scheduled-tasks")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"title":"Berlin task","prompt":"p","schedule_type":"cron","schedule_spec":{"cron":"0 9 * * *"},"timezone":"Europe/Berlin"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        // Contradictory schedule components and assistant bindings are
        // refused, not silently ignored.
        for body in [
            r#"{"title":"contradiction","prompt":"p","schedule":"every 60 seconds","schedule_cron":"0 9 * * *"}"#,
            r#"{"title":"assistant","prompt":"p","schedule":"every 60 seconds","assistant_id":"bot-1"}"#,
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::post("/api/scheduled-tasks")
                        .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
        }

        // Unknown and deleted parents 404 on their subresources.
        for suffix in ["runs", "deliveries", "incidents"] {
            let response = app
                .clone()
                .oneshot(
                    Request::get(format!("/api/scheduled-tasks/no-such-job/{suffix}"))
                        .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{suffix}");
        }

        // The parallel /scheduled-jobs surface validates its body and answers
        // real error statuses instead of a 200 error envelope.
        for body in [
            r#"{}"#,
            r#"{"prompt":"p"}"#,
            r#"{"prompt":"p","schedule":"whenever"}"#,
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::post("/api/scheduled-jobs")
                        .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
        }
        let response = app
            .clone()
            .oneshot(
                Request::get("/api/scheduled-jobs/no-such-job/runs")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        // A PATCH keeps the lifecycle state instead of recreating the job as
        // active, re-validates the schedule and re-derives next_run_at.
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/scheduled-tasks/{created_job_id}/pause"))
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let before = repository
            .scoped_to(&owner_a_id.to_string())
            .get_scheduled_job(&created_job_id)
            .await
            .unwrap()
            .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::patch(format!("/api/scheduled-tasks/{created_job_id}"))
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"schedule":"0 4 * * 0","model":null}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let after = repository
            .scoped_to(&owner_a_id.to_string())
            .get_scheduled_job(&created_job_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            after.state,
            phoenix_storage_surrealdb::scheduled::JobState::Paused,
            "a schedule edit preserves the lifecycle state"
        );
        assert_eq!(after.schedule_kind, "cron");
        assert!(after.schedule_cron.is_some());
        assert_ne!(after.next_run_at, before.next_run_at);
        assert_eq!(after.last_status, before.last_status);

        let response = app
            .clone()
            .oneshot(
                Request::patch(format!("/api/scheduled-tasks/{created_job_id}"))
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"schedule":"whenever"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        // A finished job keeps its terminal state; only resume re-arms it.
        repository
            .scoped_to(&owner_a_id.to_string())
            .create_scheduled_job(&create("http-finished", "finished task"))
            .await
            .unwrap();
        repository
            .scoped_to(&owner_a_id.to_string())
            .claim_due_occurrence("http-finished", &chrono::Utc::now().to_rfc3339(), None)
            .await
            .unwrap()
            .expect("the finished task is claimed");
        let response = app
            .clone()
            .oneshot(
                Request::patch("/api/scheduled-tasks/http-finished")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"state":"active"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let response = app
            .clone()
            .oneshot(
                Request::patch("/api/scheduled-tasks/http-finished")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"name":"renamed finished"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let finished = repository
            .scoped_to(&owner_a_id.to_string())
            .get_scheduled_job("http-finished")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            finished.state,
            phoenix_storage_surrealdb::scheduled::JobState::Completed
        );
        assert_eq!(finished.name, "renamed finished");
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/scheduled-tasks/http-finished/resume")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            repository
                .scoped_to(&owner_a_id.to_string())
                .get_scheduled_job("http-finished")
                .await
                .unwrap()
                .unwrap()
                .state,
            phoenix_storage_surrealdb::scheduled::JobState::Active,
            "resume re-arms a recurring finished job"
        );

        // A failed one-shot is retryable through resume; a successful one is not.
        let mut failed_once = create("http-failed-once", "failed once");
        failed_once.schedule = "2026-01-01T00:00:00Z".into();
        failed_once.schedule_kind = "once".into();
        failed_once.schedule_instant = Some("2026-01-01T00:00:00Z".into());
        failed_once.next_run_at = "2026-01-01T00:00:00Z".into();
        repository
            .scoped_to(&owner_a_id.to_string())
            .create_scheduled_job(&failed_once)
            .await
            .unwrap();
        let failed_occurrence = repository
            .scoped_to(&owner_a_id.to_string())
            .claim_due_occurrence("http-failed-once", &chrono::Utc::now().to_rfc3339(), None)
            .await
            .unwrap()
            .expect("the one-shot is claimed");
        repository
            .scoped_to(&owner_a_id.to_string())
            .finish_scheduled_run(
                "http-failed-once",
                &failed_occurrence.instant,
                "failed",
                None,
                Some("boom"),
            )
            .await
            .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/scheduled-tasks/http-failed-once/resume")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_a_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            repository
                .scoped_to(&owner_a_id.to_string())
                .get_scheduled_job("http-failed-once")
                .await
                .unwrap()
                .unwrap()
                .state,
            phoenix_storage_surrealdb::scheduled::JobState::Active,
            "resume retries a failed one-shot"
        );

        let response = app
            .oneshot(
                Request::get("/api/scheduled-jobs/http-owner-a/runs")
                    .header(header::AUTHORIZATION, format!("Bearer {owner_b_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "another owner's job is not visible, so its subresource is not found"
        );
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(!body.contains("run-test"), "run history leaked: {body}");
    }

    #[tokio::test]
    async fn approval_api_lists_redacted_requests_and_records_operator_decisions() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread = ThreadId::new();
        let run = RunId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store.create_run(run, thread, "approval API").await.unwrap();
        store
            .transition_run_state(run, phoenix_core::RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run, phoenix_core::RunState::Running)
            .await
            .unwrap();
        let approval_id = ApprovalId::new();
        let expiry = (chrono::Utc::now() + chrono::Duration::minutes(5)).to_rfc3339();
        store
            .create_tool_approval(phoenix_storage_surrealdb::store::ToolApprovalSpec {
                id: approval_id,
                run_id: run,
                thread_id: thread,
                call_id: "api-call",
                tool: "private_tool",
                args_json: r#"{"token":"do-not-return"}"#,
                argument_digest: &"c".repeat(64),
                risk: "privileged",
                reason: "requires review",
                expires_at: &expiry,
                checkpoint_json: r#"{"input_tokens":0,"output_tokens":0,"cost_micros":0,"steps":0,"tool_calls":0,"elapsed_ms":0}"#,
            })
            .await
            .unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let listed = app
            .clone()
            .oneshot(Request::get("/api/approvals").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(listed.status(), StatusCode::OK);
        let body = to_bytes(listed.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["data"][0]["id"], approval_id.to_string());
        assert!(body.to_string().contains("argument_digest"));
        assert!(!body.to_string().contains("do-not-return"));
        assert!(!body.to_string().contains("args_json"));

        let decided = app
            .clone()
            .oneshot(
                Request::post(format!("/api/approvals/{approval_id}/decision"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"allow":false,"note":"reviewed"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(decided.status(), StatusCode::OK);
        let body = to_bytes(decided.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["state"], "denied");
        assert_eq!(body["actor"], "local-operator");
        let saved = store.get_approval(approval_id).await.unwrap().unwrap();
        assert!(saved.args_json.is_none());
        assert_eq!(
            store.get_run(run).await.unwrap().unwrap().state,
            phoenix_core::RunState::Ready.as_str()
        );

        store
            .transition_run_state(run, phoenix_core::RunState::Running)
            .await
            .unwrap();
        let scoped_id = ApprovalId::new();
        store
            .create_tool_approval(phoenix_storage_surrealdb::store::ToolApprovalSpec {
                id: scoped_id,
                run_id: run,
                thread_id: thread,
                call_id: "api-call-2",
                tool: "private_tool",
                args_json: r#"{"token":"do-not-return"}"#,
                argument_digest: &"d".repeat(64),
                risk: "privileged",
                reason: "requires review",
                expires_at: &expiry,
                checkpoint_json: r#"{"input_tokens":0,"output_tokens":0,"cost_micros":0,"steps":0,"tool_calls":0,"elapsed_ms":0}"#,
            })
            .await
            .unwrap();
        let app_clone = app.clone();
        let rejected = app
            .oneshot(
                Request::post(format!("/api/approvals/{scoped_id}/decision"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"allow":true,"scope":"forever"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        let scoped = app_clone
            .oneshot(
                Request::post(format!("/api/approvals/{scoped_id}/decision"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"allow":true,"scope":"session"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(scoped.status(), StatusCode::OK);
        let body = to_bytes(scoped.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["state"], "approved");
        assert_eq!(body["decision_scope"], "session");
    }

    #[tokio::test]
    async fn specialist_catalog_and_task_role_use_allowlisted_focus_profiles() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Delegation test".into(),
                description: None,
                state: "active".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let catalog = app
            .clone()
            .oneshot(Request::get("/api/agents").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(catalog.status(), StatusCode::OK);
        let catalog: Value =
            serde_json::from_slice(&to_bytes(catalog.into_body(), 16 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(catalog["data"].as_array().unwrap().len(), 7);
        assert_eq!(catalog["data"][4]["id"], "coder");
        assert_eq!(catalog["data"][4]["execution_enabled"], false);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"title":"Review interfaces","role":"reviewer"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let task: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(task["role"], "reviewer");

        let response = app
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Unsafe role","role":"admin"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn swarm_plan_route_persists_bounded_role_tasks_and_dependencies() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Ship API".into(),
                description: None,
                state: "draft".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);
        let response = app.clone().oneshot(Request::post(format!("/api/goals/{goal_id}/plan"))
            .header("content-type", "application/json")
            .body(Body::from(r#"{"summary":"Build and review","tasks":[{"key":"build","title":"Build API","role":"coder","depends_on":[]},{"key":"review","title":"Review API","role":"reviewer","depends_on":["build"]}],"routes":[{"from":"build","to":"review","when":{"kind":"contains","value":"ready for review"}}]}"#)).unwrap()).await.unwrap();
        let status = response.status();
        let response_bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&response_bytes)
        );
        let body: Value = serde_json::from_slice(&response_bytes).unwrap();
        assert_eq!(body["tasks"].as_array().unwrap().len(), 2);
        assert_eq!(body["tasks"][0]["role"], "coder");
        assert_eq!(body["tasks"][1]["state"], "waiting_dependency");
        assert_eq!(body["requires_operator_activation"], true);
        let persisted_plan = store
            .get_goal(goal_id)
            .await
            .unwrap()
            .unwrap()
            .plan
            .unwrap();
        assert!(persisted_plan.contains("ready for review"));

        let incomplete_routes = app.clone().oneshot(Request::post(format!("/api/goals/{goal_id}/plan"))
            .header("content-type", "application/json")
            .body(Body::from(r#"{"summary":"invalid routes","tasks":[{"key":"a","title":"A","depends_on":[]},{"key":"b","title":"B","depends_on":["a"]}],"routes":[]}"#)).unwrap()).await.unwrap();
        assert_eq!(incomplete_routes.status(), StatusCode::BAD_REQUEST);

        let cycle = app.oneshot(Request::post(format!("/api/goals/{goal_id}/plan"))
            .header("content-type", "application/json")
            .body(Body::from(r#"{"summary":"invalid","tasks":[{"key":"a","title":"A","depends_on":["b"]},{"key":"b","title":"B","depends_on":["a"]}]}"#)).unwrap()).await.unwrap();
        assert_eq!(cycle.status(), StatusCode::BAD_REQUEST);
        assert_eq!(store.list_tasks_by_goal(goal_id).await.unwrap().len(), 2);
    }

    /// DUP-29 pin: the goal-plan handlers have exactly one definition, in
    /// `phoenix-api-kernel`. `same_item` fails to compile if a local copy is
    /// ever reintroduced (distinct fn items never unify), and the source pin
    /// catches a same-named shadow even before type checking.
    #[test]
    fn goal_plan_handlers_have_one_definition_in_the_kernel() {
        fn same_item<T>(_: T, _: T) {}
        same_item(generate_goal_plan, phoenix_api_kernel::generate_goal_plan);
        same_item(apply_goal_plan, phoenix_api_kernel::apply_goal_plan);
        let source = include_str!("lib.rs");
        // Assemble the needles so this pin's own source text cannot match
        // itself while a real local definition still would.
        for handler in ["generate", "apply"] {
            let needle = format!("async fn {handler}_goal_plan");
            assert!(
                !source.contains(&needle),
                "local `{needle}` definition reintroduced"
            );
        }
    }

    #[tokio::test]
    async fn flow_plan_compiles_and_persists_through_existing_goal_plan_gates() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Research and summarize".into(),
                description: None,
                state: "draft".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/plan/flow"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"summary":"Research, then write","flow":"research, fact_check -> draft","tasks":{"research":{"title":"Research topic","role":"researcher"},"fact_check":{"title":"Check facts","role":"reviewer"},"draft":{"title":"Write summary","role":"coder"}}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["tasks"].as_array().unwrap().len(), 3);
        assert_eq!(body["requires_operator_activation"], true);
        assert_eq!(body["workflow"]["node_count"], 3);
        assert_eq!(body["workflow"]["edge_count"], 2);
        assert_eq!(body["workflow"]["roots"].as_array().unwrap().len(), 2);
        assert_eq!(body["workflow"]["terminals"], json!(["draft"]));
        assert_eq!(body["workflow"]["paths"].as_array().unwrap().len(), 2);
        assert!(body["workflow"]["dot"]
            .as_str()
            .unwrap()
            .contains("fact_check"));
        assert_eq!(store.list_tasks_by_goal(goal_id).await.unwrap().len(), 3);

        let persisted_analysis = app
            .clone()
            .oneshot(
                Request::get(format!("/api/goals/{goal_id}/plan/analysis"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(persisted_analysis.status(), StatusCode::OK);
        let persisted_analysis: Value = serde_json::from_slice(
            &to_bytes(persisted_analysis.into_body(), 32 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(persisted_analysis["workflow"]["node_count"], 3);
        assert_eq!(persisted_analysis["workflow"]["edge_count"], 2);
        assert_eq!(
            persisted_analysis["workflow"]["roots"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            persisted_analysis["workflow"]["terminals"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let invalid = app
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/plan/flow"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"summary":"Invalid","flow":"research -> missing","tasks":{"research":{"title":"Research"}}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    }

    struct ApiPlanProvider;
    #[async_trait]
    impl ChatProvider for ApiPlanProvider {
        fn id(&self) -> &str {
            "api-plan"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            if !request.tools.is_empty() {
                return Err(PhoenixError::Internal(
                    "plan generator received tools".into(),
                ));
            }
            Ok(ChatResponse {
                content: r#"{"summary":"Split into implementation and review","tasks":[{"key":"build","title":"Build the feature","description":"Implement the requested work","role":"coder","depends_on":[],"acceptance":"Report changes and checks"},{"key":"review","title":"Review the feature","description":"Inspect the implementation","role":"reviewer","depends_on":["build"],"acceptance":"Report findings"}]}"#.into(),
                tool_calls: Vec::new(), reasoning_content: None,
                finish_reason: FinishReason::Stop, usage: Default::default(),
                model: "test-model".into(), latency_ms: 0, raw_finish: None,
            })
        }
        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            let plan = r#"{"summary":"Split into implementation and review","tasks":[{"key":"build","title":"Build the feature","description":"Implement the requested work","role":"coder","depends_on":[],"acceptance":"Report changes and checks"},{"key":"review","title":"Review the feature","description":"Inspect the implementation","role":"reviewer","depends_on":["build"],"acceptance":"Report findings"}]}"#;
            Ok(Box::pin(futures_util::stream::iter(vec![Ok(ChatChunk {
                delta_text: plan.into(),
                finish_reason: Some(FinishReason::Stop),
                ..Default::default()
            })])))
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn generated_swarm_plan_uses_model_and_persists_only_validated_dag() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Add a tested feature".into(),
                description: Some("Create a useful feature".into()),
                state: "draft".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let config = Config {
            default_model: Some("api-plan-model".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-plan".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: vec![phoenix_config::ModelConfig {
                id: "api-plan-model".into(),
                provider: "api-plan".into(),
                model: "test-model".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(ApiPlanProvider)],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);
        let response = app
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/plan/generate"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let response_bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&response_bytes)
        );
        let body: Value = serde_json::from_slice(&response_bytes).unwrap();
        assert_eq!(body["tasks"].as_array().unwrap().len(), 2);
        assert_eq!(body["tasks"][1]["state"], "waiting_dependency");
        assert_eq!(store.list_tasks_by_goal(goal_id).await.unwrap().len(), 2);
        let persisted_plan = store
            .get_goal(goal_id)
            .await
            .unwrap()
            .unwrap()
            .plan
            .unwrap();
        let persisted_plan: Value = serde_json::from_str(&persisted_plan).unwrap();
        assert_eq!(persisted_plan["version"], 1);
        assert_eq!(
            store.get_goal(goal_id).await.unwrap().unwrap().state,
            "draft"
        );
    }

    struct ApiStreamingProvider;
    #[async_trait]
    impl ChatProvider for ApiStreamingProvider {
        fn id(&self) -> &str {
            "api-stream"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, _request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            Err(PhoenixError::Internal("expected streaming call".into()))
        }
        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            let chunks = vec![
                ChatChunk {
                    delta_text: "SSE ".into(),
                    ..Default::default()
                },
                ChatChunk {
                    delta_text: "works".into(),
                    finish_reason: Some(FinishReason::Stop),
                    ..Default::default()
                },
            ];
            Ok(Box::pin(futures_util::stream::iter(
                chunks.into_iter().map(Ok),
            )))
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn sse_endpoint_emits_provider_deltas_and_persists_final_turn() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let config = Config {
            default_model: Some("api-default-model".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-stream".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: ["api-default-model", "api-stream-model"]
                .into_iter()
                .map(|model_id| phoenix_config::ModelConfig {
                    id: model_id.into(),
                    provider: "api-stream".into(),
                    model: model_id.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(ApiStreamingProvider)],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let unknown_assistant = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"content":"do not use the base agent","assistant_id":"missing-bot"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unknown_assistant.status(), StatusCode::NOT_FOUND);

        let response = app
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"content":"hello","assistant_id":"lead_agent","model":"api-stream-model"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/event-stream"));
        assert_eq!(response.headers().get("cache-control").unwrap(), "no-cache");
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("\"type\":\"started\""));
        assert!(body.contains("\"type\":\"text_delta\""));
        assert!(body.contains("SSE "));
        assert!(body.contains("works"));
        assert!(body.contains("\"type\":\"completed\""));
        let messages = store.list_messages(thread_id, 10).await.unwrap();
        assert_eq!(messages.last().unwrap().role, "assistant");
        assert!(messages.last().unwrap().parts.contains("SSE works"));
        let runs = store.list_runs_for_thread(thread_id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].model.as_deref(), Some("api-stream-model"));
    }

    fn sse_json_events(body: &str) -> Vec<Value> {
        body.lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .filter_map(|data| serde_json::from_str(data).ok())
            .collect()
    }

    /// A Store on one isolated database of the external test service. New
    /// integration tests open the real service through the isolated wrapper
    /// rather than a legacy file path.
    async fn isolated_store() -> Store {
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .expect("open an isolated external SurrealDB database");
        // A normal boot applies pure DDL only and defers the reviewed data
        // groups to the explicit release step (`phoenix db migrate`). The
        // historical thread DDL shares one of those groups, so a fresh test
        // database runs the same explicit step instead of hand-writing schema.
        repositories
            .engine
            .apply_pending_data_backfills()
            .await
            .expect("finish the isolated test schema");
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
    }

    /// The same answer and the same reported usage on both the buffered and
    /// the streamed transport, so the SSE and wait paths are comparable.
    struct UsageStreamingProvider;
    const USAGE_ANSWER: &str = "same answer";

    #[async_trait]
    impl ChatProvider for UsageStreamingProvider {
        fn id(&self) -> &str {
            "api-usage"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            Ok(ChatResponse {
                content: USAGE_ANSWER.into(),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: Some(phoenix_core::Usage {
                    input_tokens: 7,
                    output_tokens: 3,
                    ..phoenix_core::Usage::default()
                }),
                model: request.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }
        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            let chunks = vec![ChatChunk {
                delta_text: USAGE_ANSWER.into(),
                finish_reason: Some(FinishReason::Stop),
                usage: Some(phoenix_core::Usage {
                    input_tokens: 7,
                    output_tokens: 3,
                    ..phoenix_core::Usage::default()
                }),
                ..Default::default()
            }];
            Ok(Box::pin(futures_util::stream::iter(
                chunks.into_iter().map(Ok),
            )))
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn admitted_sse_and_wait_paths_share_run_identity_policy_and_usage() {
        let store = isolated_store().await;
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let config = Config {
            default_model: Some("usage-default".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-usage".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: ["usage-default", "usage-model"]
                .into_iter()
                .map(|model_id| phoenix_config::ModelConfig {
                    id: model_id.into(),
                    provider: "api-usage".into(),
                    model: model_id.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(UsageStreamingProvider)],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);
        let body = r#"{"content":"the same request","model":"usage-model"}"#;

        let sse = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(sse.status(), StatusCode::OK);
        let sse_body = String::from_utf8(
            to_bytes(sse.into_body(), 256 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(
            sse_body.contains("\"type\":\"completed\""),
            "the SSE turn must complete: {sse_body}"
        );
        let sse_events = sse_json_events(&sse_body);
        let sse_run_id: RunId = sse_events[0]["run_id"].as_str().unwrap().parse().unwrap();
        let journaled = store
            .list_events_after(sse_run_id, 0, 100)
            .await
            .unwrap()
            .into_iter()
            .filter(|event| event.kind == CHAT_STREAM_EVENT_KIND)
            .map(|event| event.payload)
            .collect::<Vec<_>>();
        assert!(
            sse_body.contains(USAGE_ANSWER),
            "{sse_body}\njournal={journaled:?}"
        );

        let wait = app
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/wait"))
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(wait.status(), StatusCode::OK);
        let wait_body: Value =
            serde_json::from_slice(&to_bytes(wait.into_body(), 256 * 1024).await.unwrap()).unwrap();
        assert_eq!(wait_body["status"], "completed");
        assert_eq!(wait_body["model"], "usage-model");

        let runs = store.list_runs_for_thread(thread_id, 10).await.unwrap();
        assert_eq!(runs.len(), 2, "each turn admits exactly one durable run");
        let (first, second) = (&runs[0], &runs[1]);
        assert_eq!(first.thread_id, second.thread_id);
        assert_eq!(first.input, second.input);
        assert_eq!(first.model, second.model);
        assert_eq!(first.state, second.state);
        assert_eq!(first.cancel_requested, second.cancel_requested);
        assert_eq!(first.failure_class, second.failure_class);
        assert_eq!(
            (first.tokens_in, first.tokens_out),
            (second.tokens_in, second.tokens_out)
        );
        for run in [first, second] {
            let run_id: RunId = run.id.parse().unwrap();
            let responses: Vec<Value> = store
                .list_events_after(run_id, 0, 100)
                .await
                .unwrap()
                .into_iter()
                .filter(|event| event.kind == "model.response")
                .filter_map(|event| serde_json::from_str::<Value>(&event.payload).ok())
                .filter(|payload| payload["details"].get("input_tokens").is_some())
                .collect();
            assert!(
                !responses.is_empty(),
                "each run must record its provider usage attempt"
            );
            assert_eq!(responses[0]["details"]["input_tokens"], 7);
            assert_eq!(responses[0]["details"]["output_tokens"], 3);
        }
    }

    /// A provider whose stream blocks until the test releases it, so the run is
    /// observably still running when the SSE client disconnects.
    struct GatedStreamingProvider {
        gate: std::sync::Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl ChatProvider for GatedStreamingProvider {
        fn id(&self) -> &str {
            "api-gated"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, _request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            Err(PhoenixError::Internal(
                "the gated provider is only used through streaming".into(),
            ))
        }
        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            self.gate.notified().await;
            let chunks = vec![ChatChunk {
                delta_text: "gated answer".into(),
                finish_reason: Some(FinishReason::Stop),
                ..Default::default()
            }];
            Ok(Box::pin(futures_util::stream::iter(
                chunks.into_iter().map(Ok),
            )))
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn admitted_sse_disconnect_leaves_the_run_running_and_only_explicit_cancel_stops_it() {
        let store = isolated_store().await;
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let gate = std::sync::Arc::new(tokio::sync::Notify::new());
        let config = Config {
            default_model: Some("gated-model".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-gated".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: vec![phoenix_config::ModelConfig {
                id: "gated-model".into(),
                provider: "api-gated".into(),
                model: "gated-model".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(GatedStreamingProvider {
                gate: gate.clone(),
            })],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"content":"hold the turn open"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        // Read the admitted run id from the first streamed event, then drop the
        // connection exactly as a closed browser tab would.
        let mut data_stream = Box::pin(response.into_body().into_data_stream());
        let mut collected = String::new();
        let run_id = loop {
            let chunk = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                futures_util::StreamExt::next(&mut data_stream),
            )
            .await
            .expect("the admitted run must start streaming")
            .expect("the stream must not end before the run starts")
            .expect("the stream chunk must be readable");
            collected.push_str(&String::from_utf8_lossy(&chunk));
            let run_id = collected
                .lines()
                .filter_map(|line| line.strip_prefix("data: "))
                .filter_map(|data| serde_json::from_str::<Value>(data).ok())
                .find_map(|event| event["run_id"].as_str().map(str::to_owned));
            if let Some(run_id) = run_id {
                break run_id;
            }
        };
        drop(data_stream);
        let run_id: RunId = run_id.parse().unwrap();

        // The disconnect is only an observation loss: the durable run is
        // neither cancelled nor failed while the provider is still working.
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let run = store.get_run(run_id).await.unwrap().unwrap();
        assert!(
            !matches!(run.state.as_str(), "cancelled" | "failed" | "completed"),
            "a disconnect must not terminate the run, state was {}",
            run.state
        );
        assert!(!run.cancel_requested);

        // The explicit cancel operation is the cancellation boundary.
        let cancel = app
            .clone()
            .oneshot(
                Request::post(format!("/api/runs/{run_id}/cancel"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let cancel_status = cancel.status();
        let cancel_body = to_bytes(cancel.into_body(), 16 * 1024).await.unwrap();
        assert_eq!(
            cancel_status,
            StatusCode::ACCEPTED,
            "{}",
            String::from_utf8_lossy(&cancel_body)
        );
        // The provider stays gated: cancellation is observed at the model-call
        // boundary, so the run must terminate as cancelled rather than racing a
        // released provider to a normal completion.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let run = store.get_run(run_id).await.unwrap().unwrap();
            if run.state == "cancelled" {
                assert!(run.cancel_requested);
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the run did not terminate after the explicit cancel: {}",
                run.state
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn admitted_sse_reconnect_replays_without_duplicate_logical_messages() {
        let store = isolated_store().await;
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let config = Config {
            default_model: Some("replay-default".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-usage".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: ["replay-default", "replay-model"]
                .into_iter()
                .map(|model_id| phoenix_config::ModelConfig {
                    id: model_id.into(),
                    provider: "api-usage".into(),
                    model: model_id.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(UsageStreamingProvider)],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);
        let request_body = r#"{"content":"replay me","model":"replay-model"}"#;

        let first = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(request_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(first.status(), StatusCode::OK);
        let first_body = String::from_utf8(
            to_bytes(first.into_body(), 256 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        let first_events = sse_json_events(&first_body);
        assert!(first_events.len() >= 3, "{first_body}");
        assert_eq!(
            first_events.last().unwrap()["type"],
            "completed",
            "{first_body}"
        );
        let run_id = first_events[0]["run_id"].as_str().unwrap().to_string();
        let first_ids = first_body
            .lines()
            .filter_map(|line| line.strip_prefix("id: "))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(
            first_ids.len(),
            first_events.len(),
            "every streamed event carries its resume id"
        );
        assert!(
            first_ids
                .iter()
                .all(|id| id.starts_with(&format!("{run_id}:"))),
            "every id names the admitted run: {first_ids:?}"
        );

        // Reconnect from two events before the end using the stream's own id
        // field: the replay must be exactly the tail of the first delivery,
        // with no repeated physical event.
        let resume_from = first_events.len() - 2;
        let last_event_id = first_ids[resume_from - 1].clone();
        let second = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .header("last-event-id", last_event_id)
                    .body(Body::from(request_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(second.status(), StatusCode::OK);
        let second_body = String::from_utf8(
            to_bytes(second.into_body(), 256 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        let second_events = sse_json_events(&second_body);
        assert_eq!(second_events, first_events[resume_from..], "{second_body}");

        // Reconnecting after the terminal event was already delivered must
        // still end cleanly with a terminal frame; it must never be reported
        // as a stream that "ended without a terminal event".
        let after_terminal = first_ids.last().unwrap().clone();
        let third = app
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .header("last-event-id", after_terminal)
                    .body(Body::from(request_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(third.status(), StatusCode::OK);
        let third_body = String::from_utf8(
            to_bytes(third.into_body(), 256 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        let third_events = sse_json_events(&third_body);
        assert_eq!(third_events.len(), 1, "{third_body}");
        assert_eq!(third_events[0]["type"], "completed", "{third_body}");
        assert!(
            !third_body.contains("ended without a terminal event"),
            "a reconnect after completion must not synthesize an error: {third_body}"
        );

        // One admitted run, one user turn, one assistant answer.
        let runs = store.list_runs_for_thread(thread_id, 10).await.unwrap();
        assert_eq!(runs.len(), 1, "a reconnect must not admit a second run");
        let messages = store.list_messages(thread_id, 10).await.unwrap();
        assert_eq!(
            messages
                .iter()
                .filter(|message| message.role == "user")
                .count(),
            1
        );
        assert_eq!(
            messages
                .iter()
                .filter(|message| message.role == "assistant")
                .count(),
            1
        );
    }

    /// The reconnect endpoint serves the chat journal as SSE, resumed after
    /// the client's last event id, and keeps the JSON summary for everyone
    /// else. A run from another thread is never joined through this path.
    #[tokio::test]
    async fn join_replays_the_chat_journal_as_sse_and_keeps_the_json_summary() {
        let store = isolated_store().await;
        let thread_id = ThreadId::new();
        let other_thread = ThreadId::new();
        let run_id = RunId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        store.create_thread(other_thread, None, None).await.unwrap();
        store
            .create_run(run_id, thread_id, "join replay")
            .await
            .unwrap();
        let journaled = [
            phoenix_agent::AgentStreamEvent::Started {
                run_id: run_id.to_string(),
            },
            phoenix_agent::AgentStreamEvent::TextDelta {
                run_id: run_id.to_string(),
                text: "hello".into(),
            },
            phoenix_agent::AgentStreamEvent::Completed {
                message_id: "msg_join".into(),
                run_id: run_id.to_string(),
            },
        ];
        for event in &journaled {
            store
                .append_event(&phoenix_storage_surrealdb::EventRow {
                    id: phoenix_core::EventId::new().to_string(),
                    run_id: run_id.to_string(),
                    seq: 0,
                    kind: "chat.stream".into(),
                    severity: "info".into(),
                    message: "Agent stream event".into(),
                    payload: serde_json::to_string(event).unwrap(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await
                .unwrap();
        }
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/threads/{thread_id}/runs/{run_id}/join"))
                    .header("accept", "text/event-stream")
                    .header("last-event-id", format!("{run_id}:1"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/event-stream"));
        let body = String::from_utf8(
            to_bytes(response.into_body(), 64 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(body.contains(&format!("id: {run_id}:2")), "{body}");
        assert!(body.contains(&format!("id: {run_id}:3")), "{body}");
        assert!(
            !body.contains("\"type\":\"started\""),
            "the already delivered prefix must not be repeated: {body}"
        );
        let replayed = sse_json_events(&body);
        assert_eq!(replayed.len(), 2, "{body}");
        assert_eq!(replayed[0]["type"], "text_delta");
        assert_eq!(replayed[1]["type"], "completed");
        assert!(
            body.contains("event: end"),
            "the terminal frame is named for SSE readers: {body}"
        );

        let foreign = app
            .clone()
            .oneshot(
                Request::get(format!("/api/threads/{other_thread}/runs/{run_id}/join"))
                    .header("accept", "text/event-stream")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(foreign.status(), StatusCode::NOT_FOUND);

        let summary = app
            .oneshot(
                Request::get(format!("/api/threads/{thread_id}/runs/{run_id}/join"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(summary.status(), StatusCode::OK);
        let summary: Value =
            serde_json::from_slice(&to_bytes(summary.into_body(), 64 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(summary["run_id"], run_id.to_string());
        assert_eq!(summary["thread_id"], thread_id.to_string());
        assert_eq!(summary["state"], "created");
    }

    /// Reading a run - the JSON summary, the SSE journal, or the detail
    /// surface - always requires Runs:Read. The join route used to check the
    /// policy only on its SSE branch, so the JSON summary slipped through.
    #[tokio::test]
    async fn run_read_surfaces_enforce_the_runs_read_policy() {
        let store = isolated_store().await;
        let thread_id = ThreadId::new();
        let run_id = RunId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        store.create_run(run_id, thread_id, "policy").await.unwrap();
        let mut config = Config::default();
        // A non-empty role table replaces the permissive default policy: an
        // owner with no grants must not read a run through any representation.
        config.auth.roles = std::collections::BTreeMap::from([("owner".to_string(), Vec::new())]);
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        for accept in [None, Some("text/event-stream")] {
            let mut request = Request::get(format!("/api/threads/{thread_id}/runs/{run_id}/join"));
            if let Some(accept) = accept {
                request = request.header("accept", accept);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::FORBIDDEN,
                "join accept={accept:?}"
            );
        }

        let response = app
            .oneshot(
                Request::get(format!("/api/runs/{run_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    struct ApiFailingProvider;
    #[async_trait]
    impl ChatProvider for ApiFailingProvider {
        fn id(&self) -> &str {
            "api-fail"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, _request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            Err(PhoenixError::Provider {
                provider: "api-fail".into(),
                message: "provider transport failed".into(),
                status: None,
                retryable: false,
            })
        }
        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            Err(PhoenixError::Provider {
                provider: "api-fail".into(),
                message: "provider transport failed".into(),
                status: None,
                retryable: false,
            })
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    /// BUG-01: a failed run used to leave the client waiting on an SSE
    /// connection that never reported the failure. The last event on the wire
    /// must be exactly one terminal `error` carrying the reason.
    #[tokio::test]
    async fn sse_stream_ends_a_failed_run_with_one_terminal_error_event() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let config = Config {
            default_model: Some("api-default-model".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-fail".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: ["api-default-model", "api-fail-model"]
                .into_iter()
                .map(|model_id| phoenix_config::ModelConfig {
                    id: model_id.into(),
                    provider: "api-fail".into(),
                    model: model_id.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(ApiFailingProvider)],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"content":"hello","model":"api-fail-model"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        let events = sse_json_events(&body);
        let terminals = events
            .iter()
            .filter(|event| matches!(event["type"].as_str(), Some("completed" | "error")))
            .count();
        assert_eq!(
            terminals, 1,
            "the stream must carry exactly one terminal event: {body:?}"
        );
        let last = events.last().expect("the stream must not be empty");
        assert_eq!(
            last["type"], "error",
            "the failure must be terminal: {body:?}"
        );
        assert!(
            last["message"]
                .as_str()
                .is_some_and(|message| message.contains("provider transport failed")),
            "the terminal event must carry the failure reason: {body:?}"
        );
    }

    /// A provider that rejects the turn must surface as a typed upstream
    /// failure (502 with the provider named), never a generic 500 that hides
    /// which provider and cause failed.
    #[tokio::test]
    async fn a_provider_failure_on_the_wait_path_is_a_named_bad_gateway() {
        let store = isolated_store().await;
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let config = Config {
            default_model: Some("api-fail-model".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-fail".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: vec![phoenix_config::ModelConfig {
                id: "api-fail-model".into(),
                provider: "api-fail".into(),
                model: "api-fail-model".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(ApiFailingProvider)],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/wait"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"content":"hello","model":"api-fail-model"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let detail = body["detail"].as_str().unwrap_or_default();
        assert!(detail.contains("provider `api-fail`"), "{detail}");
        assert!(detail.contains("provider transport failed"), "{detail}");
    }

    async fn collect_chat_stream_events(
        stream: impl futures_util::Stream<Item = phoenix_agent::AgentStreamEvent>,
    ) -> Vec<phoenix_agent::AgentStreamEvent> {
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            stream.collect::<Vec<_>>(),
        )
        .await
        .expect("the terminal-event stream must never hang")
    }

    #[tokio::test]
    async fn a_failed_run_ends_the_chat_stream_with_exactly_one_terminal_error() {
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        tx.send(phoenix_agent::AgentStreamEvent::Started {
            run_id: "run_1".into(),
        })
        .await
        .unwrap();
        tx.send(phoenix_agent::AgentStreamEvent::Error {
            message: "provider `api-fail` failed".into(),
            cancelled: false,
        })
        .await
        .unwrap();
        tx.send(phoenix_agent::AgentStreamEvent::TextDelta {
            run_id: "run_1".into(),
            text: "late".into(),
        })
        .await
        .unwrap();

        let events = collect_chat_stream_events(terminal_event_stream(
            rx,
            tokio_util::sync::CancellationToken::new(),
            std::time::Duration::from_secs(30),
            std::time::Duration::from_secs(30),
        ))
        .await;

        assert_eq!(
            events.len(),
            2,
            "events after the terminal one must be dropped"
        );
        assert!(matches!(
            events.last(),
            Some(phoenix_agent::AgentStreamEvent::Error { message, .. })
                if message.contains("api-fail")
        ));
    }

    #[tokio::test]
    async fn a_silent_chat_stream_times_out_terminally_and_cancels_only_its_observer_token() {
        let (_tx, rx) = tokio::sync::mpsc::channel::<phoenix_agent::AgentStreamEvent>(8);
        // This token stands in for the observer's token. The production SSE
        // route passes a detached token here and the run's real token is only
        // reachable through the explicit cancel operation.
        let observer = tokio_util::sync::CancellationToken::new();

        let events = collect_chat_stream_events(terminal_event_stream(
            rx,
            observer.clone(),
            std::time::Duration::from_millis(30),
            std::time::Duration::from_secs(30),
        ))
        .await;

        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            phoenix_agent::AgentStreamEvent::Error { message, .. }
                if message.contains("timed out")
        ));
        assert!(
            observer.is_cancelled(),
            "the helper cancels the token it is given; the caller must pass the observer's token, never the run's"
        );
    }

    #[tokio::test]
    async fn a_chat_stream_that_closes_without_a_terminal_event_gets_one() {
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        tx.send(phoenix_agent::AgentStreamEvent::Started {
            run_id: "run_1".into(),
        })
        .await
        .unwrap();
        drop(tx);

        let events = collect_chat_stream_events(terminal_event_stream(
            rx,
            tokio_util::sync::CancellationToken::new(),
            std::time::Duration::from_secs(30),
            std::time::Duration::from_secs(30),
        ))
        .await;

        assert_eq!(events.len(), 2);
        assert!(matches!(
            events.last(),
            Some(phoenix_agent::AgentStreamEvent::Error { message, .. })
                if message.contains("without a terminal event")
        ));
    }

    #[tokio::test]
    async fn a_completed_run_ends_the_chat_stream_and_drops_late_events() {
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        tx.send(phoenix_agent::AgentStreamEvent::Completed {
            message_id: "msg_1".into(),
            run_id: "run_1".into(),
        })
        .await
        .unwrap();
        tx.send(phoenix_agent::AgentStreamEvent::TextDelta {
            run_id: "run_1".into(),
            text: "late".into(),
        })
        .await
        .unwrap();

        let events = collect_chat_stream_events(terminal_event_stream(
            rx,
            tokio_util::sync::CancellationToken::new(),
            std::time::Duration::from_secs(30),
            std::time::Duration::from_secs(30),
        ))
        .await;

        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            phoenix_agent::AgentStreamEvent::Completed { .. }
        ));
    }

    #[tokio::test]
    async fn synchronous_thread_run_honors_a_validated_per_run_model_override() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let config = Config {
            default_model: Some("api-default-model".into()),
            providers: vec![phoenix_config::ProviderConfig {
                id: "api-plan".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
            models: ["api-default-model", "api-stream-model"]
                .into_iter()
                .map(|model_id| phoenix_config::ModelConfig {
                    id: model_id.into(),
                    provider: "api-plan".into(),
                    model: model_id.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let models = ModelRouter::new(
            vec![std::sync::Arc::new(ApiPlanProvider)],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);
        let invalid_model = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/wait"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"content":"must not fall back","model":"not-configured"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(invalid_model.status(), StatusCode::BAD_REQUEST);
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/wait"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"content":"answer using the selected model","model":"api-stream-model"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["status"], "completed");
        assert_eq!(body["model"], "api-stream-model");
        assert!(!body["message"]["parts"].as_array().unwrap().is_empty());

        let context_override = app
            .oneshot(
                Request::post(format!("/api/threads/{thread_id}/runs/wait"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"content":"use the context model","context":{"model_name":"api-stream-model"}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(context_override.status(), StatusCode::OK);
        let body = to_bytes(context_override.into_body(), 256 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "api-stream-model");
    }

    #[tokio::test]
    async fn streaming_run_route_validates_thread_and_message_before_starting_work() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);
        let missing_thread = ThreadId::new();
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/threads/{missing_thread}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"content":"hello"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let valid_thread = ThreadId::new();
        let response = app
            .oneshot(
                Request::post(format!("/api/threads/{valid_thread}/runs/stream"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"content":"  "}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn plugin_status_endpoint_reports_inventory_and_live_plugin_health() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let plugin = phoenix_plugins::SharedServicePlugin::new(
            "phoenix.test.plugin",
            "1.0.0",
            "memory",
            "retrieval",
            "phoenix.test.service",
            std::sync::Arc::new("healthy service".to_string()),
        )
        .unwrap();
        let mut plugin_host = phoenix_plugins::PluginHost::new();
        plugin_host
            .mount(
                vec![std::sync::Arc::new(plugin)],
                &std::collections::BTreeMap::from([(
                    "phoenix.test.plugin".into(),
                    phoenix_plugins::PluginActivation {
                        grants: std::collections::BTreeSet::from(["services.register".into()]),
                        ..Default::default()
                    },
                )]),
            )
            .await
            .unwrap();
        let status = PluginStatus {
            id: "phoenix.test.plugin".into(),
            version: "1.0.0".into(),
            category: Some(phoenix_plugins::PluginCategory::new("memory", "retrieval")),
            dependencies: Vec::new(),
            capabilities: vec!["test.read".into()],
            requested_permissions: Vec::new(),
            granted_permissions: vec!["services.register".into()],
            state: phoenix_plugins::PluginState::Active,
            failure_reason: None,
        };
        let extras = Extras {
            plugin_health_checker: Some(plugin_host.health_checker()),
            ..Default::default()
        };
        let app = router_with_extras(
            store,
            config.clone(),
            models,
            tools,
            vec![status.clone()],
            extras,
        );
        let response = app
            .clone()
            .oneshot(Request::get("/api/plugins").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["data"][0]["id"], "phoenix.test.plugin");
        assert_eq!(body["data"][0]["state"], "active");
        assert_eq!(body["data"][0]["category"]["category"], "memory");
        assert_eq!(body["data"][0]["category"]["subcategory"], "retrieval");
        assert_eq!(body["data"][0]["dependencies"], json!([]));
        assert_eq!(body["data"][0]["requested_permissions"], json!([]));
        assert_eq!(
            body["data"][0]["granted_permissions"],
            json!(["services.register"])
        );
        assert_eq!(body["data"][0]["failure_reason"], Value::Null);
        assert_eq!(body["health"][0]["id"], "phoenix.test.plugin");
        assert_eq!(body["health"][0]["healthy"], true);
        assert_eq!(body["health"][0]["message"], Value::Null);
        assert_eq!(body["health_available"], true);

        let no_health_app = router_with_plugin_status(
            Store::new(&directory.path().join("no-health.db")).unwrap(),
            config.clone(),
            build_router(&config, None, None).unwrap(),
            ToolRegistry::new(&[], true, &[]).unwrap(),
            vec![status],
        );
        let response = no_health_app
            .oneshot(Request::get("/api/plugins").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["health"], json!([]));
        assert_eq!(body["health_available"], false);

        let response = app
            .oneshot(
                Request::get("/api/ops/integration-health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["data"][0]["category"], "memory.retrieval");
        assert_eq!(body["data"][0]["category_detail"]["category"], "memory");
        assert_eq!(
            body["data"][0]["category_detail"]["subcategory"],
            "retrieval"
        );
        plugin_host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn graph_api_uses_the_host_shared_graph_engine() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let engine = phoenix_graph_engine::GraphEngine::open_isolated()
            .await
            .unwrap();
        let plugin = std::sync::Arc::new(phoenix_graph_engine::GraphPlugin::new(engine));
        let mut plugins = phoenix_plugins::PluginSet::new();
        plugins.register(plugin).unwrap();
        let mut activation = phoenix_plugins::PluginActivation::default();
        activation.grants.insert("services.register".to_string());
        activation.grants.insert("routes.register".to_string());
        plugins
            .configure(phoenix_graph_engine::GraphPlugin::ID, activation)
            .unwrap();
        let mut host = phoenix_plugins::PluginHost::new();
        plugins
            .mount_with_config(&mut host, &std::collections::BTreeMap::new())
            .await
            .unwrap();
        let hosted_engine = host
            .service::<phoenix_graph_engine::GraphEngine>(
                phoenix_graph_engine::GraphPlugin::SERVICE,
            )
            .unwrap();
        let app = router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            Extras {
                graph: Some(hosted_engine),
                ..Default::default()
            },
        );

        let response = app
            .oneshot(
                Request::get("/api/graph/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["data"]["status"], "ok");
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn memory_api_creates_searches_and_deletes_workspace_memories() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/memory")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"kind":"semantic","content":"Phoenix uses SQLite for durable local memory","summary":"local SQLite memory","tags":["phoenix","sqlite"],"confidence":0.9,"salience":0.8}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let id = body["data"]["id"].as_str().unwrap().to_string();
        assert_eq!(body["data"]["source_kind"], "operator_api");

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/memory?q=sqlite%20durable&limit=5")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["data"][0]["item"]["id"], id);
        assert!(body["data"][0]["relevance"].as_f64().unwrap() > 0.0);

        let response = app
            .clone()
            .oneshot(
                Request::delete(format!("/api/memory/{id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let response = app
            .oneshot(Request::get("/api/memory").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert!(body["data"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn run_api_lists_active_runs_and_persists_cancel_requests() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread_id = ThreadId::new();
        let run_id = RunId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        store
            .create_run(run_id, thread_id, "cancel me")
            .await
            .unwrap();
        store
            .transition_run_state(run_id, phoenix_core::RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run_id, phoenix_core::RunState::Running)
            .await
            .unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(Request::get("/api/runs").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let active: Value = serde_json::from_slice(&body).unwrap();
        assert!(active["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|run| run["id"] == run_id.to_string()));

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/runs/{run_id}/cancel"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        assert!(
            store
                .get_run(run_id)
                .await
                .unwrap()
                .unwrap()
                .cancel_requested
        );
        let response = app
            .oneshot(
                Request::post(format!("/api/runs/{run_id}/cancel"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let cancel_events = store
            .list_events(run_id, 20)
            .await
            .unwrap()
            .into_iter()
            .filter(|event| event.kind == "run.cancel_requested")
            .count();
        assert_eq!(cancel_events, 1);
    }

    #[tokio::test]
    async fn cancelling_an_unknown_run_is_a_typed_not_found() {
        let store = isolated_store().await;
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .oneshot(
                Request::post(format!("/api/runs/{}/cancel", RunId::new()))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["detail"], "run not found");
    }

    #[tokio::test]
    async fn cancelling_a_settled_run_is_a_typed_conflict() {
        let store = isolated_store().await;
        let thread_id = ThreadId::new();
        let run_id = RunId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        store
            .create_run(run_id, thread_id, "already done")
            .await
            .unwrap();
        store
            .transition_run_state(run_id, phoenix_core::RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run_id, phoenix_core::RunState::Running)
            .await
            .unwrap();
        store
            .transition_run_state(run_id, phoenix_core::RunState::Completed)
            .await
            .unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .oneshot(
                Request::post(format!("/api/runs/{run_id}/cancel"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            body["detail"],
            "run is already settled in state `completed`"
        );
    }

    #[tokio::test]
    async fn child_run_roster_includes_latest_persisted_progress() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread_id = ThreadId::new();
        let parent_id = RunId::new();
        let child_id = RunId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        store
            .create_run(parent_id, thread_id, "parent")
            .await
            .unwrap();
        store
            .create_run_with_parent(child_id, thread_id, "child", Some(parent_id))
            .await
            .unwrap();
        assert!(store
            .append_agent_progress(child_id, "Reviewing the source tree")
            .await
            .unwrap());
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .oneshot(
                Request::get(format!("/api/runs/{parent_id}/children"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["data"][0]["id"], child_id.to_string());
        assert_eq!(
            body["data"][0]["latest_progress"],
            "Reviewing the source tree"
        );
        assert!(body["data"][0]["latest_progress_at"].is_string());
    }

    #[tokio::test]
    async fn run_event_stream_replays_after_cursor_and_rejects_future_cursor() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread_id = ThreadId::new();
        let run_id = RunId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        store
            .create_run(run_id, thread_id, "event replay")
            .await
            .unwrap();
        store
            .transition_run_state(run_id, phoenix_core::RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run_id, phoenix_core::RunState::Running)
            .await
            .unwrap();
        for message in ["hello replay", "second replay"] {
            store
                .append_event(&phoenix_storage_surrealdb::EventRow {
                    id: phoenix_core::EventId::new().to_string(),
                    run_id: run_id.to_string(),
                    seq: 0,
                    kind: "replay.test".into(),
                    severity: "info".into(),
                    message: message.into(),
                    payload: "{}".into(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await
                .unwrap();
        }
        store
            .transition_run_state(run_id, phoenix_core::RunState::Completed)
            .await
            .unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        // The event id is `<run_id>:<seq>`; resuming after seq 1 must deliver
        // only the second event.
        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/runs/{run_id}/events/stream"))
                    .header("last-event-id", format!("{run_id}:1"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.contains("second replay"));
        assert!(text.contains(&format!("id: {run_id}:2")));
        assert!(!text.contains(&format!("id: {run_id}:1\n")));

        // A cursor minted by a different run must not skip this run's events.
        let foreign_run = RunId::new();
        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/runs/{run_id}/events/stream"))
                    .header("last-event-id", format!("{foreign_run}:1"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = app
            .oneshot(
                Request::get(format!("/api/runs/{run_id}/events/stream"))
                    .header("last-event-id", format!("{run_id}:999"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn run_event_stream_enforces_the_runs_read_policy() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let thread_id = ThreadId::new();
        let run_id = RunId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        store.create_run(run_id, thread_id, "policy").await.unwrap();
        let mut config = Config::default();
        // A non-empty role table replaces the permissive default policy. An
        // owner with no grants must not read a run stream, exactly like the
        // sibling run routes.
        config.auth.roles = std::collections::BTreeMap::from([("owner".to_string(), Vec::new())]);
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .oneshot(
                Request::get(format!("/api/runs/{run_id}/events/stream"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn task_cancel_api_enforces_goal_scope_and_reports_actual_state() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/goals")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Task cancellation test"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let goal: Value = serde_json::from_slice(&body).unwrap();
        let goal_id = goal["id"].as_str().unwrap();
        let parsed_goal_id = GoalId::from_str(goal_id).unwrap();
        store
            .update_goal_state(parsed_goal_id, phoenix_core::GoalState::Planning)
            .await
            .unwrap();
        store
            .update_goal_state(parsed_goal_id, phoenix_core::GoalState::Active)
            .await
            .unwrap();

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Unstarted task"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let task: Value = serde_json::from_slice(&body).unwrap();
        let task_id = task["id"].as_str().unwrap();

        let wrong_goal = GoalId::new();
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{wrong_goal}/tasks/{task_id}/cancel"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks/{task_id}/cancel"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let outcome: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(outcome["status"], "cancelled");
        assert_eq!(
            store
                .get_task(task_id.parse().unwrap())
                .await
                .unwrap()
                .unwrap()
                .state,
            "cancelled"
        );

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks/{task_id}/cancel"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let outcome: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(outcome["status"], "already_cancelled");

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Running task"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let running_task: Value = serde_json::from_slice(&body).unwrap();
        let running_task_id = running_task["id"].as_str().unwrap();
        let claim = store
            .claim_next_task("api-worker", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, running_task_id);

        let response = app
            .oneshot(
                Request::post(format!(
                    "/api/goals/{goal_id}/tasks/{running_task_id}/cancel"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let outcome: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(outcome["status"], "cancellation_requested");
        assert_eq!(
            store
                .get_task(running_task_id.parse().unwrap())
                .await
                .unwrap()
                .unwrap()
                .state,
            "running",
            "API must not claim a running task stopped before its worker acknowledges"
        );
    }

    #[tokio::test]
    async fn task_review_api_accepts_and_rejects_only_parked_tasks() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/goals")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Task review test"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let goal: Value = serde_json::from_slice(&body).unwrap();
        let goal_id = goal["id"].as_str().unwrap().to_string();
        let parsed_goal_id = GoalId::from_str(&goal_id).unwrap();
        store
            .update_goal_state(parsed_goal_id, phoenix_core::GoalState::Planning)
            .await
            .unwrap();
        store
            .update_goal_state(parsed_goal_id, phoenix_core::GoalState::Active)
            .await
            .unwrap();

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Still pending"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let pending: Value = serde_json::from_slice(&body).unwrap();
        let pending_id = pending["id"].as_str().unwrap().to_string();
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks/{pending_id}/resolve"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"decision":"accept"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks/{pending_id}/resolve"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"decision":"maybe"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let claim = store
            .claim_next_task("api-review-worker", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, pending_id);
        store
            .park_task_claim_for_verification(
                pending_id.parse().unwrap(),
                "api-review-worker",
                "completed the reviewed work",
                json!({"collector":"no_evidence"}),
            )
            .await
            .unwrap();
        let wrong_goal = GoalId::new();
        let response = app
            .clone()
            .oneshot(
                Request::post(format!(
                    "/api/goals/{wrong_goal}/tasks/{pending_id}/resolve"
                ))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"decision":"accept"}"#))
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!(
                    "/api/goals/{goal_id}/tasks/{pending_id}/resolve"
                ))
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"decision":"accept","reason":"spot checked","reviewer":"operator-7","evidence":{"kind":"operator_review","artifacts":["report.md"]}}"#,
                ))
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let resolved: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(resolved["next_state"], "completed");
        assert_eq!(resolved["task"]["state"], "completed");
        assert_eq!(resolved["task"]["result"], "completed the reviewed work");
        let events = store
            .list_task_events(pending_id.parse().unwrap(), 20)
            .await
            .unwrap();
        let review = events
            .iter()
            .find(|event| event.kind == "task.review_resolved")
            .unwrap();
        assert_eq!(review.worker_id.as_deref(), Some("operator-7"));

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Needs rejection"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let rejected: Value = serde_json::from_slice(&body).unwrap();
        let rejected_id = rejected["id"].as_str().unwrap().to_string();
        let claim = store
            .claim_next_task("api-review-worker-2", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, rejected_id);
        store
            .park_task_claim_for_verification(
                rejected_id.parse().unwrap(),
                "api-review-worker-2",
                "unverified draft",
                json!({"collector":"no_evidence"}),
            )
            .await
            .unwrap();

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/tasks?state=verifying&limit=10")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let queue: Value = serde_json::from_slice(&body).unwrap();
        let queued = queue["data"].as_array().unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0]["id"], rejected_id);

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/tasks?state=sideways")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!(
                    "/api/goals/{goal_id}/tasks/{rejected_id}/resolve"
                ))
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"decision":"reject","reason":"acceptance criteria were not demonstrated"}"#,
                ))
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let resolved: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(resolved["next_state"], "failed");
        assert_eq!(resolved["task"]["state"], "failed");
        assert_eq!(
            resolved["task"]["error"],
            "acceptance criteria were not demonstrated"
        );

        let response = app
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks/{rejected_id}/resolve"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"decision":"reject"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn goal_and_task_api_persists_and_validates_state_changes() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[PathBuf::from(directory.path())], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/goals")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Implement durable goal workflow"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let goal: Value = serde_json::from_slice(&body).unwrap();
        let goal_id = goal["id"].as_str().unwrap();
        assert_eq!(goal["state"], "draft");

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Add storage and API contracts","priority":5,"acceptance":"API test passes"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let task: Value = serde_json::from_slice(&body).unwrap();
        let task_id = task["id"].as_str().unwrap();
        assert_eq!(task["goal_id"], goal_id);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/goals/{goal_id}/tasks"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Verify backend result"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let dependent_task: Value = serde_json::from_slice(&body).unwrap();
        let dependent_task_id = dependent_task["id"].as_str().unwrap();

        let response = app
            .clone()
            .oneshot(
                Request::put(format!(
                    "/api/goals/{goal_id}/tasks/{dependent_task_id}/dependencies"
                ))
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"depends_on":["{task_id}"]}}"#)))
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let dependencies: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(dependencies["depends_on"][0], task_id);

        let response = app
            .clone()
            .oneshot(
                Request::patch(format!(
                    "/api/goals/{goal_id}/tasks/{dependent_task_id}/state"
                ))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"state":"ready"}"#))
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/goals/{goal_id}/tasks"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let task_list: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(task_list["data"].as_array().unwrap().len(), 2);

        let response = app
            .clone()
            .oneshot(
                Request::patch(format!("/api/goals/{goal_id}/tasks/{task_id}/state"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"state":"ready"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let updated: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(updated["state"], "ready");

        store
            .update_goal_state(
                GoalId::from_str(goal_id).unwrap(),
                phoenix_core::GoalState::Planning,
            )
            .await
            .unwrap();
        store
            .update_goal_state(
                GoalId::from_str(goal_id).unwrap(),
                phoenix_core::GoalState::Active,
            )
            .await
            .unwrap();

        let scheduler = phoenix_orchestrator::TaskScheduler::new(
            store.clone(),
            1,
            std::time::Duration::from_secs(60),
        )
        .unwrap();
        let claim = scheduler.claim("api-test-worker").await.unwrap().unwrap();
        assert_eq!(claim.task.id, task_id);
        scheduler
            .complete(
                claim.task.id.parse().unwrap(),
                "api-test-worker",
                "API test passes",
                json!({"checks": ["goal task API integration test"]}),
            )
            .await
            .unwrap();
        let response = app
            .oneshot(
                Request::get(format!("/api/goals/{goal_id}/tasks/{task_id}/events"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let events: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(events["data"].as_array().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn usage_and_thread_run_routes_report_persisted_accounting() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let run_id = RunId::new();
        store
            .create_run(run_id, thread_id, "measure this run")
            .await
            .unwrap();
        store
            .apply_provider_usage(
                &phoenix_storage_surrealdb::UsageRecord {
                    id: "usage-api-1".into(),
                    ts: chrono::Utc::now().to_rfc3339(),
                    provider: "openai".into(),
                    model: "gpt-4o".into(),
                    run_id: Some(run_id.to_string()),
                    input_tokens: 500,
                    output_tokens: 120,
                    cached: None,
                    reasoning: None,
                    cost_micros: Some(2_500),
                    cost_unknown: false,
                    latency_ms: 90,
                    ok: true,
                    error_kind: None,
                },
                1,
            )
            .await
            .unwrap();

        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/usage?run_id={run_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
        let usage: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(usage["totals"]["requests"], 1);
        assert_eq!(usage["totals"]["input_tokens"], 500);
        assert_eq!(usage["totals"]["cost_micros"], 2_500);
        assert_eq!(usage["totals"]["cost_unknown"], false);
        assert_eq!(usage["data"][0]["model"], "gpt-4o");

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/usage?run_id=not-a-run-id")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/threads/{thread_id}/runs"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
        let runs: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(runs["data"].as_array().unwrap().len(), 1);
        assert_eq!(runs["data"][0]["id"], run_id.to_string());
        assert_eq!(runs["data"][0]["tokens_in"], 500);

        let response = app
            .oneshot(
                Request::get(format!("/api/threads/{}/runs", ThreadId::new()))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn usage_route_reports_unpriced_cost_as_null_with_an_explicit_flag() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let run_id = RunId::new();
        store
            .create_run(run_id, thread_id, "unpriced turn")
            .await
            .unwrap();
        store
            .apply_provider_usage(
                &phoenix_storage_surrealdb::UsageRecord {
                    id: "usage-api-unpriced".into(),
                    ts: chrono::Utc::now().to_rfc3339(),
                    provider: "openai".into(),
                    model: "no-price-model".into(),
                    run_id: Some(run_id.to_string()),
                    input_tokens: 80,
                    output_tokens: 20,
                    cached: None,
                    reasoning: None,
                    cost_micros: None,
                    cost_unknown: true,
                    latency_ms: 12,
                    ok: true,
                    error_kind: None,
                },
                1,
            )
            .await
            .unwrap();

        let response = app
            .oneshot(
                Request::get(format!("/api/usage?run_id={run_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
        let usage: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(usage["totals"]["cost_unknown"], true);
        assert!(usage["data"][0]["cost_micros"].is_null());
        assert_eq!(usage["data"][0]["cost_unknown"], true);
    }

    #[tokio::test]
    async fn bot_settings_routes_round_trip_versions_redact_and_404() {
        use phoenix_storage_surrealdb::config::DatabaseSettings;

        let mut settings = DatabaseSettings {
            namespace: "phoenix_test".into(),
            database: format!("api_bot_settings_{}", uuid::Uuid::new_v4().simple()),
            ..Default::default()
        };
        if settings.endpoint.is_none() && settings.path.is_none() {
            settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
            if settings.endpoint.is_none() {
                let endpoints = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../config/endpoints.json");
                if let Ok(content) = std::fs::read_to_string(endpoints) {
                    let value: Value =
                        serde_json::from_str(&content).expect("endpoints config is valid JSON");
                    let host = value["host"].as_str().expect("endpoint host is configured");
                    let port = value["surreal"]
                        .as_u64()
                        .expect("SurrealDB port is configured");
                    settings.endpoint = Some(format!("ws://{host}:{port}"));
                }
            }
        }
        settings
            .apply_env_overrides()
            .expect("resolve external database settings");
        settings
            .resolve_credentials()
            .expect("resolve database credentials");
        let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&settings)
            .expect("configured external SurrealDB");
        assert!(
            matches!(
                surreal.endpoint,
                phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
            ),
            "bot settings API tests require the configured external SurrealDB service"
        );
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
            &surreal,
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .expect("open isolated external database");
        let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let bot = store
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "settings-worker",
                display_name: None,
                role: "general",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "test",
            })
            .await
            .expect("create bot");
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        // GET-all starts empty: the server never invents defaults.
        let empty = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{}/settings", bot.name))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(empty.status(), StatusCode::OK);
        assert_eq!(wf_json(empty).await, json!({"sections": {}}));

        // Unknown section and unknown bot are 404, not empty objects.
        let missing = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{}/settings/nope", bot.name))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let unknown_bot = app
            .clone()
            .oneshot(
                Request::get("/api/bots/nope/settings")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unknown_bot.status(), StatusCode::NOT_FOUND);

        // First write is version 1.
        let created = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{}/settings/general", bot.name),
                json!({"value": {"display_name": "Ops", "heartbeat": "30s"}}),
            ))
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::OK);
        let created = wf_json(created).await;
        assert_eq!(created["section"], "general");
        assert_eq!(created["version"], 1);
        assert_eq!(created["value"]["display_name"], "Ops");
        assert!(created["updated_at"].is_string());

        // A stale optimistic token is a 409.
        let stale = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{}/settings/general", bot.name),
                json!({"value": {"display_name": "Stale"}, "expected_version": 0}),
            ))
            .await
            .unwrap();
        assert_eq!(stale.status(), StatusCode::CONFLICT);

        // The matching token wins and bumps the version.
        let updated = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{}/settings/general", bot.name),
                json!({"value": {"display_name": "Ops 2"}, "expected_version": 1}),
            ))
            .await
            .unwrap();
        assert_eq!(updated.status(), StatusCode::OK);
        assert_eq!(wf_json(updated).await["version"], 2);

        // Invalid value and unknown section: the plugin validates both, and an
        // unknown section is a 404 (the section name is the resource).
        let bad_shape = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{}/settings/chat", bot.name),
                json!({"value": "not-an-object"}),
            ))
            .await
            .unwrap();
        assert_eq!(bad_shape.status(), StatusCode::BAD_REQUEST);
        let bad_section = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{}/settings/nope", bot.name),
                json!({"value": {}}),
            ))
            .await
            .unwrap();
        assert_eq!(bad_section.status(), StatusCode::NOT_FOUND);
        let bad_version = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{}/settings/general", bot.name),
                json!({"value": {}, "expected_version": -1}),
            ))
            .await
            .unwrap();
        assert_eq!(bad_version.status(), StatusCode::BAD_REQUEST);

        // Provider secrets are redacted before storage and on read.
        let providers = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{}/settings/providers", bot.name),
                json!({"value": {
                    "routing": [{"provider": "openai", "api_key": "sk-live-secret"}],
                    "fallbacks": ["anthropic"]
                }}),
            ))
            .await
            .unwrap();
        assert_eq!(providers.status(), StatusCode::OK);
        let providers = wf_json(providers).await;
        assert!(!providers.to_string().contains("sk-live-secret"));
        assert_eq!(providers["value"]["routing"][0]["api_key"], "[REDACTED]");
        assert_eq!(providers["value"]["routing"][0]["provider"], "openai");

        // GET-all reports exactly the stored sections.
        let all = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{}/settings", bot.name))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(all.status(), StatusCode::OK);
        let all = wf_json(all).await;
        assert_eq!(all["sections"].as_object().unwrap().len(), 2);
        assert_eq!(all["sections"]["general"]["display_name"], "Ops 2");
        assert!(all["sections"]["chat"].is_null());

        // The roster adapter serves the plugin contract at the frontend path
        // and keeps the legacy `bots` projection the old handler returned.
        let roster = app
            .clone()
            .oneshot(
                Request::get("/api/bots/roster")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(roster.status(), StatusCode::OK);
        let roster = wf_json(roster).await;
        assert!(roster["read_at"].is_string());
        assert!(roster["hidden_count"].is_number());
        assert!(roster["sections"].is_array());
        let agents = roster["agents"]
            .as_array()
            .expect("the roster lists agents");
        assert!(agents
            .iter()
            .any(|agent| agent["name"].as_str() == Some(bot.name.as_str())));
        let legacy = roster["bots"]
            .as_array()
            .expect("the legacy projection is kept");
        assert!(legacy
            .iter()
            .any(|row| row["name"].as_str() == Some(bot.name.as_str())));
        assert_eq!(roster["count"], json!(legacy.len()));

        // Sections round-trip and a roster patch stores the section.
        let section = app
            .clone()
            .oneshot(wf_request(
                "POST",
                "/api/bot-sections",
                json!({"name": "Team"}),
            ))
            .await
            .unwrap();
        assert_eq!(section.status(), StatusCode::OK);
        let section = wf_json(section).await;
        let section_id = section["id"].as_str().expect("section id").to_string();
        assert_eq!(section["name"], "Team");

        let patched = app
            .clone()
            .oneshot(wf_request(
                "PATCH",
                format!("/api/bots/{}/roster", bot.name),
                json!({
                    "section_id": section_id.clone(),
                    "hidden": true,
                    "pinned": true,
                    "sort_order": 3,
                }),
            ))
            .await
            .unwrap();
        assert_eq!(patched.status(), StatusCode::OK);
        let patched = wf_json(patched).await;
        assert_eq!(patched["name"], bot.name);
        assert_eq!(patched["hidden"], true);
        assert_eq!(patched["section_id"], section_id);

        let renamed = app
            .clone()
            .oneshot(wf_request(
                "PATCH",
                format!("/api/bot-sections/{section_id}"),
                json!({"name": "Crew", "sort_order": 5}),
            ))
            .await
            .unwrap();
        assert_eq!(renamed.status(), StatusCode::OK);
        assert_eq!(wf_json(renamed).await["name"], "Crew");

        let unknown_agent = app
            .clone()
            .oneshot(wf_request(
                "PATCH",
                "/api/bots/nope/roster",
                json!({"hidden": true}),
            ))
            .await
            .unwrap();
        assert_eq!(unknown_agent.status(), StatusCode::NOT_FOUND);

        let missing_section = app
            .clone()
            .oneshot(wf_request(
                "PATCH",
                "/api/bot-sections/nope",
                json!({"name": "Nope"}),
            ))
            .await
            .unwrap();
        assert_eq!(missing_section.status(), StatusCode::NOT_FOUND);

        let deleted = app
            .clone()
            .oneshot(wf_request(
                "DELETE",
                format!("/api/bot-sections/{section_id}"),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        let sections = app
            .clone()
            .oneshot(
                Request::get("/api/bot-sections")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(sections.status(), StatusCode::OK);
        assert_eq!(wf_json(sections).await, json!([]));

        drop(app);
        repositories
            .engine
            .remove_database(&settings.database)
            .await
            .expect("remove isolated test database");
    }

    fn wf_request(method: &str, uri: impl AsRef<str>, body: Value) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri.as_ref())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    async fn wf_json(response: Response) -> Value {
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn workflow_graph_and_orchestration_telemetry_endpoints_report_persisted_state() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Graph inspection".into(),
                description: None,
                state: "draft".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let source = TaskId::new();
        let selected = TaskId::new();
        let rejected = TaskId::new();
        let make_task = |id: TaskId, title: &str| TaskRow {
            id: id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: title.into(),
            description: None,
            role: Some("coder".into()),
            state: "pending".into(),
            priority: 0,
            acceptance: None,
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 1,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
            ..TaskRow::default()
        };
        store
            .apply_goal_task_plan_with_routes(
                goal_id,
                r#"{"version":1}"#.into(),
                vec![
                    make_task(source, "Classify"),
                    make_task(selected, "Continue branch"),
                    make_task(rejected, "Stop branch"),
                ],
                vec![
                    (source, vec![]),
                    (selected, vec![source]),
                    (rejected, vec![source]),
                ],
                vec![
                    phoenix_storage_surrealdb::TaskRoute {
                        source,
                        target: selected,
                        condition: phoenix_storage_surrealdb::TaskRouteCondition::Contains {
                            value: "continue".into(),
                        },
                    },
                    phoenix_storage_surrealdb::TaskRoute {
                        source,
                        target: rejected,
                        condition: phoenix_storage_surrealdb::TaskRouteCondition::NotContains {
                            value: "continue".into(),
                        },
                    },
                ],
            )
            .await
            .unwrap();
        store
            .update_goal_state(goal_id, phoenix_core::GoalState::Active)
            .await
            .unwrap();

        let analysis = app
            .clone()
            .oneshot(
                Request::get(format!("/api/goals/{goal_id}/plan/analysis"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(analysis.status(), StatusCode::OK);
        let analysis = wf_json(analysis).await;
        assert_eq!(analysis["workflow"]["node_count"], 3);
        assert_eq!(analysis["workflow"]["edge_count"], 2);
        assert_eq!(analysis["workflow"]["roots"].as_array().unwrap().len(), 1);
        assert_eq!(analysis["workflow"]["critical_path_length"], 1);
        assert_eq!(analysis["workflow"]["progress"]["undecided_edges"], 2);
        assert_eq!(
            analysis["workflow"]["ready_nodes"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(analysis["workflow"]["dot"]
            .as_str()
            .unwrap()
            .contains("contains:continue"));

        let bot = store
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "graph-worker",
                display_name: None,
                role: "general",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "test",
            })
            .await
            .unwrap();
        let created = app
            .clone()
            .oneshot(wf_request(
                "POST",
                "/api/swarms",
                json!({
                    "goal_id": goal_id.to_string(),
                    "name": "graph-swarm",
                    "strategy": "goal_dag",
                    "max_concurrency": 2,
                    "members": [{"bot_id": bot.id}]
                }),
            ))
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::CREATED);
        let created = wf_json(created).await;
        let swarm_id = created["data"]["id"].as_str().unwrap().to_string();
        let started = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/swarms/{swarm_id}/start"),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(started.status(), StatusCode::OK);

        let graph = app
            .clone()
            .oneshot(
                Request::get(format!("/api/swarms/{swarm_id}/graph"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(graph.status(), StatusCode::OK);
        let graph = wf_json(graph).await;
        assert_eq!(graph["swarm_id"], swarm_id);
        assert_eq!(graph["nodes"].as_array().unwrap().len(), 3);
        assert_eq!(graph["edges"].as_array().unwrap().len(), 2);
        assert_eq!(graph["workflow"]["node_count"], 3);
        assert!(graph["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["condition"] == "contains:continue"));

        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let run_id = RunId::new();
        store.create_run(run_id, thread_id, "run").await.unwrap();
        store
            .record_routing_decision(phoenix_storage_surrealdb::RoutingDecision {
                run_id: Some(run_id),
                parent_run_id: None,
                task_digest: "digest".into(),
                required_capabilities: vec!["domain".into()],
                candidates: vec![phoenix_storage_surrealdb::RoutingCandidate {
                    bot_id: bot.id.clone(),
                    bot_name: bot.name.clone(),
                    role: "general".into(),
                    score: 7,
                }],
                selected_bot_id: Some(bot.id.clone()),
                selected_bot_name: Some(bot.name.clone()),
                method: phoenix_storage_surrealdb::RoutingMethod::Model,
                reason: Some("closest role".into()),
            })
            .await
            .unwrap();
        let decisions = app
            .clone()
            .oneshot(
                Request::get("/api/routing/decisions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(decisions.status(), StatusCode::OK);
        let decisions = wf_json(decisions).await;
        assert_eq!(decisions["data"].as_array().unwrap().len(), 1);
        assert_eq!(decisions["data"][0]["method"], "model");
        assert_eq!(decisions["data"][0]["task_digest"], "digest");

        store
            .begin_tool_invocation(run_id, "call-1", "fs_write", "digest-of-arguments", false)
            .await
            .unwrap();
        let ledger = app
            .clone()
            .oneshot(
                Request::get(format!("/api/runs/{run_id}/tools"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ledger.status(), StatusCode::OK);
        let ledger = wf_json(ledger).await;
        assert_eq!(ledger["data"].as_array().unwrap().len(), 1);
        assert_eq!(ledger["data"][0]["status"], "pending");
        assert_eq!(ledger["data"][0]["tool"], "fs_write");
    }

    #[tokio::test]
    async fn bot_routes_lifecycle_state_and_kill_switch() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let created = app
            .clone()
            .oneshot(wf_request(
                "POST",
                "/api/bots",
                json!({
                    "name": "Coder-One",
                    "role": "coder",
                    "model": "fast-model",
                    "capabilities": ["rust"],
                    "budget": {"max_total_tokens": 1000}
                }),
            ))
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::CREATED);
        let created = wf_json(created).await;
        let bot_id = created["data"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["data"]["name"], "coder-one");
        assert_eq!(created["data"]["dispatchable"], true);
        assert_eq!(created["data"]["budget"]["max_total_tokens"], 1000);

        let bad_role = app
            .clone()
            .oneshot(wf_request(
                "POST",
                "/api/bots",
                json!({"name": "wiz", "role": "wizard"}),
            ))
            .await
            .unwrap();
        assert_eq!(bad_role.status(), StatusCode::BAD_REQUEST);

        let listed = app
            .clone()
            .oneshot(Request::get("/api/bots").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(listed.status(), StatusCode::OK);
        let listed = wf_json(listed).await;
        assert_eq!(listed["data"].as_array().unwrap().len(), 1);
        assert_eq!(listed["kill_switch"]["active"], false);

        let detail = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{bot_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let detail = wf_json(detail).await;
        assert_eq!(detail["usage"]["runs"], 0);
        assert_eq!(detail["unread_messages"], 0);

        let patched = app
            .clone()
            .oneshot(wf_request(
                "PATCH",
                format!("/api/bots/{bot_id}"),
                json!({"department": "qa"}),
            ))
            .await
            .unwrap();
        assert_eq!(patched.status(), StatusCode::OK);
        let patched = wf_json(patched).await;
        assert_eq!(patched["data"]["version"], 2);
        assert_eq!(patched["data"]["department"], "qa");

        let metadata_patch = app
            .clone()
            .oneshot(wf_request(
                "PATCH",
                format!("/api/bots/{bot_id}"),
                json!({"metadata": {"operator_note": "keep"}}),
            ))
            .await
            .unwrap();
        assert_eq!(metadata_patch.status(), StatusCode::OK);
        let missing_preset_id = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{bot_id}/subagent-preset"),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(missing_preset_id.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let selected = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{bot_id}/subagent-preset"),
                json!({"preset_id": "deep-research"}),
            ))
            .await
            .unwrap();
        assert_eq!(selected.status(), StatusCode::OK);
        let selected = wf_json(selected).await;
        assert_eq!(selected["preset_id"], "deep-research");
        assert_eq!(selected["metadata"]["operator_note"], "keep");

        let rejected = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{bot_id}/subagent-preset"),
                json!({"preset_id": "not-installed"}),
            ))
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::UNPROCESSABLE_ENTITY);

        let preset = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{bot_id}/subagent-preset"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(wf_json(preset).await["preset_id"], "deep-research");

        let cleared = app
            .clone()
            .oneshot(wf_request(
                "PUT",
                format!("/api/bots/{bot_id}/subagent-preset"),
                json!({"preset_id": null}),
            ))
            .await
            .unwrap();
        assert_eq!(cleared.status(), StatusCode::OK);
        let cleared = wf_json(cleared).await;
        assert!(cleared["metadata"].get("subagent_preset").is_none());
        assert_eq!(cleared["metadata"]["operator_note"], "keep");

        let revisions = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{bot_id}/profile/revisions"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(revisions.status(), StatusCode::OK);
        assert_eq!(
            wf_json(revisions).await["data"].as_array().unwrap().len(),
            1
        );
        let current = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{bot_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(current.status(), StatusCode::OK);
        let current_version = wf_json(current).await["data"]["version"]
            .as_i64()
            .expect("bot version is exposed");
        assert!(
            current_version > 2,
            "the writes above must have advanced the version"
        );

        let stale = app.clone().oneshot(wf_request("POST", format!("/api/bots/{bot_id}/profile/proposals"), json!({
            "base_version": current_version - 1, "proposed_soul": "A useful prompt", "rationale": "Stale precondition"
        }))).await.unwrap();
        assert_eq!(stale.status(), StatusCode::CONFLICT);

        let proposed = app.clone().oneshot(wf_request("POST", format!("/api/bots/{bot_id}/profile/proposals"), json!({
            "base_version": current_version, "proposed_soul": "A useful prompt", "rationale": "Adds clear output format"
        }))).await.unwrap();
        assert_eq!(proposed.status(), StatusCode::CREATED);
        let proposed = wf_json(proposed).await;
        let proposal_id = proposed["data"]["id"].as_str().unwrap();
        assert_eq!(proposed["data"]["state"], "pending");
        let reviewed = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{bot_id}/profile/proposals/{proposal_id}/review"),
                json!({
                    "approve": true, "note": "Reviewed"
                }),
            ))
            .await
            .unwrap();
        assert_eq!(reviewed.status(), StatusCode::OK);
        assert_eq!(wf_json(reviewed).await["data"]["state"], "approved");
        let wrong_bot = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/not-the-owner/profile/proposals/{proposal_id}/review"),
                json!({"approve": false}),
            ))
            .await
            .unwrap();
        assert_eq!(wrong_bot.status(), StatusCode::NOT_FOUND);
        let rolled_back = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{bot_id}/profile/rollback"),
                json!({"revision": 1, "reason": "Restore baseline"}),
            ))
            .await
            .unwrap();
        assert_eq!(rolled_back.status(), StatusCode::OK);
        assert_eq!(wf_json(rolled_back).await["revision"]["source"], "rollback");

        let sleeping = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{bot_id}/state"),
                json!({"state": "sleeping"}),
            ))
            .await
            .unwrap();
        assert_eq!(sleeping.status(), StatusCode::OK);
        let sleeping = wf_json(sleeping).await;
        assert_eq!(sleeping["data"]["state"], "sleeping");
        assert_eq!(sleeping["data"]["dispatchable"], true);

        let paused = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{bot_id}/pause"),
                json!({"reason": "budget review"}),
            ))
            .await
            .unwrap();
        let paused = wf_json(paused).await;
        assert_eq!(paused["data"]["paused"], true);
        assert_eq!(paused["data"]["dispatchable"], false);

        let resumed = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{bot_id}/resume"),
                json!({}),
            ))
            .await
            .unwrap();
        let resumed = wf_json(resumed).await;
        assert_eq!(resumed["data"]["paused"], false);

        let events = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{bot_id}/events"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let events = wf_json(events).await;
        let kinds = events["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["kind"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(kinds.contains(&"bot.created".to_string()));
        assert!(kinds.contains(&"bot.updated".to_string()));
        assert!(kinds.contains(&"bot.state_changed".to_string()));
        assert!(kinds.contains(&"bot.paused".to_string()));
        assert!(kinds.contains(&"bot.resumed".to_string()));

        let missing_reason = app
            .clone()
            .oneshot(wf_request(
                "POST",
                "/api/bots/kill-switch",
                json!({"active": true}),
            ))
            .await
            .unwrap();
        assert_eq!(missing_reason.status(), StatusCode::BAD_REQUEST);

        let engaged = app
            .clone()
            .oneshot(wf_request(
                "POST",
                "/api/bots/kill-switch",
                json!({"active": true, "reason": "drill"}),
            ))
            .await
            .unwrap();
        assert_eq!(engaged.status(), StatusCode::OK);
        let engaged = wf_json(engaged).await;
        assert_eq!(engaged["data"]["active"], true);

        let read = app
            .clone()
            .oneshot(
                Request::get("/api/bots/kill-switch")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let read = wf_json(read).await;
        assert_eq!(read["data"]["active"], true);
        assert_eq!(read["data"]["reason"], "drill");

        let disengaged = app
            .oneshot(wf_request(
                "POST",
                "/api/bots/kill-switch",
                json!({"active": false}),
            ))
            .await
            .unwrap();
        let disengaged = wf_json(disengaged).await;
        assert_eq!(disengaged["data"]["active"], false);
    }

    #[tokio::test]
    async fn bot_messaging_routes_deliver_inbox_ack_and_refuse_unknown_recipients() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let alice = store
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "alice",
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "test",
            })
            .await
            .unwrap();
        let bob = store
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "bob",
                display_name: None,
                role: "tester",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "test",
            })
            .await
            .unwrap();

        let dm = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{}/dm", alice.id),
                json!({"to": bob.id, "message": "please review", "correlation_id": "task-9"}),
            ))
            .await
            .unwrap();
        assert_eq!(dm.status(), StatusCode::CREATED);
        let dm = wf_json(dm).await;
        assert_eq!(dm["data"]["status"], "unread");
        assert_eq!(dm["data"]["correlation_id"], "task-9");
        let message_id = dm["data"]["id"].as_str().unwrap().to_string();

        let inbox = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{}/inbox", bob.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let inbox = wf_json(inbox).await;
        assert_eq!(inbox["data"].as_array().unwrap().len(), 1);
        assert_eq!(inbox["unread_count"], 1);
        assert_eq!(inbox["data"][0]["content"], "please review");

        let acked = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{}/inbox/{message_id}/ack", bob.id),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(acked.status(), StatusCode::OK);
        let acked = wf_json(acked).await;
        assert_eq!(acked["data"]["status"], "acked");
        assert!(acked["data"]["acked_at"].is_string());

        let inbox = app
            .clone()
            .oneshot(
                Request::get(format!("/api/bots/{}/inbox?unread_only=true", bob.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let inbox = wf_json(inbox).await;
        assert_eq!(inbox["data"].as_array().unwrap().len(), 0);
        assert_eq!(inbox["unread_count"], 0);

        let missing = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{}/dm", alice.id),
                json!({"to": "ghost", "message": "hi"}),
            ))
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let forbidden = app
            .oneshot(wf_request(
                "POST",
                format!("/api/bots/{}/inbox/{message_id}/read", alice.id),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn swarm_routes_create_start_assign_pause_and_message() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Swarm API test".into(),
                description: None,
                state: "active".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        for title in ["one", "two"] {
            store
                .insert_task(&TaskRow {
                    id: TaskId::new().to_string(),
                    goal_id: goal_id.to_string(),
                    parent_id: None,
                    title: title.into(),
                    description: None,
                    role: None,
                    state: "pending".into(),
                    priority: 0,
                    acceptance: None,
                    result: None,
                    error: None,
                    attempts: 0,
                    max_attempts: 1,
                    model: None,
                    created_at: chrono::Utc::now().to_rfc3339(),
                    updated_at: None,
                    started_at: None,
                    ended_at: None,
                    tokens_in: 0,
                    tokens_out: 0,
                    cost_micros: 0,
                    owner_agent: None,
                    ..TaskRow::default()
                })
                .await
                .unwrap();
        }
        let bot = store
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: "wave",
                display_name: None,
                role: "general",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "test",
            })
            .await
            .unwrap();

        let created = app
            .clone()
            .oneshot(wf_request(
                "POST",
                "/api/swarms",
                json!({
                    "goal_id": goal_id.to_string(),
                    "name": "wave-1",
                    "strategy": "concurrent_workflow",
                    "max_concurrency": 2,
                    "members": [{"bot_id": bot.id}]
                }),
            ))
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::CREATED);
        let created = wf_json(created).await;
        let swarm_id = created["data"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["data"]["state"], "planning");
        assert_eq!(created["data"]["strategy"], "concurrent_workflow");

        let started = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/swarms/{swarm_id}/start"),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(started.status(), StatusCode::OK);
        let started = wf_json(started).await;
        assert_eq!(started["data"]["state"], "running");
        assert_eq!(started["assigned_tasks"], 2);

        store
            .insert_task(&TaskRow {
                id: TaskId::new().to_string(),
                goal_id: goal_id.to_string(),
                parent_id: None,
                title: "unassigned later task".into(),
                description: None,
                role: None,
                state: "pending".into(),
                priority: 0,
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 1,
                model: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
                ..TaskRow::default()
            })
            .await
            .unwrap();

        let detail = app
            .clone()
            .oneshot(
                Request::get(format!("/api/swarms/{swarm_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let detail = wf_json(detail).await;
        assert_eq!(detail["members"].as_array().unwrap().len(), 1);
        assert_eq!(detail["members"][0]["name"], "wave");
        assert_eq!(detail["status"], "running");
        assert_eq!(detail["tasks"].as_object().unwrap().len(), 2);
        assert_eq!(detail["progress"]["total"], 2);
        assert_eq!(detail["task_summary"]["total"], 2);
        assert_eq!(detail["task_summary"]["by_state"]["pending"], 2);
        assert_eq!(detail["task_summary"]["assigned_by_bot"][0]["count"], 2);
        assert_eq!(detail["data"]["status"], "running");

        let tasks = app
            .clone()
            .oneshot(
                Request::get(format!("/api/swarms/{swarm_id}/tasks"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let tasks = wf_json(tasks).await;
        assert_eq!(tasks["data"].as_array().unwrap().len(), 2);
        assert!(tasks["data"][0]["assigned_bot"].is_string());

        let posted = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/swarms/{swarm_id}/messages"),
                json!({"from": bot.id, "topic": "status", "message": "wave one running"}),
            ))
            .await
            .unwrap();
        assert_eq!(posted.status(), StatusCode::CREATED);
        let posted = wf_json(posted).await;
        assert_eq!(posted["data"]["kind"], "observation");

        let feed = app
            .clone()
            .oneshot(
                Request::get(format!("/api/swarms/{swarm_id}/messages"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let feed = wf_json(feed).await;
        assert_eq!(feed["data"].as_array().unwrap().len(), 1);

        let paused = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/swarms/{swarm_id}/pause"),
                json!({"reason": "hold"}),
            ))
            .await
            .unwrap();
        let paused = wf_json(paused).await;
        assert_eq!(paused["data"]["state"], "paused");

        let resumed = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/swarms/{swarm_id}/resume"),
                json!({}),
            ))
            .await
            .unwrap();
        let resumed = wf_json(resumed).await;
        assert_eq!(resumed["data"]["state"], "running");

        let cancelled = app
            .clone()
            .oneshot(wf_request(
                "POST",
                format!("/api/swarms/{swarm_id}/cancel"),
                json!({"reason": "stand down"}),
            ))
            .await
            .unwrap();
        let cancelled = wf_json(cancelled).await;
        assert_eq!(cancelled["data"]["state"], "cancelled");
        assert_eq!(cancelled["data"]["terminal_reason"], "stand down");

        let listed = app
            .oneshot(
                Request::get(format!("/api/swarms?goal_id={goal_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let listed = wf_json(listed).await;
        assert_eq!(listed["data"].as_array().unwrap().len(), 1);
        assert_eq!(listed["data"][0]["state"], "cancelled");
    }

    #[test]
    fn a_run_request_accepts_alpha_per_run_options_and_refuses_unwired_ones() {
        let accepted = requested_run_settings(&NewThreadRun {
            assistant_id: None,
            content: None,
            input: None,
            model: None,
            context: None,
            config: Some(json!({
                "configurable": {
                    "model_name": "m1",
                    "reasoning_effort": "high",
                }
            })),
            reasoning_effort: None,
            autonomous: Some(true),
            checkpoint: None,
            metadata: None,
        })
        .expect("the supported options are accepted");
        assert_eq!(accepted.model.as_deref(), Some("m1"));
        assert_eq!(accepted.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(accepted.autonomous, Some(true));

        let plan_mode = requested_run_settings(&NewThreadRun {
            assistant_id: None,
            content: None,
            input: None,
            model: None,
            context: None,
            config: Some(json!({"configurable": {"is_plan_mode": true}})),
            reasoning_effort: None,
            autonomous: None,
            checkpoint: None,
            metadata: None,
        });
        assert!(plan_mode.is_err());

        let replay = requested_run_settings(&NewThreadRun {
            assistant_id: None,
            content: None,
            input: None,
            model: None,
            context: None,
            config: None,
            reasoning_effort: None,
            autonomous: None,
            checkpoint: Some(json!({"id": "cp-1"})),
            metadata: None,
        });
        assert!(replay.is_err());
    }

    #[tokio::test]
    async fn the_inventory_reports_every_registry_and_never_claims_a_zero_it_did_not_read() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/intelligence/inventory")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap())
                .unwrap();
        let registries = body["registries"]
            .as_array()
            .expect("registries are listed");
        assert!(!registries.is_empty());
        let tools = registries
            .iter()
            .find(|registry| registry["registry"] == "tools")
            .expect("the tool registry is reported");
        assert_eq!(tools["count"], 0);
        let bots = registries
            .iter()
            .find(|registry| registry["registry"] == "bots")
            .expect("the bot registry is reported");
        assert_eq!(bots["count"], 0);
        assert_eq!(bots["health"], "degraded");
        for registry in registries {
            if registry["count"].is_null() {
                assert_eq!(
                    registry["health"], "unavailable",
                    "an unreadable registry must not claim to be healthy"
                );
            }
        }
    }

    #[tokio::test]
    async fn the_github_webhook_verifies_its_signature_and_narrows_its_events() {
        use hmac::{Hmac, KeyInit, Mac};
        use sha2::Sha256;
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.webhooks.secret = Some(phoenix_security::Secret::new("shared-secret"));
        config.webhooks.events = vec!["pull_request".to_string()];
        config.providers.push(phoenix_config::ProviderConfig {
            id: "webhook-test".into(),
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "webhook-test-model".into(),
            provider: "webhook-test".into(),
            model: "webhook-test-model".into(),
            ..Default::default()
        });
        config.default_model = Some("webhook-test-model".into());
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store, config, models, tools);

        let payload = serde_json::json!({
            "action": "opened",
            "repository": {"full_name": "acme/widgets"},
            "pull_request": {"number": 7, "title": "Fix the parser", "body": "It broke."},
        })
        .to_string();
        let sign = |body: &str| {
            let mut mac = Hmac::<Sha256>::new_from_slice(b"shared-secret").unwrap();
            mac.update(body.as_bytes());
            format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
        };

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/webhooks/github")
                    .header("x-github-event", "pull_request")
                    .header("x-hub-signature-256", "sha256=00")
                    .body(Body::from(payload.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/webhooks/github")
                    .header("x-github-event", "issue")
                    .header("x-hub-signature-256", sign(&payload))
                    .body(Body::from(payload.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["started"], false);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/webhooks/github")
                    .header("x-github-event", "pull_request")
                    .header("x-github-delivery", "7bfa2aac-4ef3-4bdb-8a4b-4fc320ef0422")
                    .header("x-hub-signature-256", sign(&payload))
                    .body(Body::from(payload.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["started"], true);
        assert!(body["thread_id"].as_str().is_some());

        let response = app
            .oneshot(
                Request::post("/api/webhooks/github")
                    .header("x-github-event", "pull_request")
                    .header("x-github-delivery", "7bfa2aac-4ef3-4bdb-8a4b-4fc320ef0422")
                    .header("x-hub-signature-256", sign(&payload))
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["accepted"], true);
        assert_eq!(body["started"], false);
    }

    #[tokio::test]
    async fn the_projection_measures_the_plan_and_the_lint_refuses_an_unusable_one() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[PathBuf::from(directory.path())], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/goals")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"Project the plan"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let goal: Value = serde_json::from_slice(&body).unwrap();
        let goal_id = goal["id"].as_str().unwrap();

        for payload in [
            r#"{"title":"Read the sources","acceptance":"the sources are read"}"#,
            r#"{"title":"Write the fix"}"#,
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::post(format!("/api/goals/{goal_id}/tasks"))
                        .header("content-type", "application/json")
                        .body(Body::from(payload.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::CREATED);
        }

        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/goals/{goal_id}/projection"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["projection"]["task_count"], 2);
        assert_eq!(body["refused"], true);
        let lint = body["lint"].as_array().expect("the lint is reported");
        assert!(lint.iter().any(|finding| {
            finding["message"]
                .as_str()
                .unwrap_or_default()
                .contains("acceptance criteria")
        }));
    }

    #[tokio::test]
    async fn subagent_batches_are_created_observed_and_completed() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/subagents/batches")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"prompts":["read the sources","write the fix"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let batch_id = body["data"]["id"].as_str().unwrap();
        assert_eq!(body["data"]["state"], "planning");

        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/subagents/batches/{batch_id}/tasks"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let tasks = body["data"].as_array().expect("tasks are listed");
        assert_eq!(tasks.len(), 2);
        let task_id = tasks[0]["id"].as_str().unwrap();

        for task in tasks.iter() {
            let id = task["id"].as_str().unwrap();
            let response = app
                .clone()
                .oneshot(
                    Request::patch(format!("/api/subagents/batches/{batch_id}/tasks/{id}"))
                        .header("content-type", "application/json")
                        .body(Body::from(r#"{"state":"completed","result":"done"}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
        let _ = task_id;
        let response = app
            .clone()
            .oneshot(
                Request::get("/api/subagents/batches")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let batches = body["data"].as_array().expect("batches are listed");
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0]["state"], "completed");
        assert_eq!(batches[0]["completed"], 2);
    }

    #[tokio::test]
    async fn a_war_room_records_contributions_until_the_quorum_is_met() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let config = Config::default();
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        let response = app
            .clone()
            .oneshot(
                Request::post("/api/war-rooms")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"question":"should we ship this?","policy":"any"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let room_id = body["data"]["id"].as_str().unwrap();
        assert_eq!(body["data"]["state"], "open");

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/war-rooms/{room_id}/contributions"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"author":"a","stance":"supports","body":"the tests pass"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["agreed"], true);
        assert_eq!(body["room"]["state"], "closed");

        let response = app
            .oneshot(
                Request::get(format!("/api/war-rooms/{room_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["tally"]["supports"], 1);
        assert_eq!(body["contributions"].as_array().unwrap().len(), 1);
    }
}
