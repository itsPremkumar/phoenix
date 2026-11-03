//! Phoenix automations: the persisted scheduler.
#![allow(unused_imports, unused_variables, dead_code)]
//!
//! An *automation* is a schedule, a payload and the state of its last run. The subsystem is
//! the Rust counterpart of OpenClaw 2.0's "Automations" surface: a job persists in SQLite,
//! the scheduler wakes it at the right moment, and every run is recorded.
//!
//! # What is here
//!
//! * [`cron`] â€” a self-contained cron parser with Vixie `OR` day semantics and croner-style
//!   `+` `AND` semantics.
//! * [`schedule`] â€” the three time-based schedule kinds: `at`, `every` and `cron`.
//! * [`job`] â€” the job, payload, session target, delivery mode and runtime state.
//! * [`service`] â€” the decision layer: arming, claiming, running, backoff and auto-disable.
//!
//! # What is deliberately not here
//!
//! The OpenClaw 2.0 reference also has `on-exit` and `stream` schedules and a `script`
//! payload. All three need a supervised, long-lived process tree or a JavaScript code-mode
//! executor that outlives a single turn. Phoenix's execution model is spawn-and-kill per
//! turn, so porting them would mean a different runtime, not a feature. They are recorded as
//! omissions in `docs/OPENCLAW_2_FEATURE_ANALYSIS.md`.
//!
//! # Safety properties
//!
//! * A job's tool allowlist can only narrow. The service never widens it.
//! * A job that fails ten times in a row is auto-disabled with the reason persisted, so a
//!   broken schedule cannot spin forever.
//! * A one-shot job removes itself only after a *successful* run; a failed one survives for
//!   inspection.
//! * A disabled job is never claimed.
//! * A webhook delivery must be an `https://` URL.

pub mod automations;
pub mod cron;
pub mod job;
pub mod outcome;
pub mod plugin;
pub mod router;
pub mod schedule;
pub mod service;
pub mod spec;

pub use plugin::AutomationPlugin;

pub use cron::{CronError, CronExpr};
pub use job::{
    AutoDisableReason, AutomationJob, AutomationRun, AutomationState, DeliveryMode, PacingBounds,
    Payload, RunStatus, SessionTarget,
};
pub use outcome::{decide_delivery, DeliveryDecision, DeliveryDisposition, StructuredOutcome};
pub use schedule::{Schedule, ScheduleError};
pub use service::{
    local_endpoints, probe_local_endpoint, AutomationError, AutomationExecutor, AutomationService,
    CreateAutomation, ExecutionOutcome, LocalEndpoint, Preflight, MAX_CONSECUTIVE_RUN_FAILURES,
    MAX_CONSECUTIVE_SCHEDULE_ERRORS, PREFLIGHT_CACHE_SECONDS,
};
pub use spec::{
    ExecutionSpec, SpecError, TurnExecutionPolicy, MAX_ALLOWED_CAPABILITIES, MAX_GOAL_BYTES,
    MAX_NO_RESULT_TEXT_BYTES, MAX_OUTPUT_INSTRUCTIONS_BYTES, MAX_REQUIRED_SKILLS,
    MAX_SUCCESS_CRITERIA, MAX_SUCCESS_CRITERIA_BYTES, SPEC_VERSION,
};

tokio::task_local! {
    /// The automation whose turn is currently running, if any.
    ///
    /// The `automation_manage` tool uses this to make a next-check proposal apply to the job
    /// that is actually running, and to nothing else. A turn that is not an automation has no
    /// current job, and a proposal is refused.
    pub static CURRENT_AUTOMATION: Option<String>;
}

/// Run a future with the current automation bound.
///
/// The scope restores the previous value when it ends, so a nested turn cannot inherit the
/// wrong job.
pub async fn scope_current_automation<F, T>(job_id: Option<String>, future: F) -> T
where
    F: std::future::Future<Output = T>,
{
    CURRENT_AUTOMATION.scope(job_id, future).await
}

/// The automation whose turn is currently running.
pub fn current_automation() -> Option<String> {
    CURRENT_AUTOMATION
        .try_with(|value| value.clone())
        .ok()
        .flatten()
}
