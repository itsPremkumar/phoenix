pub use crate::core_records::*;
pub use crate::memory_types::{MemoryRow, PendingMemoryProposalRow};
use crate::repositories::common::storage_error;
use crate::*;
use phoenix_core::PhoenixError;

fn unavailable<T, E: From<PhoenixError>>(operation: &str) -> std::result::Result<T, E> {
    Err(PhoenixError::Unavailable(format!(
        "SurrealDB facade operation {operation} is not yet exposed by a typed repository"
    ))
    .into())
}

fn parse_key<T: std::str::FromStr>(raw: &str) -> phoenix_core::Result<T>
where
    T::Err: std::fmt::Display,
{
    raw.parse()
        .map_err(|error| PhoenixError::Invalid(format!("invalid record identifier: {error}")))
}

// One shared body for the per-repository `scoped_to` forwarders that every trait
// impl re-declared identically. The expansion is exactly the body it replaces.
macro_rules! forward_scoped_to {
    ($field:ident, $trait:path) => {
        fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn $trait> {
            self.repositories.$field.scoped_to(owner_id)
        }
    };
}

#[derive(Clone)]
pub struct Repositories {
    /// The underlying engine, exposed for administrative operations that are
    /// not domain repositories (durability barriers, retention pruning).
    pub engine: phoenix_surreal_engine::SurrealEngine,
    pub autopilot: std::sync::Arc<dyn crate::autopilot::AutopilotRepository>,
    pub batches: std::sync::Arc<dyn crate::batches::BatchRepository>,
    pub board: std::sync::Arc<dyn crate::BoardRepository>,
    pub effects: std::sync::Arc<dyn crate::effects::EffectsRepository>,
    pub jobs: std::sync::Arc<dyn crate::contracts::JobRepository>,
    pub agent_messages: std::sync::Arc<dyn crate::AgentMessageRepository>,
    pub approvals: std::sync::Arc<dyn crate::ApprovalRepository>,
    pub artifacts: std::sync::Arc<dyn crate::ArtifactRepository>,
    pub assessments: std::sync::Arc<dyn crate::AssessmentRepository>,
    pub assistants: std::sync::Arc<dyn crate::AssistantRepository>,
    pub audit: std::sync::Arc<dyn crate::AuditReadRepository>,
    pub automations: std::sync::Arc<dyn crate::AutomationRepository>,
    pub bot_config: std::sync::Arc<dyn crate::BotConfigRepository>,
    pub bots: std::sync::Arc<dyn crate::BotRepository>,
    pub capability_ledger: std::sync::Arc<dyn crate::CapabilityLedger>,
    pub capabilities: std::sync::Arc<dyn crate::CapabilityRepository>,
    pub company_os: std::sync::Arc<dyn crate::CompanyOsRepository>,
    pub context_windows: std::sync::Arc<dyn crate::ContextWindowRepository>,
    pub conversations: std::sync::Arc<dyn crate::ConversationRepository>,
    pub cron: std::sync::Arc<dyn crate::CronRepository>,
    pub cross_session: std::sync::Arc<dyn crate::CrossSessionRepository>,
    pub desktop: std::sync::Arc<dyn crate::DesktopRepository>,
    pub estops: std::sync::Arc<dyn crate::EstopRepository>,
    pub evolution: std::sync::Arc<dyn crate::EvolutionRepository>,
    pub experts: std::sync::Arc<dyn crate::ExpertRepository>,
    pub file_intents: std::sync::Arc<dyn crate::FileIntentRepository>,
    pub goal_contracts: std::sync::Arc<dyn crate::GoalContractRepository>,
    pub goals: std::sync::Arc<dyn crate::GoalRepository>,
    pub group_graph: std::sync::Arc<dyn crate::GroupGraphRepository>,
    pub identity: std::sync::Arc<dyn crate::IdentityRepository>,
    pub learning: std::sync::Arc<dyn crate::LearningRepository>,
    pub managed_subagents: std::sync::Arc<dyn crate::ManagedSubagentRepository>,
    pub mcp_tasks: std::sync::Arc<dyn crate::McpTaskRepository>,
    pub memory: std::sync::Arc<dyn crate::MemoryRepository>,
    pub mods: std::sync::Arc<dyn crate::ModRepository>,
    pub notifications: std::sync::Arc<dyn crate::NotificationRepository>,
    pub operations: std::sync::Arc<dyn crate::OperationsRepository>,
    pub overnight_runs: std::sync::Arc<dyn crate::OvernightRunRepository>,
    pub ownership: std::sync::Arc<dyn crate::OwnershipRepository>,
    pub peers: std::sync::Arc<dyn crate::PeerRepository>,
    pub plan_evolution: std::sync::Arc<dyn crate::PlanEvolutionRepository>,
    pub proactive_candidates: std::sync::Arc<dyn crate::ProactiveCandidateRepository>,
    pub projects: std::sync::Arc<dyn crate::ProjectRepository>,
    pub provider_diagnostics: std::sync::Arc<dyn crate::ProviderDiagnosticsRepository>,
    pub repair: std::sync::Arc<dyn crate::RepairRepository>,
    pub routing: std::sync::Arc<dyn crate::RoutingRepository>,
    pub run_recovery: std::sync::Arc<dyn crate::RunRecoveryRepository>,
    pub runtime_config: std::sync::Arc<dyn crate::RuntimeConfigRepository>,
    pub runs: std::sync::Arc<dyn crate::RunRepository>,
    pub scheduled_jobs: std::sync::Arc<dyn crate::ScheduledJobRepository>,
    pub scopes: std::sync::Arc<dyn crate::ScopeRepository>,
    pub scorecards: std::sync::Arc<dyn crate::ScorecardRepository>,
    pub session_search: std::sync::Arc<dyn crate::SessionSearchRepository>,
    pub session_snapshots: std::sync::Arc<dyn crate::SessionSnapshotRepository>,
    pub skills: std::sync::Arc<dyn crate::SkillRepository>,
    pub health: std::sync::Arc<dyn crate::StorageHealthRepository>,
    pub swarms: std::sync::Arc<dyn crate::SwarmRepository>,
    pub tasks: std::sync::Arc<dyn crate::TaskRepository>,
    pub tool_ledger: std::sync::Arc<dyn crate::ToolLedgerRepository>,
    pub unification: std::sync::Arc<crate::SurrealUnificationRepository>,
    pub usage: std::sync::Arc<dyn crate::UsageRepository>,
    pub war_rooms: std::sync::Arc<dyn crate::WarRoomRepository>,
    pub workflows: std::sync::Arc<dyn crate::WorkflowRepository>,
    pub worktrees: std::sync::Arc<dyn crate::WorktreeRepository>,
}

