//! `phoenix-api-kernel` - the shared kernel of the Phoenix HTTP gateway.
//!
//! Owns the pieces every route family needs and nothing route-specific:
//! `AppState` (all 60+ fields and accessors), the auth service, ownership
//! helpers, the background-job dispatcher, the workflow executor, the
//! response contract (`api_error` / `phoenix_error`), the plugin-API route
//! seam (`PluginApiRoutes` / `Extras`) and the peer-discovery runtime.
//!
//! Split history: this code lived in `phoenix-api/src/lib.rs` verbatim until
//! the W0 kernel wave (PHOENIX_API_PLUGIN_SPLIT_PLAN.md) moved it here so the
//! route families can become separate crates that depend on the kernel -
//! never on `phoenix-api` itself.

#![allow(
    dead_code,
    unused_variables,
    unused_assignments,
    unreachable_patterns,
    deprecated,
    unused_imports
)]

pub mod auth;
pub mod background_jobs;
pub mod http_security;
pub mod ownership;
pub mod workflow_executor;

use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum::Router;
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::PhoenixError;
use phoenix_memory::MemoryService;
use phoenix_models::ModelRouter;
use phoenix_plugins::PluginStatus;
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::RwLock;

use crate::auth::AuthService;

/// Registries shared with the a2a and council route modules. The aliases
/// moved here with AppState; route modules re-export them at their old paths.
pub type CardRegistry = std::sync::Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;
pub type CouncilRegistry = std::sync::Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;

/// Discovery constants moved with the runtime; the parity module re-exports.
pub const DISCOVERY_PORT: u16 = 8743;
pub const MDNS_SERVICE_TYPE: &str = "_alpha._tcp.local.";

#[derive(Default)]
pub struct PeerDiscoveryRuntime {
    pub enabled: AtomicBool,
    pub running: AtomicBool,
    pub packets_received: AtomicU64,
    pub cards_persisted: AtomicU64,
    pub last_error: RwLock<Option<String>>,
    pub mdns_enabled: AtomicBool,
    pub mdns_running: AtomicBool,
    pub mdns_cards_persisted: AtomicU64,
    pub mdns_last_error: RwLock<Option<String>>,
}

impl PeerDiscoveryRuntime {
    pub fn snapshot(&self) -> Value {
        json!({
            "enabled": self.enabled.load(Ordering::Relaxed),
            "running": self.running.load(Ordering::Relaxed),
            "packets_received": self.packets_received.load(Ordering::Relaxed),
            "cards_persisted": self.cards_persisted.load(Ordering::Relaxed),
            "last_error": self.last_error.read().ok().and_then(|error| error.as_ref().cloned()),
            "port": DISCOVERY_PORT,
            "mode": "lifecycle-responder-and-on-demand-broadcast",
        })
    }

    pub fn set_error(&self, error: Option<String>) {
        if let Ok(mut last_error) = self.last_error.write() {
            *last_error = error;
        }
    }

    pub fn mdns_snapshot(&self) -> Value {
        let enabled = self.mdns_enabled.load(Ordering::Relaxed);
        json!({
            "available": true,
            "enabled": enabled,
            "running": self.mdns_running.load(Ordering::Relaxed),
            "cards_persisted": self.mdns_cards_persisted.load(Ordering::Relaxed),
            "service_type": MDNS_SERVICE_TYPE,
            "last_error": self.mdns_last_error.read().ok().and_then(|error| error.as_ref().cloned()),
        })
    }

