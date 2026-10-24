//! One-engine composition for Phoenix's SurrealDB repositories.
//!
//! Opening each adapter independently is easy to get wrong: callers can end up with
//! different namespaces, databases, or even different local paths in one process.
//! This composition opens the schema exactly once and builds every currently
//! available adapter over that same engine. Owner-aware repositories are bound to
//! the supplied owner at construction time.
//!
//! This does not make the whole Phoenix server SurrealDB-ready by itself. The CLI
//! serve path still has concrete SQLite dependencies; it must keep its startup gate
//! until those dependencies and the remaining API routes have parity.

use std::sync::Arc;

use phoenix_storage::{
    ApprovalRepository, AuditReadRepository, AutomationRepository, ContextWindowRepository,
    ConversationRepository, DelegationRepository, GoalContractRepository, GoalRepository,
    IdentityRepository, MemoryRepository, OwnershipRepository, RoutingRepository, RunRepository,
    ScheduledJobRepository, ScorecardRepository, SessionSearchRepository, TaskRepository,
    ToolLedgerRepository, UsageRepository,
};

use crate::{
    SurrealApprovalRepository, SurrealAuditRepository, SurrealAutomationRepository, SurrealConfig,
    SurrealContextWindowRepository, SurrealConversationRepository, SurrealCoreStore,
    SurrealDelegationRepository, SurrealEngine, SurrealGoalContractRepository,
    SurrealGoalRepository, SurrealIdentityRepository, SurrealMemoryStore, SurrealResult,
    SurrealRoutingRepository, SurrealRunRepository, SurrealScheduledJobRepository,
    SurrealScorecardRepository, SurrealSessionSearchRepository, SurrealTaskRepository,
    SurrealToolLedgerRepository, SurrealUsageRepository,
};

/// Repository adapters that share one opened SurrealDB engine.
#[derive(Clone)]
pub struct SurrealRepositories {
    /// The common database engine, useful for native SurrealQL and database features.
    pub engine: SurrealEngine,
    /// The transactional storage facade used by the typed repositories.
    pub core: SurrealCoreStore,
    /// Native memory and graph API, including SurrealDB-specific hybrid retrieval.
    pub memory_store: SurrealMemoryStore,
    /// Backend-neutral, owner-bound memory repository for existing Phoenix services.
    pub memory: Arc<dyn MemoryRepository>,
    /// Owner-bound conversation persistence.
    pub conversations: Arc<dyn ConversationRepository>,
    /// Owner-bound FULLTEXT/BM25 search over the conversation transcript.
    pub session_search: Arc<dyn SessionSearchRepository>,
    /// Context-window persistence.
    pub context_windows: Arc<dyn ContextWindowRepository>,
    /// Owner-bound run persistence.
    pub runs: Arc<dyn RunRepository>,
    /// Owner-bound task persistence.
    pub tasks: Arc<dyn TaskRepository>,
    /// Owner-bound routing decision persistence.
    pub routing: Arc<dyn RoutingRepository>,
    /// Owner-bound goal loop persistence.
    pub goals: Arc<dyn GoalRepository>,
    /// Owner-bound delegation route audit: one row per delegated task, recording
    /// the backend that resolved it, the route the child ran on, and how it settled.
    pub delegations: Arc<dyn DelegationRepository>,
    /// Owner-bound turn scorecards: the self-review verdict and efficacy scores
    /// the review fork files after each reviewed turn.
    pub scorecards: Arc<dyn ScorecardRepository>,
    /// Owner-bound goal-integrity persistence.
    pub goal_contracts: Arc<dyn GoalContractRepository>,
    /// Owner-bound tool invocation ledger.
    pub tool_ledger: Arc<dyn ToolLedgerRepository>,
    /// Owner-bound approval persistence.
    pub approvals: Arc<dyn ApprovalRepository>,
    /// Cursor-addressable audit event reads from the same engine.
    pub audit: Arc<dyn AuditReadRepository>,
    /// Scheduled jobs and their at-most-once occurrence ledger.
    pub scheduled_jobs: Arc<dyn ScheduledJobRepository>,
    /// Owner-bound provider usage journal and run accounting.
    pub usage: Arc<dyn UsageRepository>,
    /// Identity and ownership use the same database and schema.
    pub identity: Arc<dyn IdentityRepository>,
    /// Ownership view from the same identity adapter.
    pub ownership: Arc<dyn OwnershipRepository>,
    /// Automation persistence over the same engine. The repository's contract accepts
    /// owner ids per row/query rather than binding one owner at construction.
    pub automations: Arc<dyn AutomationRepository>,
}