impl Repositories {
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            engine: self.engine.clone(),
            autopilot: self.autopilot.scoped_to(owner_id),
            batches: self.batches.scoped_to(owner_id),
            board: self.board.clone(),
            effects: self.effects.scoped_to(owner_id),
            jobs: self.jobs.scoped_to(owner_id),
            agent_messages: self.agent_messages.scoped_to(owner_id),
            approvals: self.approvals.scoped_to(owner_id),
            artifacts: self.artifacts.scoped_to(owner_id),
            assessments: self.assessments.scoped_to(owner_id),
            assistants: self.assistants.scoped_to(owner_id),
            audit: self.audit.clone(),
            automations: self.automations.clone(),
            bot_config: self.bot_config.scoped_to(owner_id),
            bots: self.bots.scoped_to(owner_id),
            capability_ledger: self.capability_ledger.scoped_to(owner_id),
            capabilities: self.capabilities.clone(),
            company_os: self.company_os.clone(),
            context_windows: self.context_windows.clone(),
            conversations: self.conversations.scoped_to(owner_id),
            cron: self.cron.scoped_to(owner_id),
            cross_session: self.cross_session.scoped_to(owner_id),
            desktop: self.desktop.scoped_to(owner_id),
            estops: self.estops.clone(),
            evolution: self.evolution.scoped_to(owner_id),
            experts: self.experts.clone(),
            file_intents: self.file_intents.scoped_to(owner_id),
            goal_contracts: self.goal_contracts.scoped_to(owner_id),
            goals: self.goals.scoped_to(owner_id),
            group_graph: std::sync::Arc::new(crate::SurrealGroupGraphRepository::new(
                self.engine.clone(),
                owner_id,
            )),
            identity: self.identity.clone(),
            learning: self.learning.clone(),
            managed_subagents: self.managed_subagents.scoped_to(owner_id),
            mcp_tasks: self.mcp_tasks.scoped_to(owner_id),
            memory: self.memory.scoped_to(owner_id),
            mods: self.mods.clone(),
            notifications: self.notifications.scoped_to(owner_id),
            operations: self.operations.clone(),
            overnight_runs: self.overnight_runs.scoped_to(owner_id),
            ownership: self.ownership.clone(),
            peers: self.peers.scoped_to(owner_id),
            plan_evolution: self.plan_evolution.scoped_to(owner_id),
            proactive_candidates: self.proactive_candidates.clone(),
            projects: self.projects.scoped_to(owner_id),
            provider_diagnostics: self.provider_diagnostics.scoped_to(owner_id),
            repair: self.repair.clone(),
            routing: self.routing.scoped_to(owner_id),
            run_recovery: self.run_recovery.scoped_to(owner_id),
            runtime_config: self.runtime_config.clone(),
            runs: self.runs.scoped_to(owner_id),
            scheduled_jobs: self.scheduled_jobs.clone(),
            scopes: self.scopes.scoped_to(owner_id),
            scorecards: self.scorecards.scoped_to(owner_id),
            session_search: self.session_search.scoped_to(owner_id),
            session_snapshots: self.session_snapshots.scoped_to(owner_id),
            skills: self.skills.clone(),
            health: self.health.scoped_to(owner_id),
            swarms: self.swarms.scoped_to(owner_id),
            tasks: self.tasks.scoped_to(owner_id),
            tool_ledger: self.tool_ledger.scoped_to(owner_id),
            unification: self.unification.clone(),
            usage: self.usage.scoped_to(owner_id),
            war_rooms: self.war_rooms.clone(),
            workflows: self.workflows.clone(),
            worktrees: self.worktrees.scoped_to(owner_id),
        }
    }
}

