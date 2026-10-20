//! The automations service: the scheduler's decision layer.
//!
//! The service owns the rules the reference calls out as safety properties:
//!
//! * a job that fails repeatedly is **auto-disabled** with the reason recorded, so a broken
//!   schedule cannot spin forever;
//! * a one-shot job deletes itself after a *successful* run, and survives a failed one so an
//!   operator can inspect it;
//! * a job's tool allowlist can only narrow, never widen;
//! * a job that is disabled is never claimed.
//!
//! The service never executes anything itself. It hands a claimed job to an
//! [`AutomationExecutor`], which the host (the CLI, the server) provides.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use phoenix_core::{AutomationId, PhoenixError, ThreadId};
use phoenix_storage::{AutomationRow, AutomationRunRow, Store};
use serde::{Deserialize, Serialize};

use crate::job::{
    AutomationJob, AutomationRun, AutomationState, DeliveryMode, Payload, RunStatus,
    SessionTarget, MAX_AGENT_TIMEOUT_SECONDS, MAX_ARGV_ENTRIES, MAX_ARGV_ENTRY_BYTES,
    MAX_COMMAND_TIMEOUT_SECONDS, MAX_NAME_BYTES, MAX_OUTPUT_BYTES, MAX_PAYLOAD_TEXT_BYTES,
    MAX_TOOL_ALLOWLIST,
};
use crate::schedule::{Schedule, ScheduleError};

/// The number of consecutive run failures after which a recurring job is auto-disabled.
///
/// This is the reference's threshold: run failures get more room than schedule errors
/// because provider and network failures are usually transient.
pub const MAX_CONSECUTIVE_RUN_FAILURES: u32 = 10;

/// The number of consecutive schedule-computation failures after which a job is auto-disabled.
pub const MAX_CONSECUTIVE_SCHEDULE_ERRORS: u32 = 3;

/// How many automations may run at the same time.
///
/// A scheduled turn can take minutes, so running the claimed jobs one after another would
/// delay every other schedule. The bound keeps a burst of due jobs from opening an unbounded
/// number of provider calls.
pub const MAX_CONCURRENT_RUNS: usize = 4;

/// The backoff applied between a failure and the next attempt, in seconds.
///
/// The delay grows with the failure streak and is capped, so a broken job retries a bounded
/// number of times and then stops.
pub const MAX_FAILURE_BACKOFF_SECONDS: i64 = 3600;

/// Errors raised by the automations service.
#[derive(Debug, thiserror::Error)]
pub enum AutomationError {
    #[error("automation `{0}` does not exist")]
    NotFound(String),
    #[error(transparent)]
    Invalid(#[from] PhoenixError),
    #[error(transparent)]
    Schedule(#[from] ScheduleError),
    #[error("a job name must be 1..={MAX_NAME_BYTES} bytes")]
    InvalidName,
    #[error("a payload is invalid: {0}")]
    InvalidPayload(String),
    #[error("an automation may use at most {MAX_TOOL_ALLOWLIST} tools")]
    TooManyTools,
    #[error("an automation cannot use the tool `{0}`")]
    UnknownTool(String),
    #[error("a webhook delivery needs an https:// URL")]
    InvalidWebhook,
    #[error("the automation service is not configured with a store")]
    NoStore,
}

/// The result type of the automations service.
pub type Result<T> = std::result::Result<T, AutomationError>;

/// A request to create an automation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateAutomation {
    /// The operator-facing name.
    pub name: String,
    /// When the job fires.
    pub schedule: Schedule,
    /// What the job does.
    pub payload: Payload,
    /// Where the job's work happens.
    pub session_target: SessionTarget,
    /// The thread a `main` or `custom` job is bound to.
    pub thread_id: Option<String>,
    /// The tools the job may use.
    #[serde(default)]
    pub tools: Vec<String>,
    /// The model override for an agent turn.
    #[serde(default)]
    pub model: Option<String>,
    /// How a completed run is delivered.
    #[serde(default)]
    pub delivery: DeliveryMode,
    /// The webhook a run result is posted to.
    #[serde(default)]
    pub delivery_url: Option<String>,
    /// Keep a one-shot job after a successful run.
    #[serde(default)]
    pub keep_after_run: bool,
    /// The owning account.
    #[serde(default)]
    pub owner_id: Option<String>,
}

/// The outcome of one execution of an automation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionOutcome {
    /// The status of the run.
    pub status: RunStatus,
    /// The bounded output of the run.
    pub output: Option<String>,
    /// The error of a failed run.
    pub error: Option<String>,
}

