//! The brain agent's datastore — SurrealDB, per the house rule that
//! SurrealDB is the only database.
//!
//! This module replaces the upstream OpenCrabs SQLite layer. It is NOT a
//! verbatim port: the upstream `rusqlite` pool, interact closures and SQL
//! strings are gone. Persistence runs on the SurrealDB 4 engine through the
//! embedded SurrealKV store (one datastore directory per profile, where
//! `memory/memory.db` used to live), reached with a direct `any::connect`
//! the same way `phoenix-durable-storage` reaches its own separate
//! datastore — the brain's datastore is not Phoenix's platform datastore,
//! so it carries no Phoenix schema and no Phoenix engine marker.
//!
//! Wave 1 (this module): goal state, the session service's direct SQL
//! statements, and the chunk vector search all run on SurrealDB, and the
//! `brain_*` schema for the memory engine is defined.
//!
//! Wave 2a (this module now): the typed repository layer the services
//! consume — `SessionRepository`, `ProjectRepository`, `FileRepository`,
//! `MessageRepository` and the append-only `UsageLedgerRepository` — over
//! the same datastore. Remaining for later waves: the other repositories
//! the crate references (analytics, feedback ledger, tool execution,
//! recent paths, turn retrieval, plan cards, session skills, decision
//! cache, notify queue, cron jobs, channel messages), the `crate::memory`
//! engine surface, and the rest of `shim/memory`'s SQLite/llama files.

pub mod models;
pub mod repository;
pub mod schema;
pub mod store;

/// The `crate::db::database::global_pool` path some callers use.
pub mod database {
    pub use super::global_pool;
}

pub use models::{CronJob, CronJobPatch, CronJobRun, File, GoalState, Message, Project, Session};
pub use repository::{
    AnalyticsEventRepository, BackgroundTaskRepository, BackgroundTaskRow, ChannelMessageRepository,
    CronJobRepository, CronJobRunRepository, DecisionCacheRepository, DecisionStatsRepository,
    FeedbackLedgerRepository, FileRepository, MessageRepository, NotifyQueueRepository,
    PendingRequestRepository, PlanCardRepository, ProjectRepository, RecentPathsRepository,
    SessionBindingRepository, SessionListOptions, SessionRepository, SessionSkillsRepository,
    ToolExecutionRepository, TurnRetrievalRepository, UsageLedgerRepository,
};
pub use store::BrainStore;

/// The store handle the services share. The upstream `Pool` was a rusqlite
/// connection pool; the SurrealDB engine handle is cheap to clone, so the
/// pool collapses into the store itself.
pub type Pool = BrainStore;

static GLOBAL_POOL: std::sync::LazyLock<Option<BrainStore>> = std::sync::LazyLock::new(|| {
    // The profile's own datastore, where `memory/memory.db` used to live.
    let path = crate::shim::memory::store::memory_dir().join("brain.surrealdb");
    // LazyLock init can happen inside a tokio worker; SurrealDB's embedded
    // open must not block_on there, so run it on its own current-thread
    // runtime (the same trick `SurrealEngine::open` uses for its stack).
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("brain datastore runtime");
        let _ = tx.send(runtime.block_on(BrainStore::open(&path)));
    });
    let opened = rx
        .recv()
        .expect("brain datastore worker")
        .map_err(|e| tracing::warn!("brain datastore unavailable: {e}"));
    opened.ok()
});

/// The process-wide shared store, opened on first use against the active
/// profile's datastore directory. `None` before the datastore is usable —
/// callers treat that as "no durability target", not an error.
pub fn global_pool() -> Option<BrainStore> {
    GLOBAL_POOL.clone()
}