#[derive(Clone)]
pub struct Store {
    repositories: std::sync::Arc<Repositories>,
    owner_id: String,
}

// Per-domain fragments of the facade. Each declares inherent `impl Store`
// methods and/or repository trait impls; together they preserve the exact
// public API of the former single-file store.rs.
mod artifacts_brain;
mod automation;
mod bots_agents;
mod desktop;
mod groups;
mod identity_auth;
mod memory;
mod ops_channels;
mod proactive;
mod projects;
mod sessions_context;
mod skills_learning;
mod swarms;
mod tasks_goals;
mod threads_runs;

pub use ops_channels::ChannelMessageDraft;
pub use swarms::SwarmPlanApproval;
pub use threads_runs::ToolApprovalSpec;

impl Store {
    pub fn from_repositories(repositories: Repositories) -> Self {
        Self::from_repositories_for_owner(repositories, crate::LOCAL_OWNER_SCOPE)
    }
    pub fn from_repositories_for_owner(
        repositories: Repositories,
        owner_id: impl Into<String>,
    ) -> Self {
        Self {
            repositories: std::sync::Arc::new(repositories),
            owner_id: owner_id.into(),
        }
    }
    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }
    pub fn repositories(&self) -> &Repositories {
        &self.repositories
    }
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            repositories: std::sync::Arc::new(self.repositories.scoped_to(owner_id)),
            owner_id: owner_id.into(),
        }
    }
    pub fn new_at_version(_path: &std::path::Path, _version: i64) -> phoenix_core::Result<Self> {
        unavailable("new_at_version")
    }
    pub fn new(path: &std::path::Path) -> phoenix_core::Result<Self> {
        if path.is_file() {
            return Err(phoenix_core::PhoenixError::Unavailable(format!(
                "Store::new cannot open a legacy file database at {}; open SurrealRepositories and use store_for_owner instead",
                path.display()
            )));
        }
        let open_fut = async {
            let repos = if path.as_os_str().is_empty() || path == std::path::Path::new(":memory:") {
                // No embedded engine exists: an "in-memory" request is served
                // by one isolated database on the external test service, and
                // fails closed when that service is not configured.
                crate::SurrealRepositories::open_isolated(crate::LOCAL_OWNER_SCOPE)
                    .await
                    .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?
            } else {
                let cfg = crate::config::SurrealConfig {
                    endpoint: crate::config::SurrealEndpoint::Local {
                        path: path.to_path_buf(),
                    },
                    namespace: "phoenix".into(),
                    database: "phoenix".into(),
                    username: None,
                    password: None,
                    tuning: Default::default(),
                };
                crate::SurrealRepositories::open(&cfg, crate::LOCAL_OWNER_SCOPE)
                    .await
                    .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?
            };
            Ok(repos.store_for_owner(crate::LOCAL_OWNER_SCOPE))
        };
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
                tokio::task::block_in_place(|| handle.block_on(open_fut))
            } else {
                std::thread::scope(|s| {
                    s.spawn(|| {
                        let rt = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?;
                        rt.block_on(open_fut)
                    })
                    .join()
                    .map_err(|_| {
                        phoenix_core::PhoenixError::Internal(
                            "Store::new helper thread panicked".into(),
                        )
                    })?
                })
            }
        } else {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?;
            rt.block_on(open_fut)
        }
    }
    pub async fn health_check(&self) -> phoenix_core::Result<()> {
        self.repositories.health.health_check().await
    }
    /// Generic SQL passthrough is intentionally unavailable: SurrealDB is a
    /// typed store, and accepting arbitrary statements would bypass owner
    /// scoping. Use a typed method instead. In particular, `PRAGMA
    /// wal_checkpoint(...)` is SQLite syntax — call `checkpoint_database()`.
    pub async fn execute_statement(&self, sql: &str) -> phoenix_core::Result<usize> {
        if sql.to_ascii_lowercase().contains("wal_checkpoint") {
            return Err(PhoenixError::Invalid(
                "`PRAGMA wal_checkpoint(...)` is SQLite syntax; call Store::checkpoint_database() \
                 for a real SurrealDB durability barrier"
                    .into(),
            ));
        }
        unavailable("execute_statement")
    }

    /// Real SurrealDB durability barrier (see `SurrealEngine::checkpoint`).
    pub async fn checkpoint_database(
        &self,
    ) -> phoenix_core::Result<phoenix_surreal_engine::CheckpointReport> {
        self.repositories
            .engine
            .checkpoint()
            .await
            .map_err(storage_error)
    }

    /// Owner-scoped retention pruning for the high-volume append-only tables.
    /// Retention windows come from `PHOENIX_RETENTION_EVENT_DAYS` /
    /// `PHOENIX_RETENTION_MESSAGE_DAYS` (defaults 90 / 365 days).
    pub async fn prune_expired_events(
        &self,
    ) -> phoenix_core::Result<phoenix_surreal_engine::PruneReport> {
        self.repositories
            .engine
            .prune_expired(
                &self.owner_id,
                phoenix_surreal_engine::RetentionPolicy::default(),
                10_000,
            )
            .await
            .map_err(storage_error)
    }
    pub async fn schema_version(&self) -> phoenix_core::Result<i64> {
        unavailable("schema_version")
    }
    pub async fn vacuum_into(&self, _target: &std::path::Path) -> phoenix_core::Result<()> {
        unavailable("vacuum_into")
    }
    pub async fn kv_get(&self, key: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.identity.kv_get(key).await
    }
    pub async fn kv_set(&self, key: &str, value: &str) -> phoenix_core::Result<()> {
        self.repositories.identity.kv_set(key, value).await
    }
    pub async fn kv_del(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.identity.kv_del(key).await
    }
}