impl ExecutionOutcome {
    pub fn ok(output: impl Into<String>) -> Self {
        Self {
            status: RunStatus::Ok,
            output: Some(output.into()),
            error: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            status: RunStatus::Error,
            output: None,
            error: Some(message),
        }
    }

    pub fn skipped(reason: impl Into<String>) -> Self {
        Self {
            status: RunStatus::Skipped,
            output: None,
            error: Some(reason.into()),
        }
    }
}

/// Executes one automation.
///
/// The host implements this: the CLI and the server run an agent turn or a command with the
/// job's own tool policy and report what happened.
#[async_trait::async_trait]
pub trait AutomationExecutor: Send + Sync {
    /// Run one job and report the outcome.
    async fn execute(&self, job: &AutomationJob) -> ExecutionOutcome;
}

/// The automations service.
#[derive(Clone)]
pub struct AutomationService {
    store: Arc<Store>,
    executor: Option<Arc<dyn AutomationExecutor>>,
}

impl AutomationService {
    /// Build a service that only manages jobs; it cannot run them.
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            executor: None,
        }
    }

    /// Attach the executor that runs jobs.
    pub fn with_executor(mut self, executor: Arc<dyn AutomationExecutor>) -> Self {
        self.executor = Some(executor);
        self
    }

    /// The underlying store.
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// Create a job.
    ///
    /// The job is validated before it is stored: the schedule must be computable, the payload
    /// must be bounded, and a webhook delivery must point at an https URL.
    pub async fn create(&self, request: CreateAutomation) -> Result<AutomationJob> {
        let mut job = AutomationJob::new(
            request.name.clone(),
            request.schedule.clone(),
            request.payload.clone(),
            request.session_target.clone(),
            request.owner_id.clone(),
        );
        job.thread_id = request.thread_id.clone();
        job.tools = request.tools.clone();
        job.model = request.model.clone();
        job.delivery = request.delivery;
        job.delivery_url = request.delivery_url.clone();
        job.keep_after_run = request.keep_after_run;

        validate_job(&job)?;
        job.schedule.validate()?;

        // A job that cannot be scheduled is stored disabled with the reason recorded, rather
        // than silently disappearing. The operator can fix it and re-enable it.
        match job.schedule.next_after(Utc::now()) {
            Ok(Some(next)) => job.state.next_run_at = Some(next.to_rfc3339()),
            Ok(None) => {
                job.enabled = false;
                job.state.auto_disabled = Some(crate::job::AutoDisableReason::ScheduleErrors);
                job.state.auto_disabled_at = Some(Utc::now().to_rfc3339());
            }
            Err(_) => {
                job.enabled = false;
                job.state.auto_disabled = Some(crate::job::AutoDisableReason::ScheduleErrors);
                job.state.auto_disabled_at = Some(Utc::now().to_rfc3339());
            }
        }

        let row = job_to_row(&job)?;
        self.store.insert_automation(&row).await?;
        Ok(job)
    }

    /// Fetch one job.
    pub async fn get(&self, id: &str) -> Result<Option<AutomationJob>> {
        let row = self.store.get_automation(id).await?;
        row.map(|row| row_to_job(&row)).transpose()
    }

    /// List jobs.
    pub async fn list(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
    ) -> Result<Vec<AutomationJob>> {
        let rows = self.store.list_automations(owner, include_disabled, 500).await?;
        rows.into_iter().map(|row| row_to_job(&row)).collect()
    }

    /// Change a job's definition and re-arm its schedule.
    pub async fn update(&self, job: &AutomationJob) -> Result<AutomationJob> {
        validate_job(job)?;
        job.schedule.validate()?;
        let mut updated = job.clone();
        updated.updated_at = Utc::now().to_rfc3339();
        updated.state.next_run_at = match updated.schedule.next_after(Utc::now())? {
            Some(next) => Some(next.to_rfc3339()),
            None => None,
        };
        // A job that an operator re-armed is trusted again: the failure streak is cleared so
        // the new definition gets a clean run.
        updated.state.consecutive_errors = 0;
        updated.state.schedule_error_count = 0;
        updated.state.auto_disabled = None;
        updated.state.auto_disabled_at = None;
        let row = job_to_row(&updated)?;
        self.store.update_automation(&row).await?;
        Ok(updated)
    }

    /// Enable or disable a job.
    ///
    /// Enabling clears the recorded auto-disable reason and the failure streak, so the job
    /// starts again from a clean slate.
    pub async fn set_enabled(&self, id: &str, enabled: bool) -> Result<AutomationJob> {
        let Some(mut job) = self.get(id).await? else {
            return Err(AutomationError::NotFound(id.to_string()));
        };
        job.enabled = enabled;
        if enabled {
            job.state.consecutive_errors = 0;
            job.state.schedule_error_count = 0;
            job.state.auto_disabled = None;
            job.state.auto_disabled_at = None;
            job.state.next_run_at = match job.schedule.next_after(Utc::now())? {
                Some(next) => Some(next.to_rfc3339()),
                None => None,
            };
        } else {
            job.state.next_run_at = None;
        }
        job.updated_at = Utc::now().to_rfc3339();
        let row = job_to_row(&job)?;
        self.store.update_automation(&row).await?;
        Ok(job)
    }

    /// Delete a job and its run history.
    pub async fn remove(&self, id: &str) -> Result<bool> {
        Ok(self.store.delete_automation(id).await?)
    }

    /// List a job's recorded runs, newest first.
    pub async fn runs(&self, id: &str, limit: usize) -> Result<Vec<AutomationRun>> {
        let rows = self.store.list_automation_runs(id, limit).await?;
        Ok(rows.into_iter().map(|row| run_row_to_run(&row)).collect())
    }

    /// List every recorded run, newest first.
    pub async fn recent_runs(&self, limit: usize) -> Result<Vec<AutomationRun>> {
        let rows = self.store.list_automation_runs_recent(limit).await?;
        Ok(rows.into_iter().map(|row| run_row_to_run(&row)).collect())
    }

    /// Claim the jobs that are due and run them.
    ///
    /// The claimed jobs run with a bounded concurrency, so one slow turn does not hold up
    /// every other schedule. Returns the jobs that were claimed. A job with no executor
    /// attached is claimed and recorded as skipped, so the schedule keeps moving.
    pub async fn run_due(&self, now: DateTime<Utc>) -> Result<Vec<AutomationJob>> {
        let rows = self
            .store
            .claim_due_automations(&now.to_rfc3339(), 32)
            .await?;
        let mut jobs = Vec::with_capacity(rows.len());
        for row in rows {
            jobs.push(row_to_job(&row)?);
        }
        if jobs.is_empty() {
            return Ok(jobs);
        }
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_RUNS));
        let mut running = tokio::task::JoinSet::new();
        let claimed = jobs.len();
        for job in jobs {
            let service = self.clone();
            let permit = permits.clone();
            running.spawn(async move {
                let _permit = permit.acquire_owned().await.ok();
                let result = service.run_job(&job, "scheduled").await;
                (job, result)
            });
        }
        let mut ran = Vec::with_capacity(claimed);
        while let Some(joined) = running.join_next().await {
            match joined {
                Ok((job, Ok(_))) => ran.push(job),
                Ok((_, Err(error))) => {
                    tracing::warn!(%error, "an automation run failed")
                }
                Err(error) => tracing::error!(%error, "an automation run panicked"),
            }
        }
        Ok(ran)
    }

    /// Run one job now, regardless of its schedule.
    pub async fn run_now(&self, id: &str) -> Result<Option<AutomationRun>> {
        let Some(job) = self.get(id).await? else {
            return Ok(None);
        };
        Ok(Some(self.run_job(&job, "manual").await?))
    }

    /// Run one job and record the outcome.
    pub async fn run_job(&self, job: &AutomationJob, trigger: &str) -> Result<AutomationRun> {
        let started_at = Utc::now();
        let run_id = format!("run_{}", uuid_like());
        let outcome = match &self.executor {
            Some(executor) => executor.execute(job).await,
            None => ExecutionOutcome::skipped("no automation executor is attached"),
        };
        let finished_at = Utc::now();
        let duration_ms = (finished_at - started_at).num_milliseconds().max(0);
        let output = outcome.output.as_deref().map(|value| {
            let mut value = value.to_string();
            if value.len() > MAX_OUTPUT_BYTES {
                value.truncate(MAX_OUTPUT_BYTES);
                value.push_str("\n[truncated]");
            }
            value
        });
        let run = AutomationRun {
            id: run_id.clone(),
            job_id: job.id.clone(),
            status: outcome.status,
            trigger: trigger.to_string(),
            started_at: started_at.to_rfc3339(),
            finished_at: Some(finished_at.to_rfc3339()),
            duration_ms: Some(duration_ms),
            output,
            error: outcome.error,
        };
        self.store
            .insert_automation_run(&AutomationRunRow {
                id: run.id.clone(),
                job_id: run.job_id.clone(),
                status: run.status.as_str().to_string(),
                trigger: run.trigger.clone(),
                started_at: run.started_at.clone(),
                finished_at: run.finished_at.clone(),
                duration_ms: run.duration_ms,
                output: run.output.clone(),
                error: run.error.clone(),
            })
            .await?;
        self.apply_outcome(job, &run).await?;
        Ok(run)
    }

    /// Fold a run's outcome back into the job's state and re-arm the schedule.
    async fn apply_outcome(&self, job: &AutomationJob, run: &AutomationRun) -> Result<()> {
        let mut updated = job.clone();
        updated.state.last_run_at = Some(run.started_at.clone());
        updated.state.last_status = Some(run.status);
        updated.state.last_duration_ms = run.duration_ms;
        updated.state.last_output = run.output.clone();
        updated.state.last_error = run.error.clone();

        match run.status {
            RunStatus::Ok => {
                updated.state.consecutive_errors = 0;
                updated.state.consecutive_skipped = 0;
                updated.state.schedule_error_count = 0;
            }
            RunStatus::Error => {
                updated.state.consecutive_errors = updated.state.consecutive_errors.saturating_add(1);
                updated.state.consecutive_skipped = 0;
            }
            RunStatus::Skipped => {
                updated.state.consecutive_skipped = updated.state.consecutive_skipped.saturating_add(1);
            }
        }

        // A one-shot job removes itself after a successful run unless the operator asked to
        // keep it. A failed one-shot stays, so the failure can be inspected.
        let is_one_shot = matches!(job.schedule, Schedule::At { .. });
        if is_one_shot && run.status == RunStatus::Ok && !job.keep_after_run {
            self.store.delete_automation(&job.id).await?;
            return Ok(());
        }

        // A recurring job that keeps failing is disabled rather than retried forever.
        if matches!(job.schedule, Schedule::Every { .. } | Schedule::Cron { .. })
            && updated.state.consecutive_errors >= MAX_CONSECUTIVE_RUN_FAILURES
            && updated.enabled
        {
            updated.enabled = false;
            updated.state.auto_disabled = Some(crate::job::AutoDisableReason::ConsecutiveFailures);
            updated.state.auto_disabled_at = Some(Utc::now().to_rfc3339());
            updated.state.next_run_at = None;
        } else if updated.enabled {
            updated.state.next_run_at = match updated.schedule.next_after(Utc::now()) {
                Ok(Some(next)) => Some(next.to_rfc3339()),
                _ => None,
            };
        }

        updated.updated_at = Utc::now().to_rfc3339();
        let row = job_to_row(&updated)?;
        self.store.update_automation(&row).await?;
        Ok(())
    }

    /// The delay before the next attempt of a job that just failed.
    pub fn failure_backoff(&self, consecutive_errors: u32) -> Duration {
        let exponent = consecutive_errors.min(10);
        let seconds = 30i64.saturating_mul(2i64.saturating_pow(exponent));
        Duration::seconds(seconds.min(MAX_FAILURE_BACKOFF_SECONDS))
    }
}

