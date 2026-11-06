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

/// E-batch modules (E1 cost ledger, E4 decision reuse, E5 delegation ladder).
/// TEMPORARY declaration home: `lib.rs` is owned by another agent this batch,
/// so the three `src/`-level modules are declared here with `#[path]` to keep
/// the crate compiling. FINAL WIRING (orchestrator): move these three `pub
/// mod` lines to `lib.rs` as `pub mod cost_ledger; pub mod decision_reuse;
/// pub mod delegation;`, DELETE this block, and update the
/// `crate::engine::cost_ledger|decision_reuse|delegation` references in
/// `engine/coordinator.rs`, `engine/eval.rs` and `storage/repository.rs` to
/// `crate::…`.
#[path = "../cost_ledger.rs"]
pub mod cost_ledger;
#[path = "../decision_reuse.rs"]
pub mod decision_reuse;
#[path = "../delegation.rs"]
pub mod delegation;
