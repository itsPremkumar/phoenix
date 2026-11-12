//! Typed repositories over the brain agent's SurrealDB tables.
//!
//! Each repository owns one table family and takes a [`BrainStore`] handle
//! (the cheap-clone replacement for the old rusqlite connection pool).
//! Queries follow the house form: one SurrealQL string, values bound by
//! name, `check()` before `take()`, `Result<T, String>` out — the callers'
//! `anyhow` layers `.context()` the strings.
//!
//! Timestamps are stored as RFC 3339 text (the SQL layer's own encoding)
//! and converted at the repository boundary; rows carry their UUID in a
//! `record_id` column because SurrealDB reserves `id` for the record id.

pub mod analytics_event;
pub mod background_task;
pub mod channel_message;
pub mod cron;
pub mod decision_cache;
pub mod decision_stats;
pub mod feedback_ledger;
pub mod file;
pub mod message;
pub mod notify_queue;
pub mod pending_request;
pub mod plan_card;
pub mod project;
pub mod recent_paths;
pub mod session;
pub mod session_binding;
pub mod session_skills;
pub mod tool_execution;
pub mod turn_retrieval;
pub mod usage_ledger;

pub use analytics_event::AnalyticsEventRepository;
pub use background_task::{BackgroundTaskRepository, BackgroundTaskRow};
pub use channel_message::ChannelMessageRepository;
pub use cron::{CronJobRepository, CronJobRunRepository};
pub use decision_cache::DecisionCacheRepository;
pub use decision_stats::DecisionStatsRepository;
pub use feedback_ledger::FeedbackLedgerRepository;
pub use file::FileRepository;
pub use message::MessageRepository;
pub use notify_queue::NotifyQueueRepository;
pub use pending_request::PendingRequestRepository;
pub use plan_card::PlanCardRepository;
pub use project::ProjectRepository;
pub use recent_paths::RecentPathsRepository;
pub use session::{SessionListOptions, SessionRepository};
pub use session_binding::SessionBindingRepository;
pub use session_skills::SessionSkillsRepository;
pub use tool_execution::ToolExecutionRepository;
pub use turn_retrieval::TurnRetrievalRepository;
pub use usage_ledger::UsageLedgerRepository;

/// The decision-stats snapshot type `decisions::report` reads.
pub use decision_stats::DecisionStats;

use chrono::{DateTime, Utc};

/// Parse an RFC 3339 column; a malformed value degrades to "now" rather
/// than failing the whole read.
pub(crate) fn parse_time(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

/// Encode a timestamp column.
pub(crate) fn encode_time(t: DateTime<Utc>) -> String {
    t.to_rfc3339()
}
