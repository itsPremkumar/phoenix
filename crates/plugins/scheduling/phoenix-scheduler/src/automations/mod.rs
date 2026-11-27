#![allow(unused_imports, unused_variables, dead_code)]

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
    MAX_CONSECUTIVE_SCHEDULE_ERRORS, PREFLIGHT_CACHE_SECONDS, PREFLIGHT_FAILURE_CACHE_SECONDS,
};
pub use spec::{
    ExecutionSpec, SpecError, TurnExecutionPolicy, MAX_ALLOWED_CAPABILITIES, MAX_GOAL_BYTES,
    MAX_NO_RESULT_TEXT_BYTES, MAX_OUTPUT_INSTRUCTIONS_BYTES, MAX_REQUIRED_SKILLS,
    MAX_SUCCESS_CRITERIA, MAX_SUCCESS_CRITERIA_BYTES, SPEC_VERSION,
};

tokio::task_local! {
    pub static CURRENT_AUTOMATION: Option<String>;
}

pub async fn scope_current_automation<F, T>(job_id: Option<String>, future: F) -> T
where
    F: std::future::Future<Output = T>,
{
    CURRENT_AUTOMATION.scope(job_id, future).await
}

pub fn current_automation() -> Option<String> {
    CURRENT_AUTOMATION
        .try_with(|value| value.clone())
        .ok()
        .flatten()
}