/// Validate a job's definition.
pub fn validate_job(job: &AutomationJob) -> Result<()> {
    let name = job.name.trim();
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return Err(AutomationError::InvalidName);
    }
    if job.tools.len() > MAX_TOOL_ALLOWLIST {
        return Err(AutomationError::TooManyTools);
    }
    for tool in &job.tools {
        let tool = tool.trim();
        if tool.is_empty() || tool.len() > 128 {
            return Err(AutomationError::UnknownTool(tool.to_string()));
        }
    }
    match &job.payload {
        Payload::SystemEvent { text } => {
            if text.trim().is_empty() || text.len() > MAX_PAYLOAD_TEXT_BYTES {
                return Err(AutomationError::InvalidPayload(
                    "a system event must be 1..=32768 bytes".into(),
                ));
            }
        }
        Payload::AgentMessage {
            message,
            timeout_seconds,
            ..
        } => {
            if message.trim().is_empty() || message.len() > MAX_PAYLOAD_TEXT_BYTES {
                return Err(AutomationError::InvalidPayload(
                    "an agent message must be 1..=32768 bytes".into(),
                ));
            }
            if let Some(seconds) = timeout_seconds {
                if *seconds == 0 || *seconds > MAX_AGENT_TIMEOUT_SECONDS {
                    return Err(AutomationError::InvalidPayload(format!(
                        "an agent timeout must be 1..={MAX_AGENT_TIMEOUT_SECONDS} seconds"
                    )));
                }
            }
        }
        Payload::Command {
            argv,
            env,
            timeout_seconds,
            max_output_bytes,
            ..
        } => {
            if argv.is_empty() || argv.len() > MAX_ARGV_ENTRIES {
                return Err(AutomationError::InvalidPayload(format!(
                    "a command must have 1..={MAX_ARGV_ENTRIES} argv entries"
                )));
            }
            for entry in argv {
                if entry.trim().is_empty() || entry.len() > MAX_ARGV_ENTRY_BYTES {
                    return Err(AutomationError::InvalidPayload(
                        "a command argv entry must be 1..=4096 bytes".into(),
                    ));
                }
            }
            if env.len() > 64 {
                return Err(AutomationError::InvalidPayload(
                    "a command may set at most 64 environment variables".into(),
                ));
            }
            if let Some(seconds) = timeout_seconds {
                if *seconds == 0 || *seconds > MAX_COMMAND_TIMEOUT_SECONDS {
                    return Err(AutomationError::InvalidPayload(format!(
                        "a command timeout must be 1..={MAX_COMMAND_TIMEOUT_SECONDS} seconds"
                    )));
                }
            }
            if let Some(bytes) = max_output_bytes {
                if *bytes == 0 || *bytes > MAX_OUTPUT_BYTES {
                    return Err(AutomationError::InvalidPayload(format!(
                        "a command output limit must be 1..={MAX_OUTPUT_BYTES} bytes"
                    )));
                }
            }
        }
    }
    if job.delivery == DeliveryMode::Webhook {
        let Some(url) = job.delivery_url.as_deref() else {
            return Err(AutomationError::InvalidWebhook);
        };
        if !url.starts_with("https://") {
            return Err(AutomationError::InvalidWebhook);
        }
    }
    Ok(())
}

