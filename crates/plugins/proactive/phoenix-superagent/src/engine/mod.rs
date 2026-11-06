//! Phoenix Superagent Engine Subsystem.

pub mod automerge;
pub mod coordinator;
pub mod cron_source;
pub mod dispatch;
pub mod eval;
pub mod feishu;
pub mod fs_watch_source;
pub mod github;
pub mod github_source;
pub mod gitlab_source;
pub mod intake;
pub mod notices;
pub mod runtime;
pub mod slack_source;
pub mod source_runner;
pub mod watchdog;
pub mod webhook_source;
pub mod worker;
pub mod worktree;

pub use automerge::{AutoMergeValidator, AutoMergeVerdict, PullRequestMetadata};
pub use coordinator::{AssignmentExecutor, SuperagentCoordinator};
pub use dispatch::SlotManager;
pub use eval::{Assessor, DefaultAssessor, EvalEngine, LlmAssessor, ModelAssessorFn};
pub use feishu::{FeishuConfig, FeishuSource};
pub use github::{GitHubConfig, GitHubSource};
pub use intake::{IntakeOutcome, TriggerIntake};
pub use notices::EventNoticeDispatcher;
pub use watchdog::{TrackedJob, WatchdogSupervisor};
pub use worktree::WorktreeManager;
