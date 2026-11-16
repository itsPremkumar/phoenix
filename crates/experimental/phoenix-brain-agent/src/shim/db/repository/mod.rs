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

pub use decision_stats::DecisionStats;

use chrono::{DateTime, Utc};

pub(crate) fn parse_time(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

pub(crate) fn encode_time(t: DateTime<Utc>) -> String {
    t.to_rfc3339()
}