/// Convert a job into its persisted row.
pub fn job_to_row(job: &AutomationJob) -> Result<AutomationRow> {
    let schedule_json = serde_json::to_string(&job.schedule)
        .map_err(|error| AutomationError::Invalid(PhoenixError::Internal(error.to_string())))?;
    let payload_json = serde_json::to_string(&job.payload)
        .map_err(|error| AutomationError::Invalid(PhoenixError::Internal(error.to_string())))?;
    let state_json = serde_json::to_string(&job.state)
        .map_err(|error| AutomationError::Invalid(PhoenixError::Internal(error.to_string())))?;
    Ok(AutomationRow {
        id: job.id.clone(),
        name: job.name.clone(),
        schedule_json,
        payload_json,
        session_target: job.session_target.as_str().to_string(),
        thread_id: job.thread_id.clone(),
        enabled: job.enabled,
        keep_after_run: job.keep_after_run,
        tools: job.tools.join(","),
        model: job.model.clone(),
        delivery: job.delivery.as_str().to_string(),
        delivery_url: job.delivery_url.clone(),
        owner_id: job.owner_id.clone(),
        state_json,
        next_run_at: job.state.next_run_at.clone(),
        last_run_at: job.state.last_run_at.clone(),
        last_status: job.state.last_status.map(|status| status.as_str().to_string()),
        consecutive_errors: job.state.consecutive_errors as i64,
        created_at: job.created_at.clone(),
        updated_at: job.updated_at.clone(),
    })
}

