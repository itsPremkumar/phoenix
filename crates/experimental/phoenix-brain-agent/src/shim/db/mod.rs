pub mod models;
pub mod repository;
pub mod schema;
pub mod store;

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

pub type Pool = BrainStore;

static GLOBAL_POOL: std::sync::LazyLock<Option<BrainStore>> = std::sync::LazyLock::new(|| {
    let path = crate::shim::memory::store::memory_dir().join("brain.surrealdb");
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

pub fn global_pool() -> Option<BrainStore> {
    GLOBAL_POOL.clone()
}