    pub fn set_mdns_error(&self, error: Option<String>) {
        if let Ok(mut last_error) = self.mdns_last_error.write() {
            *last_error = error;
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub background_job_dispatcher: background_jobs::BackgroundJobDispatcher,
    pub background_job_queue_admission: std::sync::Arc<tokio::sync::Semaphore>,
    pub background_job_cancellations: std::sync::Arc<
        std::sync::Mutex<std::collections::HashMap<String, tokio_util::sync::CancellationToken>>,
    >,
    pub config: Config,
    pub agent: AgentRunner,
    pub tools: ToolRegistry,
    pub voice_tickets: phoenix_voice::VoiceTickets,
    pub vitals_sampler: std::sync::Arc<tokio::sync::Mutex<phoenix_vitals::Sampler>>,
    pub plugin_statuses: Vec<PluginStatus>,
    pub plugin_health_checker: Option<phoenix_plugins::PluginHealthChecker>,
    pub memory_plugin_available: bool,
    pub memory: MemoryService,
    pub channels: std::sync::Arc<tokio::sync::RwLock<phoenix_channels::ChannelManager>>,
    pub a2a_cards: CardRegistry,
    pub council_cases: CouncilRegistry,
    pub capability_ledger:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>>,
    pub memory_repository_injected: bool,
    pub artifact_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ArtifactRepository>>,
    pub file_intent_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::FileIntentRepository>>,
    pub plan_evolution_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::PlanEvolutionRepository>>,
    pub assessment_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AssessmentRepository>>,
    pub scope_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ScopeRepository>>,
    pub worktree_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::WorktreeRepository>>,
    pub session_snapshot_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SessionSnapshotRepository>>,
    pub provider_diagnostics_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ProviderDiagnosticsRepository>>,
    pub run_recovery_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RunRecoveryRepository>>,
    pub overnight_run_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::OvernightRunRepository>>,
    pub company_os_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CompanyOsRepository>>,
    pub conversation_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ConversationRepository>>,
    pub cross_session_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CrossSessionRepository>>,
    pub session_search_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SessionSearchRepository>>,
    pub context_window_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ContextWindowRepository>>,
    pub run_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository>>,
    pub routing_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RoutingRepository>>,
    pub task_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository>>,
    pub mcp_task_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::McpTaskRepository>>,
    pub war_room_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::WarRoomRepository>>,
    pub mcp_task_worker_available: bool,
    pub task_worker_available: bool,
    pub bot_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::BotRepository>>,
    pub delegation_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::DelegationRepository>>,
    pub swarm_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SwarmRepository>>,
    pub agent_message_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>>,
    pub bot_config_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::BotConfigRepository>>,
    pub managed_subagent_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ManagedSubagentRepository>>,
    pub goal_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::GoalRepository>>,
    pub goal_contract_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::GoalContractRepository>>,
    pub tool_ledger_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository>>,
    pub approval_repository:
        std::sync::Arc<dyn phoenix_storage_surrealdb::ApprovalRepository>,
    pub ownership_repository:
        std::sync::Arc<dyn phoenix_storage_surrealdb::OwnershipRepository>,
    pub usage_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::UsageRepository>>,
    pub audit_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AuditReadRepository>>,
    pub scheduled_job_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ScheduledJobRepository>>,
    pub cron_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CronRepository>>,
    pub notification_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::NotificationRepository>>,
    pub operations_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::OperationsRepository>>,
    pub repair_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RepairRepository>>,
    pub estop_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::EstopRepository>>,
    pub mod_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ModRepository>>,
    pub skill_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SkillRepository>>,
    pub assistant_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AssistantRepository>>,
    pub evolution_repository:
        std::sync::Arc<dyn phoenix_storage_surrealdb::EvolutionRepository>,
    pub capability_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityRepository>>,
    pub learning_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::LearningRepository>>,
    pub workflow_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::WorkflowRepository>>,
    pub group_graph_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>>,
    pub project_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ProjectRepository>>,
    pub proactive_candidate_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository>>,
    pub peer_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::PeerRepository>>,
    pub peer_discovery_runtime:
        std::sync::Arc<PeerDiscoveryRuntime>,
    pub peer_agent_turn_admission: std::sync::Arc<tokio::sync::Mutex<usize>>,
    pub subagent_batch_recovery_notify: std::sync::Arc<tokio::sync::Notify>,
    pub health_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::StorageHealthRepository>>,
    pub scorecard_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ScorecardRepository>>,
    pub autopilot: Option<std::sync::Arc<phoenix_orchestrator::goal_engine::GoalEngine>>,
    pub models: ModelRouter,
    pub auth: AuthService,
    pub automations: phoenix_scheduler::automations::AutomationService,
    pub capture: Option<std::sync::Arc<dyn phoenix_models::CaptureSink>>,
    pub letta: Option<phoenix_memory::letta::LettaService>,
    pub graph: Option<std::sync::Arc<phoenix_graph_engine::GraphEngine>>,
    /// Drives `/api/workflows` runs to terminal states by executing the graph
    /// against real tools and agent turns. `None` = ledger-only behavior.
    pub workflow_executor:
        Option<std::sync::Arc<crate::workflow_executor::WorkflowExecutor>>,
}

impl AppState {
    pub fn company_os(
        &self,
    ) -> Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CompanyOsRepository>> {
        self.company_os_repository.clone()
    }

    pub fn tasks(
        &self,
    ) -> Option<std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository>> {
        self.task_repository.clone()
    }

    pub async fn database_health(&self) -> phoenix_core::Result<()> {
        match self.health_repository.as_ref() {
            Some(repository) => repository.health_check().await,
            None => self.store.health_check().await,
        }
    }

    pub fn scheduler(&self) -> phoenix_scheduler::Scheduler {
        let config = phoenix_scheduler::SchedulerConfig {
            max_parallel_jobs: self.config.scheduler.max_parallel_jobs.max(1),
            catch_up_missed: self.config.scheduler.catch_up_missed,
            catch_up_grace_seconds: self.config.scheduler.catch_up_grace_seconds,
            inactivity_timeout_seconds: self.config.scheduler.inactivity_timeout_seconds,
            tick_seconds: self.config.scheduler.tick_seconds.max(5),
        };
        match self.scheduled_job_repository.clone() {
            Some(repository) => phoenix_scheduler::Scheduler::with_repository(repository, config),
            None => phoenix_scheduler::Scheduler::new(self.store.clone(), config),
        }
    }

    pub fn session_token(&self, headers: &HeaderMap) -> Option<String> {
        if let Some(cookie) = self.cookie_value(headers, self.auth.cookie_name()) {
            if !cookie.is_empty() {
                return Some(cookie);
            }
        }
        headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    pub fn context_windows(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::ContextWindowRepository> {
        self.context_window_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn cross_sessions(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::CrossSessionRepository> {
        self.cross_session_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn bots(&self) -> std::sync::Arc<dyn phoenix_storage_surrealdb::BotRepository> {
        self.bot_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn swarms(&self) -> std::sync::Arc<dyn phoenix_storage_surrealdb::SwarmRepository> {
        self.swarm_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn agent_messages(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository> {
        self.agent_message_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn bot_config(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::BotConfigRepository> {
        self.bot_config_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn bot_service(&self) -> std::sync::Arc<phoenix_bot::BotService> {
        let repository = std::sync::Arc::new(
            phoenix_bot::SurrealBotStore::new(self.bots())
                .with_config(self.bot_config())
                .with_messages(self.agent_messages()),
        );
        std::sync::Arc::new(phoenix_bot::BotService::new(repository))
    }

    pub fn managed_subagents(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::ManagedSubagentRepository> {
        self.managed_subagent_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn audit_events(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::AuditReadRepository> {
        self.audit_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn operations_repository(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::OperationsRepository> {
        self.operations_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn repair_repository(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::RepairRepository> {
        self.repair_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn estop_repository(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::EstopRepository> {
        self.estop_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn mods(&self) -> std::sync::Arc<dyn phoenix_storage_surrealdb::ModRepository> {
        self.mod_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn skills(&self) -> std::sync::Arc<dyn phoenix_storage_surrealdb::SkillRepository> {
        self.skill_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn assistants(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::AssistantRepository> {
        self.assistant_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn capabilities(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityRepository> {
        self.capability_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn learning(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::LearningRepository> {
        self.learning_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn workflows(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::WorkflowRepository> {
        self.workflow_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn group_graph(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository> {
        self.group_graph_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.store.clone()))
    }

    pub fn groups(
        &self,
    ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository> {
        self.group_graph()
    }

    fn cookie_value(&self, headers: &HeaderMap, name: &str) -> Option<String> {
        let raw = headers.get(header::COOKIE)?.to_str().ok()?;
        for part in raw.split(';') {
            let part = part.trim();
            if let Some(value) = part.strip_prefix(name) {
                if let Some(value) = value.strip_prefix('=') {
                    return Some(value.trim().to_string());
                }
            }
        }
        None
    }
}

#[derive(Clone)]
pub struct ScopedAppState(pub AppState);

impl Deref for ScopedAppState {
    type Target = AppState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl ScopedAppState {
    fn tasks(&self) -> std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository> {
        self.0
            .task_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(self.0.store.clone()))
    }
}

impl FromRequestParts<AppState> for ScopedAppState {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let principal = parts
            .extensions
            .get::<Principal>()
            .cloned()
            .unwrap_or_else(Principal::anonymous);
        let owner = memory_owner_for_principal(&principal);
        let mut scoped = state.clone();
        scoped.memory = state.memory.for_owner(&owner);
        if let Some(repository) = state.swarm_repository.as_ref() {
            scoped.swarm_repository = Some(repository.scoped_to(&owner));
        }
        if let Some(repository) = state.task_repository.as_ref() {
            scoped.task_repository = Some(repository.scoped_to(&owner));
        }
        if let Some(repository) = state.mcp_task_repository.as_ref() {
            scoped.mcp_task_repository = Some(repository.scoped_to(&owner));
        }
        if let Some(repository) = state.bot_repository.as_ref() {
            scoped.bot_repository = Some(repository.scoped_to(&owner));
        }
        if let Some(ledger) = state.capability_ledger.as_ref() {
            scoped.capability_ledger = Some(ledger.scoped_to(&owner));
        }
        Ok(ScopedAppState(scoped))
    }
}

pub fn memory_owner_for_principal(principal: &Principal) -> String {
    phoenix_agent::runs_surface::owner_scope_for_principal(principal)
}

impl FromRequestParts<AppState> for Principal {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(parts
            .extensions
            .get::<Principal>()
            .cloned()
            .unwrap_or_else(Principal::anonymous))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RequireAuth;

impl<S: Send + Sync> FromRequestParts<S> for RequireAuth {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let principal = parts.extensions.get::<Principal>();
        match principal {
            Some(principal) if principal.is_authenticated() => Ok(RequireAuth),
            _ => Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "authentication required"})),
            )
                .into_response()),
        }
    }
}

#[derive(Clone, Default)]
pub struct Extras {
    pub capability_ledger: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>>,
    pub plugin_routes: Vec<PluginApiRoutes>,
    pub plugin_health_checker: Option<phoenix_plugins::PluginHealthChecker>,
    pub automations: Option<phoenix_scheduler::automations::AutomationService>,
    pub capture: Option<std::sync::Arc<dyn phoenix_models::CaptureSink>>,
    pub letta: Option<phoenix_memory::letta::LettaService>,
    pub graph: Option<std::sync::Arc<phoenix_graph_engine::GraphEngine>>,
    pub workflow_executor:
        Option<std::sync::Arc<crate::workflow_executor::WorkflowExecutor>>,
    /// The parity HTTP surface (phoenix-api-parity). The host wires it here so
    /// it composes INSIDE the auth/security layer stack in `router_with_extras`
    /// — never merge it onto the finished router, that skips the layers.
    pub parity_routes: Option<axum::Router<AppState>>,
    pub memory_service: Option<std::sync::Arc<MemoryService>>,
    pub memory_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository>>,
    pub conversation_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ConversationRepository>>,
    pub cross_session_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CrossSessionRepository>>,
    pub session_search_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SessionSearchRepository>>,
    pub context_window_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ContextWindowRepository>>,
    pub run_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository>>,
    pub routing_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RoutingRepository>>,
    pub bot_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::BotRepository>>,
    pub delegation_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::DelegationRepository>>,
    pub swarm_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SwarmRepository>>,
    pub agent_message_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>>,
    pub bot_config_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::BotConfigRepository>>,
    pub managed_subagent_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ManagedSubagentRepository>>,
    pub task_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository>>,
    pub mcp_task_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::McpTaskRepository>>,
    pub war_room_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::WarRoomRepository>>,
    pub mcp_task_worker_available: bool,
    pub task_worker_available: bool,
    pub goal_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::GoalRepository>>,
    pub goal_contract_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::GoalContractRepository>>,
    pub tool_ledger_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository>>,
    pub approval_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ApprovalRepository>>,
    pub identity_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::IdentityRepository>>,
    pub ownership_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::OwnershipRepository>>,
    pub usage_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::UsageRepository>>,
    pub audit_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AuditReadRepository>>,
    pub durable: Option<phoenix_durable_api::DurableState>,
    pub scheduled_job_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ScheduledJobRepository>>,
    pub cron_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CronRepository>>,
    pub notification_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::NotificationRepository>>,
    pub operations_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::OperationsRepository>>,
    pub repair_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RepairRepository>>,
    pub estop_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::EstopRepository>>,
    pub mod_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ModRepository>>,
    pub skill_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SkillRepository>>,
    pub assistant_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AssistantRepository>>,
    pub evolution_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::EvolutionRepository>>,
    pub capability_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityRepository>>,
    pub learning_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::LearningRepository>>,
    pub workflow_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::WorkflowRepository>>,
    pub group_graph_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>>,
    pub project_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ProjectRepository>>,
    pub proactive_candidate_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository>>,
    pub peer_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::PeerRepository>>,
    pub health_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::StorageHealthRepository>>,
    pub scorecard_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ScorecardRepository>>,
    pub autopilot: Option<std::sync::Arc<phoenix_orchestrator::goal_engine::GoalEngine>>,
    pub artifact_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ArtifactRepository>>,
    pub file_intent_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::FileIntentRepository>>,
    pub plan_evolution_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::PlanEvolutionRepository>>,
    pub assessment_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::AssessmentRepository>>,
    pub scope_repository: Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ScopeRepository>>,
    pub worktree_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::WorktreeRepository>>,
    pub session_snapshot_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::SessionSnapshotRepository>>,
    pub provider_diagnostics_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::ProviderDiagnosticsRepository>>,
    pub run_recovery_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::RunRecoveryRepository>>,
    pub overnight_run_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::OvernightRunRepository>>,
    pub company_os_repository:
        Option<std::sync::Arc<dyn phoenix_storage_surrealdb::CompanyOsRepository>>,
}

#[derive(Clone)]
pub struct PluginApiRoutes {
    // Public so host call sites can build middleware layers around `router`
    // and nest by `namespace`. Accessor methods below remain for callers that
    // prefer them; Rust allows a field and a method with the same name.
    pub plugin_id: String,
    pub namespace: String,
    pub router: Router,
}

impl PluginApiRoutes {
    pub fn new(
        plugin_id: impl Into<String>,
        namespace: impl Into<String>,
        router: Router,
    ) -> Result<Self, String> {
        let plugin_id = plugin_id.into();
        if !phoenix_plugins::is_valid_plugin_id(&plugin_id) {
            return Err(format!("invalid plugin API contribution id `{plugin_id}`"));
        }
        let namespace = namespace.into();
        let namespace_ok = namespace.starts_with("/api/plugins/")
            && namespace.len() <= 256
            && !namespace.ends_with('/')
            && !namespace.contains("//")
            && namespace.split('/').skip(1).all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || byte == b'-'
                            || byte == b'_'
                            || byte == b'.'
                    })
            });
        if !namespace_ok {
            return Err(format!("invalid plugin API namespace `{namespace}`"));
        }
        Ok(Self {
            plugin_id,
            namespace,
            router,
        })
    }

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn from_contribution(
        contribution: phoenix_plugins::ApiRouteContribution,
    ) -> Result<Self, String> {
        let router = contribution.downcast_router::<Router>().ok_or_else(|| {
            format!(
                "plugin {} contributed an unsupported router type for namespace {}",
                contribution.plugin_id(),
                contribution.namespace(),
            )
        })?;
        Self::new(
            contribution.plugin_id(),
            contribution.namespace(),
            (*router).clone(),
        )
    }
}

impl Extras {
    pub fn register_plugin_routes(&mut self, routes: PluginApiRoutes) -> Result<(), String> {
        if routes.plugin_id == "phoenix.durable" {
            return Err("plugin id phoenix.durable is reserved by the durable API adapter".into());
        }
        if routes.namespace == "/api/durable" || routes.namespace.starts_with("/api/durable/") {
            return Err("API namespace /api/durable is reserved by the durable API adapter".into());
        }
        if self
            .plugin_routes
            .iter()
            .any(|existing| existing.plugin_id == routes.plugin_id)
        {
            return Err(format!(
                "plugin {} already contributed API routes",
                routes.plugin_id
            ));
        }
        if let Some(existing) = self.plugin_routes.iter().find(|existing| {
            routes.namespace == existing.namespace
                || routes
                    .namespace
                    .starts_with(&format!("{}/", existing.namespace))
                || existing
                    .namespace
                    .starts_with(&format!("{}/", routes.namespace))
        }) {
            return Err(format!(
                "plugin {} namespace `{}` overlaps plugin {} namespace `{}`",
                routes.plugin_id, routes.namespace, existing.plugin_id, existing.namespace
            ));
        }
        self.plugin_routes.push(routes);
        Ok(())
    }
}

pub fn phoenix_error(error: PhoenixError) -> Response {
    if let PhoenixError::RateLimited { retry_after_ms, .. } = &error {
        let retry_after = retry_after_ms.saturating_add(999) / 1_000;
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({"detail": error.public_message()})),
        )
            .into_response();
    }
    let status = match error {
        PhoenixError::Invalid(_) | PhoenixError::UnsupportedCapability { .. } => {
            StatusCode::BAD_REQUEST
        }
        PhoenixError::NotFound { .. } => StatusCode::NOT_FOUND,
        PhoenixError::PermissionDenied(_) | PhoenixError::ApprovalRequired { .. } => {
            StatusCode::FORBIDDEN
        }
        PhoenixError::Conflict(_) => StatusCode::CONFLICT,
        PhoenixError::BudgetExhausted(_) => StatusCode::TOO_MANY_REQUESTS,
        PhoenixError::Config(_) | PhoenixError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        PhoenixError::Provider { .. } | PhoenixError::Timeout(_) => StatusCode::BAD_GATEWAY,
        PhoenixError::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, error.public_message())
}

pub fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({"detail":detail.into()}))).into_response()
}

/// Error response shape used by route-family handlers: `{"error": message}`.
/// Distinct from `api_error`, which emits `{"detail": ...}` for the main API.
pub fn api_error_json(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": message.into()}))).into_response()
}