/// Convert a persisted row back into a job.
pub fn row_to_job(row: &AutomationRow) -> Result<AutomationJob> {
    let schedule: Schedule = serde_json::from_str(&row.schedule_json).map_err(|error| {
        AutomationError::Invalid(PhoenixError::Storage(format!(
            "automation schedule: {error}"
        )))
    })?;
    let payload: Payload = serde_json::from_str(&row.payload_json).map_err(|error| {
        AutomationError::Invalid(PhoenixError::Storage(format!(
            "automation payload: {error}"
        )))
    })?;
    let mut state: AutomationState = serde_json::from_str(&row.state_json).unwrap_or_default();
    // The indexed columns are authoritative for the fields the scheduler queries.
    state.next_run_at = row.next_run_at.clone();
    state.last_run_at = row.last_run_at.clone();
    state.last_status = row.last_status.as_deref().and_then(RunStatus::parse);
    state.consecutive_errors = row.consecutive_errors.max(0) as u32;
    let session_target = match row.session_target.as_str() {
        "main" => SessionTarget::Main,
        "custom" => SessionTarget::Custom {
            name: row
                .thread_id
                .clone()
                .unwrap_or_else(|| "automation".into()),
        },
        _ => SessionTarget::Isolated,
    };
    Ok(AutomationJob {
        id: row.id.clone(),
        name: row.name.clone(),
        schedule,
        payload,
        session_target,
        thread_id: row.thread_id.clone(),
        enabled: row.enabled,
        keep_after_run: row.keep_after_run,
        tools: row
            .tools
            .split(',')
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect(),
        model: row.model.clone(),
        delivery: DeliveryMode::parse(&row.delivery).unwrap_or(DeliveryMode::None),
        delivery_url: row.delivery_url.clone(),
        owner_id: row.owner_id.clone(),
        state,
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
    })
}