impl SurrealRepositories {
    /// Open the configured database, apply its schema, and bind owner-aware adapters.
    pub async fn open(config: &SurrealConfig, owner_id: impl Into<String>) -> SurrealResult<Self> {
        let engine = SurrealEngine::open(config).await?;
        Ok(Self::from_engine(engine, owner_id))
    }

    /// Open a fresh in-memory database for tests and ephemeral local operation.
    pub async fn open_in_memory(owner_id: impl Into<String>) -> SurrealResult<Self> {
        let engine = SurrealEngine::open_in_memory().await?;
        Ok(Self::from_engine(engine, owner_id))
    }

    /// Compose all currently implemented adapters over an already-open engine.
    pub fn from_engine(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        let owner_id = owner_id.into();
        let core = SurrealCoreStore::new(engine.clone());
        let memory_store = SurrealMemoryStore::new(engine.clone());
        let identity_adapter = SurrealIdentityRepository::new(engine.clone());

        Self {
            engine: engine.clone(),
            core: core.clone(),
            memory_store: memory_store.clone(),
            memory: memory_store.scoped_to(&owner_id),
            conversations: Arc::new(SurrealConversationRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            session_search: Arc::new(SurrealSessionSearchRepository::new(engine.clone(), owner_id.clone())),
            context_windows: Arc::new(SurrealContextWindowRepository::new(engine.clone())),
            runs: Arc::new(SurrealRunRepository::new(core.clone(), owner_id.clone())),
            tasks: Arc::new(SurrealTaskRepository::new(core.clone(), owner_id.clone())),
            routing: Arc::new(SurrealRoutingRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            goals: Arc::new(SurrealGoalRepository::new(core.clone(), owner_id.clone())),
            delegations: Arc::new(SurrealDelegationRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            scorecards: Arc::new(SurrealScorecardRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            goal_contracts: Arc::new(SurrealGoalContractRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            tool_ledger: Arc::new(SurrealToolLedgerRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            approvals: Arc::new(SurrealApprovalRepository::new(core.clone(), owner_id.clone())),
            audit: Arc::new(SurrealAuditRepository::new(core.clone())),
            scheduled_jobs: Arc::new(SurrealScheduledJobRepository::new(engine.clone())),
            usage: Arc::new(SurrealUsageRepository::new(core, owner_id)),
            identity: Arc::new(identity_adapter.clone()),
            ownership: Arc::new(identity_adapter),
            automations: Arc::new(SurrealAutomationRepository::new(engine)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage::MemoryRecordFilter;

    #[tokio::test]
    async fn in_memory_composition_opens_one_schema_and_binds_memory_owner() {
        let repositories = SurrealRepositories::open_in_memory("owner-a")
            .await
            .expect("repositories open over one in-memory database");

        let records = repositories
            .memory
            .list_memory_records(&MemoryRecordFilter::default(), 10)
            .await
            .expect("owner-bound memory repository can query its schema");
        assert!(records.is_empty());

        // The native and generic memory interfaces intentionally share the same engine.
        let native = repositories
            .memory_store
            .list("owner-a", "default", 10)
            .await
            .expect("native memory interface can query the same schema");
        assert!(native.is_empty());

        // Assert the adapters remain usable through their backend-neutral contracts.
        let _runs: Arc<dyn RunRepository> = repositories.runs.clone();
        let _tasks: Arc<dyn TaskRepository> = repositories.tasks.clone();
        let _usage: Arc<dyn UsageRepository> = repositories.usage.clone();
        let _identity: Arc<dyn IdentityRepository> = repositories.identity.clone();
    }
}