/// Convert a persisted run row into a run.
pub fn run_row_to_run(row: &AutomationRunRow) -> AutomationRun {
    AutomationRun {
        id: row.id.clone(),
        job_id: row.job_id.clone(),
        status: RunStatus::parse(&row.status).unwrap_or(RunStatus::Error),
        trigger: row.trigger.clone(),
        started_at: row.started_at.clone(),
        finished_at: row.finished_at.clone(),
        duration_ms: row.duration_ms,
        output: row.output.clone(),
        error: row.error.clone(),
    }
}

/// A thread identifier for an isolated automation, derived from its job id.
///
/// The id is derived so a job always maps to the same thread, even across restarts.
pub fn isolated_thread_id(job: &AutomationJob) -> ThreadId {
    let mut hash: u64 = 1469598103934665603;
    for byte in job.id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    let bytes = hash.to_be_bytes();
    let mut raw = [0u8; 16];
    raw[..8].copy_from_slice(&bytes);
    // Stamp the version and variant bits so the value is a well-formed UUID.
    raw[6] = (raw[6] & 0x0f) | 0x50;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    ThreadId::from_uuid(uuid::Uuid::from_bytes(raw))
}

/// The identifier of an automation, parsed.
pub fn automation_id(job: &AutomationJob) -> Option<AutomationId> {
    job.id.parse().ok()
}

/// A short, unique-enough identifier for a run.
fn uuid_like() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tempfile::tempdir;

    struct RecordingExecutor {
        outcome: Mutex<Vec<ExecutionOutcome>>,
    }

    impl RecordingExecutor {
        fn new(outcome: ExecutionOutcome) -> Arc<Self> {
            Arc::new(Self {
                outcome: Mutex::new(vec![outcome]),
            })
        }
    }

    #[async_trait::async_trait]
    impl AutomationExecutor for RecordingExecutor {
        async fn execute(&self, _job: &AutomationJob) -> ExecutionOutcome {
            let mut guard = self.outcome.lock().unwrap();
            if guard.len() > 1 {
                guard.remove(0)
            } else {
                guard[0].clone()
            }
        }
    }

    fn request(name: &str, schedule: Schedule) -> CreateAutomation {
        CreateAutomation {
            name: name.into(),
            schedule,
            payload: Payload::SystemEvent {
                text: "check the build".into(),
            },
            session_target: SessionTarget::Isolated,
            thread_id: None,
            tools: Vec::new(),
            model: None,
            delivery: DeliveryMode::None,
            delivery_url: None,
            keep_after_run: false,
            owner_id: Some("owner-1".into()),
        }
    }

    fn service(
        dir: &tempfile::TempDir,
        executor: Option<Arc<dyn AutomationExecutor>>,
    ) -> AutomationService {
        let store = Store::new(&dir.path().join("automations.db")).unwrap();
        let service = AutomationService::new(Arc::new(store));
        match executor {
            Some(executor) => service.with_executor(executor),
            None => service,
        }
    }

    /// Move a job's next run into the past so the scheduler claims it.
    async fn make_due(service: &AutomationService, job: &AutomationJob) {
        let mut row = job_to_row(job).unwrap();
        row.next_run_at = Some((Utc::now() - Duration::minutes(1)).to_rfc3339());
        service.store().update_automation(&row).await.unwrap();
    }

    #[tokio::test]
    async fn a_created_job_is_armed_with_a_next_run() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        let job = service
            .create(request(
                "hourly",
                Schedule::every(Duration::hours(1), Utc::now()),
            ))
            .await
            .unwrap();
        assert!(job.enabled);
        assert!(job.state.next_run_at.is_some());
        assert_eq!(job.owner_id.as_deref(), Some("owner-1"));
    }

    #[tokio::test]
    async fn an_invalid_payload_is_refused() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        let mut request = request("bad", Schedule::cron("0 7 * * *"));
        request.payload = Payload::SystemEvent {
            text: "   ".into(),
        };
        assert!(matches!(
            service.create(request).await.unwrap_err(),
            AutomationError::InvalidPayload(_)
        ));
    }

    #[tokio::test]
    async fn a_webhook_delivery_needs_an_https_url() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        let mut request = request("hook", Schedule::cron("0 7 * * *"));
        request.delivery = DeliveryMode::Webhook;
        request.delivery_url = Some("http://example.invalid/hook".into());
        assert!(matches!(
            service.create(request).await.unwrap_err(),
            AutomationError::InvalidWebhook
        ));
    }

    #[tokio::test]
    async fn a_one_shot_job_deletes_itself_after_a_successful_run() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "once",
                Schedule::at(Utc::now() + Duration::minutes(5)),
            ))
            .await
            .unwrap();
        let run = service.run_now(&job.id).await.unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Ok);
        assert!(service.get(&job.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_failed_one_shot_job_survives_for_inspection() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::error("boom"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "once",
                Schedule::at(Utc::now() + Duration::minutes(5)),
            ))
            .await
            .unwrap();
        service.run_now(&job.id).await.unwrap().unwrap();
        let stored = service.get(&job.id).await.unwrap().unwrap();
        assert_eq!(stored.state.last_status, Some(RunStatus::Error));
        assert_eq!(stored.state.consecutive_errors, 1);
    }

    #[tokio::test]
    async fn a_recurring_job_is_auto_disabled_after_ten_consecutive_failures() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::error("boom"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "recurring",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        for _ in 0..MAX_CONSECUTIVE_RUN_FAILURES {
            service.run_now(&job.id).await.unwrap().unwrap();
        }
        let stored = service.get(&job.id).await.unwrap().unwrap();
        assert!(!stored.enabled);
        assert_eq!(
            stored.state.auto_disabled,
            Some(crate::job::AutoDisableReason::ConsecutiveFailures)
        );
        assert!(stored.state.next_run_at.is_none());
    }

    #[tokio::test]
    async fn enabling_a_job_clears_the_failure_streak() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::error("boom"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "recurring",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        service.run_now(&job.id).await.unwrap().unwrap();
        let reenabled = service.set_enabled(&job.id, true).await.unwrap();
        assert_eq!(reenabled.state.consecutive_errors, 0);
        assert!(reenabled.state.next_run_at.is_some());
    }

    #[tokio::test]
    async fn a_disabled_job_is_never_claimed() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "recurring",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        make_due(&service, &job).await;
        service.set_enabled(&job.id, false).await.unwrap();
        let ran = service.run_due(Utc::now()).await.unwrap();
        assert!(ran.is_empty());
    }

    #[tokio::test]
    async fn a_due_job_runs_and_is_recorded() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("the output"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "recurring",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        make_due(&service, &job).await;
        let ran = service.run_due(Utc::now()).await.unwrap();
        assert_eq!(ran.len(), 1);
        let runs = service.runs(&job.id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::Ok);
        assert_eq!(runs[0].output.as_deref(), Some("the output"));
    }

    #[tokio::test]
    async fn an_enabled_due_job_is_claimed_and_re_armed() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "recurring",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        make_due(&service, &job).await;
        service.run_due(Utc::now()).await.unwrap();
        let stored = service.get(&job.id).await.unwrap().unwrap();
        assert!(stored.enabled);
        // The job is armed again for its next occurrence.
        assert!(stored.state.next_run_at.is_some());
        // A second tick does not fire it again, because the next run is in the future.
        let ran = service.run_due(Utc::now()).await.unwrap();
        assert!(ran.is_empty());
    }

    #[tokio::test]
    async fn every_due_job_runs_in_one_tick() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let mut jobs = Vec::new();
        for name in ["first", "second", "third"] {
            let job = service
                .create(request(
                    name,
                    Schedule::every(Duration::minutes(5), Utc::now()),
                ))
                .await
                .unwrap();
            make_due(&service, &job).await;
            jobs.push(job);
        }
        let ran = service.run_due(Utc::now()).await.unwrap();
        assert_eq!(ran.len(), 3);
        for job in &jobs {
            let runs = service.runs(&job.id, 10).await.unwrap();
            assert_eq!(runs.len(), 1, "{} did not run", job.name);
        }
    }

    #[tokio::test]
    async fn the_backoff_grows_and_is_capped() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        assert_eq!(service.failure_backoff(1).num_seconds(), 60);
        assert_eq!(service.failure_backoff(2).num_seconds(), 120);
        assert_eq!(
            service.failure_backoff(30).num_seconds(),
            MAX_FAILURE_BACKOFF_SECONDS
        );
    }

    #[tokio::test]
    async fn jobs_are_listed_per_owner() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        service
            .create(request("mine", Schedule::cron("0 7 * * *")))
            .await
            .unwrap();
        let mut other = request("theirs", Schedule::cron("0 7 * * *"));
        other.owner_id = Some("owner-2".into());
        service.create(other).await.unwrap();
        assert_eq!(service.list(Some("owner-1"), false).await.unwrap().len(), 1);
        assert_eq!(service.list(None, false).await.unwrap().len(), 2);
    }
}
