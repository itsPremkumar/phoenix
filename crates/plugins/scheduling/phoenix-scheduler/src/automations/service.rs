use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use phoenix_core::{AutomationId, PhoenixError, ThreadId};
use phoenix_storage_surrealdb::{AutomationRepository, AutomationRow, AutomationRunRow};
use serde::{Deserialize, Serialize};

use crate::automations::job::{
    AutomationJob, AutomationRun, AutomationState, DeliveryMode, Payload, RunStatus, SessionTarget,
    MAX_AGENT_TIMEOUT_SECONDS, MAX_ARGV_ENTRIES, MAX_ARGV_ENTRY_BYTES, MAX_COMMAND_TIMEOUT_SECONDS,
    MAX_NAME_BYTES, MAX_OUTPUT_BYTES, MAX_PAYLOAD_TEXT_BYTES, MAX_TOOL_ALLOWLIST,
};
use crate::automations::schedule::{Schedule, ScheduleError};
use crate::kernel::retry::BackoffPolicy;

pub const MAX_CONSECUTIVE_RUN_FAILURES: u32 = 10;

pub const MAX_CONSECUTIVE_SCHEDULE_ERRORS: u32 = 3;

pub const MAX_CONCURRENT_RUNS: usize = 4;

pub const MAX_FAILURE_BACKOFF_SECONDS: i64 = 3600;

/// A provider must stay unreachable for this long before an automation is
/// disabled. Preflight skips are symptoms of one outage, not ten independent
/// failures: a 30-second job at a 30-second cadence used to accumulate ten
/// skips during a brief blip and auto-disable itself.
pub const PROVIDER_UNAVAILABLE_DISABLE_SECONDS: i64 = 30 * 60;

/// The outage clock lives inside `state_json` so it survives restarts without
/// changing the persisted `AutomationRow` schema.
const PROVIDER_UNAVAILABLE_SINCE_KEY: &str = "provider_unavailable_since";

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
    #[error("the automation has no pacing bounds, so it cannot propose its own next check")]
    NoPacing,
    #[error("the automation service is not configured with a store")]
    NoStore,
}

pub type Result<T> = std::result::Result<T, AutomationError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateAutomation {
    pub name: String,
    pub schedule: Schedule,
    pub payload: Payload,
    pub session_target: SessionTarget,
    pub thread_id: Option<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub delivery: DeliveryMode,
    #[serde(default)]
    pub delivery_url: Option<String>,
    #[serde(default)]
    pub keep_after_run: bool,
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub spec: Option<crate::automations::spec::ExecutionSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionOutcome {
    pub status: RunStatus,
    pub output: Option<String>,
    pub error: Option<String>,
    pub silent: bool,
}

impl ExecutionOutcome {
    pub fn ok(output: impl Into<String>) -> Self {
        Self {
            status: RunStatus::Ok,
            output: Some(output.into()),
            error: None,
            silent: false,
        }
    }

    pub fn silent() -> Self {
        Self {
            status: RunStatus::Ok,
            output: None,
            error: None,
            silent: true,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            status: RunStatus::Error,
            output: None,
            error: Some(message),
            silent: false,
        }
    }

    pub fn skipped(reason: impl Into<String>) -> Self {
        Self {
            status: RunStatus::Skipped,
            output: None,
            error: Some(reason.into()),
            silent: false,
        }
    }
}

#[async_trait::async_trait]
pub trait AutomationExecutor: Send + Sync {
    async fn execute(&self, job: &AutomationJob) -> ExecutionOutcome;
}

#[derive(Clone)]
pub struct AutomationService {
    store: Arc<dyn AutomationRepository>,
    executor: Arc<std::sync::RwLock<Option<Arc<dyn AutomationExecutor>>>>,
    preflight: Arc<Preflight>,
}

#[derive(Debug, Default)]
pub struct Preflight {
    endpoints: Vec<LocalEndpoint>,
    cache: std::sync::Mutex<std::collections::HashMap<String, (bool, DateTime<Utc>)>>,
}

impl Preflight {
    pub fn new(endpoints: Vec<LocalEndpoint>) -> Self {
        Self {
            endpoints,
            cache: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub fn endpoints(&self) -> &[LocalEndpoint] {
        &self.endpoints
    }

    /// Probe only the endpoint that owns the job's configured model. With no
    /// configured model there is no provider to attribute the job to, so no
    /// unrelated local provider is probed and no job is skipped for it.
    pub async fn check_for_model(&self, model: Option<&str>) -> std::result::Result<(), String> {
        let Some(model) = model.map(str::trim).filter(|model| !model.is_empty()) else {
            return Ok(());
        };
        let targeted: Vec<&LocalEndpoint> = self
            .endpoints
            .iter()
            .filter(|endpoint| endpoint.model_ids.iter().any(|id| id.as_str() == model))
            .collect();
        if targeted.is_empty() {
            return Ok(());
        }
        let now = Utc::now();
        let mut unreachable: Vec<String> = Vec::new();
        let mut any_alive = false;
        for endpoint in targeted {
            let cached = self
                .cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&endpoint.address)
                .copied();
            let alive = match cached {
                Some((reachable, at)) => {
                    // Negative results expire quickly: a provider that comes
                    // back after a brief outage must not keep skipping jobs
                    // for the full (five-minute) positive cache lifetime.
                    let ttl = if reachable {
                        PREFLIGHT_CACHE_SECONDS
                    } else {
                        PREFLIGHT_FAILURE_CACHE_SECONDS
                    };
                    if (now - at).num_seconds() < ttl {
                        reachable
                    } else {
                        let reachable = probe_local_endpoint(endpoint).await;
                        self.cache
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .insert(endpoint.address.clone(), (reachable, now));
                        reachable
                    }
                }
                None => {
                    let reachable = probe_local_endpoint(endpoint).await;
                    self.cache
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(endpoint.address.clone(), (reachable, now));
                    reachable
                }
            };
            if alive {
                any_alive = true;
            } else {
                unreachable.push(format!("{} ({})", endpoint.provider, endpoint.base_url));
            }
        }
        // The model is serviceable when at least one endpoint that advertises
        // it is reachable; one dead alias must not skip every job for it.
        if any_alive || unreachable.is_empty() {
            return Ok(());
        }
        Err(format!(
            "local provider for model '{model}' is unreachable: {}",
            unreachable.join(", ")
        ))
    }
}

impl AutomationService {
    pub fn new(store: Arc<dyn AutomationRepository>) -> Self {
        Self {
            store,
            executor: Arc::new(std::sync::RwLock::new(None)),
            preflight: Arc::new(Preflight::default()),
        }
    }

    pub fn with_executor(mut self, executor: Arc<dyn AutomationExecutor>) -> Self {
        self.executor = Arc::new(std::sync::RwLock::new(Some(executor)));
        self
    }

    pub fn set_executor(&self, executor: Arc<dyn AutomationExecutor>) {
        *self
            .executor
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(executor);
    }

    pub fn with_preflight(mut self, endpoints: Vec<LocalEndpoint>) -> Self {
        self.preflight = Arc::new(Preflight::new(endpoints));
        self
    }

    pub fn store(&self) -> &Arc<dyn AutomationRepository> {
        &self.store
    }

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
        job.spec = request.spec.clone();

        validate_job(&job)?;
        job.schedule.validate()?;

        if let Some(spec) = &job.spec {
            spec.preflight(&job.tools, &[]).map_err(|error| {
                AutomationError::Invalid(PhoenixError::Invalid(error.to_string()))
            })?;
        }

        match self.next_occurrence(&job, Utc::now()) {
            Some(next) => job.state.next_run_at = Some(next.to_rfc3339()),
            None => {
                job.enabled = false;
                job.state.auto_disabled =
                    Some(crate::automations::job::AutoDisableReason::ScheduleErrors);
                job.state.auto_disabled_at = Some(Utc::now().to_rfc3339());
            }
        }

        let row = job_to_row(&job)?;
        self.store.insert_automation(&row).await?;
        Ok(job)
    }

    pub fn next_occurrence(
        &self,
        job: &AutomationJob,
        now: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        let occurrence = job.schedule.next_after(now).ok()??;
        match job.schedule.stagger_window() {
            Some(window) if !window.is_zero() => {
                let offset = stagger_offset(&job.id, window);
                Some(occurrence + offset)
            }
            _ => Some(occurrence),
        }
    }

    pub async fn get(&self, id: &str) -> Result<Option<AutomationJob>> {
        let row = self.store.get_automation(id).await?;
        row.map(|row| row_to_job(&row)).transpose()
    }

    pub async fn list(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
    ) -> Result<Vec<AutomationJob>> {
        let rows = self
            .store
            .list_automations(owner, include_disabled, 500)
            .await?;
        rows.into_iter().map(|row| row_to_job(&row)).collect()
    }

    pub async fn update(&self, job: &AutomationJob) -> Result<AutomationJob> {
        validate_job(job)?;
        job.schedule.validate()?;
        let mut updated = job.clone();
        updated.updated_at = Utc::now().to_rfc3339();
        updated.state.next_run_at = self
            .next_occurrence(&updated, Utc::now())
            .map(|next| next.to_rfc3339());
        updated.state.consecutive_errors = 0;
        updated.state.consecutive_skipped = 0;
        updated.state.schedule_error_count = 0;
        updated.state.auto_disabled = None;
        updated.state.auto_disabled_at = None;
        updated.state.next_check_seconds = None;
        updated.state.paced_next_run_at = None;
        // An explicit edit starts a fresh outage history; the old clock must
        // not disable the job at the first skip after the edit.
        let mut row = job_to_row(&updated)?;
        set_provider_unavailable_since(&mut row, None);
        self.store.update_automation(&row).await?;
        Ok(updated)
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> Result<AutomationJob> {
        let Some(mut job) = self.get(id).await? else {
            return Err(AutomationError::NotFound(id.to_string()));
        };
        job.enabled = enabled;
        if enabled {
            job.state.consecutive_errors = 0;
            job.state.consecutive_skipped = 0;
            job.state.schedule_error_count = 0;
            job.state.auto_disabled = None;
            job.state.auto_disabled_at = None;
            job.state.next_check_seconds = None;
            job.state.paced_next_run_at = None;
            job.state.next_run_at = self
                .next_occurrence(&job, Utc::now())
                .map(|next| next.to_rfc3339());
        } else {
            job.state.next_run_at = None;
        }
        job.updated_at = Utc::now().to_rfc3339();
        // Re-enabling starts a fresh outage clock; otherwise a job disabled by
        // a long outage would disable itself again on the very first skip.
        let mut row = job_to_row(&job)?;
        set_provider_unavailable_since(&mut row, None);
        self.store.update_automation(&row).await?;
        Ok(job)
    }

    pub async fn remove(&self, id: &str) -> Result<bool> {
        Ok(self.store.delete_automation(id).await?)
    }

    pub async fn propose_next_check(&self, id: &str, delay_seconds: u64) -> Result<AutomationJob> {
        let Some(mut job) = self.get(id).await? else {
            return Err(AutomationError::NotFound(id.to_string()));
        };
        let Some(bounds) = job.pacing else {
            return Err(AutomationError::NoPacing);
        };
        let clamped = bounds.clamp(delay_seconds);
        job.state.next_check_seconds = Some(clamped);
        job.updated_at = Utc::now().to_rfc3339();
        let row = job_to_row(&job)?;
        self.store.update_automation(&row).await?;
        Ok(job)
    }

    pub async fn runs(&self, id: &str, limit: usize) -> Result<Vec<AutomationRun>> {
        let rows = self.store.list_automation_runs(id, limit).await?;
        Ok(rows.into_iter().map(|row| run_row_to_run(&row)).collect())
    }

    pub async fn recent_runs(&self, limit: usize) -> Result<Vec<AutomationRun>> {
        let rows = self.store.list_automation_runs_recent(limit).await?;
        Ok(rows.into_iter().map(|row| run_row_to_run(&row)).collect())
    }

    pub async fn run_due(&self, now: DateTime<Utc>) -> Result<Vec<AutomationJob>> {
        let rows = self
            .store
            .claim_due_automations(&now.to_rfc3339(), 32)
            .await?;
        let mut jobs = Vec::with_capacity(rows.len());
        for row in rows {
            let job = row_to_job(&row)?;
            let occurrence = job
                .state
                .next_run_at
                .clone()
                .unwrap_or_else(|| now.to_rfc3339());
            let receipt = self
                .store
                .take_automation_receipt(&job.id, &occurrence)
                .await?;
            if receipt.status == "completed" {
                self.finish_consumed_occurrence(&job).await?;
                continue;
            }
            jobs.push((job, receipt.id));
        }
        if jobs.is_empty() {
            return Ok(Vec::new());
        }
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_RUNS));
        let mut running = tokio::task::JoinSet::new();
        let claimed = jobs.len();
        for (job, receipt_id) in jobs {
            let service = self.clone();
            let permit = permits.clone();
            running.spawn(async move {
                let _permit = permit.acquire_owned().await.ok();
                let result = service.run_job(&job, "scheduled").await;
                let _ = service.store.complete_automation_receipt(&receipt_id).await;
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

    async fn finish_consumed_occurrence(&self, job: &AutomationJob) -> Result<()> {
        tracing::info!(
            job = %job.id,
            "an automation occurrence was already consumed and was not replayed"
        );
        if matches!(job.schedule, Schedule::At { .. }) && !job.keep_after_run {
            self.store.delete_automation(&job.id).await?;
            return Ok(());
        }
        let mut updated = job.clone();
        updated.state.next_run_at = self
            .next_occurrence(&updated, Utc::now())
            .map(|next| next.to_rfc3339());
        updated.updated_at = Utc::now().to_rfc3339();
        let row = job_to_row(&updated)?;
        self.store.update_automation(&row).await?;
        Ok(())
    }

    pub async fn run_now(&self, id: &str) -> Result<Option<AutomationRun>> {
        let Some(job) = self.get(id).await? else {
            return Ok(None);
        };
        Ok(Some(self.run_job(&job, "manual").await?))
    }

    pub async fn run_job(&self, job: &AutomationJob, trigger: &str) -> Result<AutomationRun> {
        let started_at = Utc::now();
        let run_id = format!("run_{}", uuid_like());
        let needs_model = matches!(job.payload, Payload::AgentMessage { .. });
        let model = job.model.as_deref().or_else(|| match &job.payload {
            Payload::AgentMessage { model, .. } => model.as_deref(),
            _ => None,
        });
        let preflight = if needs_model {
            match self.preflight.check_for_model(model).await {
                Ok(()) => None,
                Err(reason) => Some(reason),
            }
        } else {
            None
        };
        let executor = self
            .executor
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let outcome = match preflight {
            Some(reason) => ExecutionOutcome::skipped(reason),
            None => match executor {
                Some(executor) => executor.execute(job).await,
                None => ExecutionOutcome::skipped("no automation executor is attached"),
            },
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
            silent: outcome.silent,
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
                silent: run.silent,
            })
            .await?;
        self.apply_outcome(job, &run).await?;
        Ok(run)
    }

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
                updated.state.consecutive_errors =
                    updated.state.consecutive_errors.saturating_add(1);
                updated.state.consecutive_skipped = 0;
            }
            RunStatus::Skipped => {
                updated.state.consecutive_skipped =
                    updated.state.consecutive_skipped.saturating_add(1);
            }
        }

        let is_one_shot = matches!(job.schedule, Schedule::At { .. });
        if is_one_shot && run.status == RunStatus::Ok && !job.keep_after_run {
            self.store.delete_automation(&job.id).await?;
            return Ok(());
        }

        // Preflight skips are one outage observed repeatedly, not ten separate
        // failures. The clock is durable so it survives short skips, process
        // restarts and the cache's negative-TTL reprobes; a provider that stays
        // down still disables the job once the duration gate is crossed.
        let provider_skip = is_provider_unavailable_skip(run);
        let stored_since = self
            .store
            .get_automation(&job.id)
            .await
            .ok()
            .flatten()
            .and_then(|row| provider_unavailable_since(&row));
        let now = Utc::now();
        let next_since = if provider_skip {
            Some(stored_since.unwrap_or(now))
        } else {
            None
        };
        let provider_down_long_enough = provider_skip
            && stored_since.is_some_and(|since| {
                now.signed_duration_since(since)
                    >= Duration::seconds(PROVIDER_UNAVAILABLE_DISABLE_SECONDS)
            });

        let errors_exhausted = updated.state.consecutive_errors >= MAX_CONSECUTIVE_RUN_FAILURES;
        let skips_exhausted = if provider_skip {
            provider_down_long_enough
        } else {
            updated.state.consecutive_skipped >= MAX_CONSECUTIVE_RUN_FAILURES
        };
        if matches!(job.schedule, Schedule::Every { .. } | Schedule::Cron { .. })
            && (errors_exhausted || skips_exhausted)
            && updated.enabled
        {
            let reason = if errors_exhausted {
                crate::automations::job::AutoDisableReason::ConsecutiveFailures
            } else {
                crate::automations::job::AutoDisableReason::ConsecutiveSkipped
            };
            updated.state.last_error = if provider_skip && skips_exhausted {
                Some(format!(
                    "auto-disabled after the provider stayed unreachable for >= {}s ({}); last reason: {}",
                    PROVIDER_UNAVAILABLE_DISABLE_SECONDS,
                    reason.as_str(),
                    run.error.as_deref().unwrap_or("no reason recorded")
                ))
            } else {
                Some(format!(
                    "auto-disabled after {} consecutive {} ({}); last reason: {}",
                    if errors_exhausted {
                        updated.state.consecutive_errors
                    } else {
                        updated.state.consecutive_skipped
                    },
                    if errors_exhausted {
                        "failures"
                    } else {
                        "skips"
                    },
                    reason.as_str(),
                    run.error.as_deref().unwrap_or("no reason recorded")
                ))
            };
            updated.enabled = false;
            updated.state.auto_disabled = Some(reason);
            updated.state.auto_disabled_at = Some(Utc::now().to_rfc3339());
            updated.state.next_run_at = None;
        } else if updated.enabled {
            let paced = match (run.status, updated.state.next_check_seconds) {
                (RunStatus::Ok, Some(seconds)) => {
                    let next = run
                        .finished_at
                        .as_deref()
                        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                        .map(|at| at.with_timezone(&Utc))
                        .unwrap_or_else(Utc::now)
                        + Duration::seconds(seconds as i64);
                    Some(next)
                }
                _ => None,
            };
            match paced {
                Some(next) => {
                    updated.state.paced_next_run_at = Some(next.to_rfc3339());
                    updated.state.next_run_at = Some(next.to_rfc3339());
                }
                None => {
                    updated.state.paced_next_run_at = None;
                    updated.state.next_run_at = self
                        .next_occurrence(&updated, Utc::now())
                        .map(|next| next.to_rfc3339());
                }
            }
        }

        updated.updated_at = Utc::now().to_rfc3339();
        let mut row = job_to_row(&updated)?;
        set_provider_unavailable_since(&mut row, next_since);
        self.store.update_automation(&row).await?;
        Ok(())
    }

    pub fn failure_backoff(&self, consecutive_errors: u32) -> Duration {
        // Phase-2 wiring: the B1 curve lives in the kernel now. `delay_ms`
        // applies the identical 30 * 2^n saturation and 3600-second cap, so the
        // facade's observable numbers (60/120/3600) are unchanged.
        Duration::milliseconds(BackoffPolicy::EXPONENTIAL_30.delay_ms(consecutive_errors, 0) as i64)
    }
}

pub fn stagger_offset(job_id: &str, window: Duration) -> Duration {
    let window_seconds = window.num_seconds();
    if window_seconds <= 0 {
        return Duration::zero();
    }
    let mut hash: u64 = 1469598103934665603;
    for byte in job_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    Duration::seconds((hash % window_seconds as u64) as i64)
}

pub const PREFLIGHT_CACHE_SECONDS: i64 = 300;

/// Negative probes are deliberately short-lived: a 30-second blip at a 30s
/// job cadence used to produce ten cached skips and auto-disable the job.
pub const PREFLIGHT_FAILURE_CACHE_SECONDS: i64 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalEndpoint {
    pub provider: String,
    pub base_url: String,
    pub address: String,
    /// Model ids (and aliases) configured on this provider. A job is probed
    /// against only the endpoint that owns its configured model.
    pub model_ids: Vec<String>,
}

pub fn local_endpoints(config: &phoenix_config::Config) -> Vec<LocalEndpoint> {
    let mut endpoints = Vec::new();
    for provider in &config.providers {
        if !provider.enabled {
            continue;
        }
        let is_local = provider.kind == phoenix_core::ProviderKind::Ollama
            || provider.base_url.contains("127.0.0.1")
            || provider.base_url.contains("localhost")
            || provider.base_url.contains("[::1]");
        if !is_local {
            continue;
        }
        let Ok(url) = url::Url::parse(&provider.base_url) else {
            continue;
        };
        let Some(host) = url.host_str() else {
            continue;
        };
        let port = url.port().unwrap_or(80);
        let mut model_ids = Vec::new();
        for model in config
            .models
            .iter()
            .filter(|model| model.provider == provider.id)
        {
            model_ids.push(model.id.clone());
            model_ids.extend(model.aliases.iter().cloned());
        }
        endpoints.push(LocalEndpoint {
            provider: provider.id.clone(),
            base_url: provider.base_url.clone(),
            address: format!("{host}:{port}"),
            model_ids,
        });
    }
    endpoints
}

pub async fn probe_local_endpoint(endpoint: &LocalEndpoint) -> bool {
    let Ok(address) = endpoint.address.parse::<std::net::SocketAddr>() else {
        return tokio::net::TcpStream::connect(&endpoint.address)
            .await
            .is_ok();
    };
    tokio::time::timeout(
        std::time::Duration::from_millis(750),
        tokio::net::TcpStream::connect(address),
    )
    .await
    .map(|result| result.is_ok())
    .unwrap_or(false)
}

/// Read the persisted provider-outage clock from the job's state document.
fn provider_unavailable_since(row: &AutomationRow) -> Option<DateTime<Utc>> {
    let state: serde_json::Value = serde_json::from_str(&row.state_json).ok()?;
    state
        .get(PROVIDER_UNAVAILABLE_SINCE_KEY)
        .and_then(serde_json::Value::as_str)
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|at| at.with_timezone(&Utc))
}

/// Persist (or clear) the provider-outage clock in the job's state document.
fn set_provider_unavailable_since(row: &mut AutomationRow, since: Option<DateTime<Utc>>) {
    let Ok(mut state) = serde_json::from_str::<serde_json::Value>(&row.state_json) else {
        return;
    };
    let Some(object) = state.as_object_mut() else {
        return;
    };
    match since {
        Some(at) => {
            object.insert(
                PROVIDER_UNAVAILABLE_SINCE_KEY.to_string(),
                serde_json::Value::String(at.to_rfc3339()),
            );
        }
        None => {
            object.remove(PROVIDER_UNAVAILABLE_SINCE_KEY);
        }
    }
    if let Ok(serialized) = serde_json::to_string(&state) {
        row.state_json = serialized;
    }
}

/// Only a preflight skip blames a provider. Other skips (for example, no
/// executor being attached) keep their count-based auto-disable behaviour.
fn is_provider_unavailable_skip(run: &AutomationRun) -> bool {
    run.status == RunStatus::Skipped
        && run
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with("local provider for model"))
}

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

pub fn job_to_row(job: &AutomationJob) -> Result<AutomationRow> {
    let schedule_json = serde_json::to_string(&job.schedule)
        .map_err(|error| AutomationError::Invalid(PhoenixError::Internal(error.to_string())))?;
    let payload_json = serde_json::to_string(&job.payload)
        .map_err(|error| AutomationError::Invalid(PhoenixError::Internal(error.to_string())))?;
    let state_json = serde_json::to_string(&job.state)
        .map_err(|error| AutomationError::Invalid(PhoenixError::Internal(error.to_string())))?;
    let pacing_json = job
        .pacing
        .as_ref()
        .map(|bounds| serde_json::to_string(bounds))
        .transpose()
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
        pacing_json,
        spec_json: job
            .spec
            .as_ref()
            .map(|spec| serde_json::to_string(spec))
            .transpose()
            .map_err(|error| AutomationError::Invalid(PhoenixError::Internal(error.to_string())))?,
        next_run_at: job.state.next_run_at.clone(),
        last_run_at: job.state.last_run_at.clone(),
        last_status: job
            .state
            .last_status
            .map(|status| status.as_str().to_string()),
        consecutive_errors: job.state.consecutive_errors as i64,
        created_at: job.created_at.clone(),
        updated_at: job.updated_at.clone(),
    })
}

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
    state.next_run_at = row.next_run_at.clone();
    state.last_run_at = row.last_run_at.clone();
    state.last_status = row.last_status.as_deref().and_then(RunStatus::parse);
    state.consecutive_errors = row.consecutive_errors.max(0) as u32;
    let session_target = match row.session_target.as_str() {
        "main" => SessionTarget::Main,
        "custom" => SessionTarget::Custom {
            name: row.thread_id.clone().unwrap_or_else(|| "automation".into()),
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
        pacing: row.pacing_json.as_deref().and_then(|json| {
            serde_json::from_str::<crate::automations::job::PacingBounds>(json).ok()
        }),
        spec: row.spec_json.as_deref().and_then(|json| {
            serde_json::from_str::<crate::automations::spec::ExecutionSpec>(json).ok()
        }),
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
    })
}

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
        silent: row.silent,
    }
}

pub fn isolated_thread_id(job: &AutomationJob) -> ThreadId {
    let mut hash: u64 = 1469598103934665603;
    for byte in job.id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    let bytes = hash.to_be_bytes();
    let mut raw = [0u8; 16];
    raw[..8].copy_from_slice(&bytes);
    raw[6] = (raw[6] & 0x0f) | 0x50;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    ThreadId::from_uuid(uuid::Uuid::from_bytes(raw))
}

pub fn automation_id(job: &AutomationJob) -> Option<AutomationId> {
    job.id.parse().ok()
}

fn uuid_like() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::Store;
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
            spec: None,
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
    async fn executor_attached_after_composition_is_shared_by_service_clones() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        let scheduler_handle = service.clone();
        let job = service
            .create(request(
                "shared-executor",
                Schedule::at(Utc::now() + Duration::minutes(5)),
            ))
            .await
            .unwrap();
        service.set_executor(RecordingExecutor::new(ExecutionOutcome::ok("done")));

        let run = scheduler_handle.run_now(&job.id).await.unwrap().unwrap();

        assert_eq!(run.status, RunStatus::Ok);
        assert_eq!(run.output.as_deref(), Some("done"));
    }

    #[tokio::test]
    async fn an_invalid_payload_is_refused() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        let mut request = request("bad", Schedule::cron("0 7 * * *"));
        request.payload = Payload::SystemEvent { text: "   ".into() };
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
    async fn a_job_with_a_broken_contract_is_never_armed() {
        let dir = tempfile::tempdir().unwrap();
        let service = service(&dir, None);
        let mut spec = crate::automations::spec::ExecutionSpec::new("Report the open commitments");
        spec.allowed_capabilities = vec!["shell_exec".to_string()];
        let mut request = request(
            "broken",
            Schedule::Cron {
                expr: "0 9 * * *".to_string(),
                stagger_seconds: None,
            },
        );
        request.spec = Some(spec);
        let error = service.create(request).await.unwrap_err();
        assert!(
            error.to_string().contains("shell_exec"),
            "the refusal should name the capability, got: {error}"
        );
    }

    #[tokio::test]
    async fn a_job_with_a_valid_contract_is_created_and_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let service = service(&dir, None);
        let mut spec = crate::automations::spec::ExecutionSpec::new("Report the open commitments");
        spec.no_result_text = Some("No open commitments.".to_string());
        let mut request = request(
            "digest",
            Schedule::Cron {
                expr: "0 9 * * *".to_string(),
                stagger_seconds: None,
            },
        );
        request.spec = Some(spec);
        let job = service.create(request).await.unwrap();
        assert!(job.enabled);
        let stored = service.get(&job.id).await.unwrap().unwrap();
        let stored_spec = stored.spec.expect("the contract is persisted");
        assert_eq!(stored_spec.goal, "Report the open commitments");
        assert_eq!(
            stored_spec.no_result_text.as_deref(),
            Some("No open commitments.")
        );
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
            Some(crate::automations::job::AutoDisableReason::ConsecutiveFailures)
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
        assert!(stored.state.next_run_at.is_some());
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
    async fn a_top_of_hour_schedule_is_staggered_and_a_fixed_one_is_not() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        let top_of_hour = service
            .create(request("staggered", Schedule::cron("0 * * * *")))
            .await
            .unwrap();
        let fixed = service
            .create(request("fixed", Schedule::cron("30 7 * * *")))
            .await
            .unwrap();
        let window = top_of_hour.schedule.stagger_window().unwrap();
        assert_eq!(window.num_seconds(), 300);
        assert!(fixed.schedule.stagger_window().is_none());

        let occurrence = top_of_hour
            .schedule
            .next_after(Utc::now())
            .unwrap()
            .unwrap();
        let top = top_of_hour
            .state
            .next_run_at
            .as_deref()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.with_timezone(&chrono::Utc))
            .unwrap();
        let offset = (top - occurrence).num_seconds();
        assert!(offset >= 0 && offset < 300, "offset was {offset}");
    }

    #[tokio::test]
    async fn a_stagger_offset_is_stable_and_inside_the_window() {
        let window = Duration::seconds(300);
        let first = stagger_offset("auto_one", window);
        let second = stagger_offset("auto_two", window);
        assert!(first.num_seconds() >= 0 && first.num_seconds() < 300);
        assert!(second.num_seconds() >= 0 && second.num_seconds() < 300);
        assert_eq!(first, stagger_offset("auto_one", window));
    }

    #[tokio::test]
    async fn a_paced_job_clamps_its_next_check() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let mut job = service
            .create(request(
                "paced",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        job.pacing = crate::automations::job::PacingBounds::new(60, 3600);
        let job = service.update(&job).await.unwrap();

        let unpaced = service
            .create(request(
                "unpaced",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        assert!(matches!(
            service
                .propose_next_check(&unpaced.id, 120)
                .await
                .unwrap_err(),
            AutomationError::NoPacing
        ));

        let paced = service.propose_next_check(&job.id, 30).await.unwrap();
        assert_eq!(paced.state.next_check_seconds, Some(60));
        let paced = service.propose_next_check(&job.id, 100_000).await.unwrap();
        assert_eq!(paced.state.next_check_seconds, Some(3600));
    }

    #[tokio::test]
    async fn a_consumed_occurrence_is_not_replayed() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "consumed",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        make_due(&service, &job).await;
        let ran = service.run_due(Utc::now()).await.unwrap();
        assert_eq!(ran.len(), 1);

        let occurrence = job.state.next_run_at.clone().unwrap();
        let mut row = job_to_row(&job).unwrap();
        row.next_run_at = Some(occurrence.clone());
        service.store().update_automation(&row).await.unwrap();
        let ran = service.run_due(Utc::now()).await.unwrap();
        assert!(ran.is_empty(), "the consumed occurrence was replayed");
        let runs = service.runs(&job.id, 10).await.unwrap();
        assert_eq!(runs.len(), 1, "the job ran twice");
    }

    #[tokio::test]
    async fn a_silent_run_is_recorded_as_silent() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::silent());
        let service = service(&dir, Some(executor));
        let job = service
            .create(request(
                "quiet",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        let run = service.run_now(&job.id).await.unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Ok);
        assert!(run.silent);
        assert!(run.output.is_none());
    }

    #[tokio::test]
    async fn a_run_against_an_unreachable_local_provider_is_skipped() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let service = service.with_preflight(vec![crate::automations::service::LocalEndpoint {
            provider: "ollama".into(),
            base_url: "http://127.0.0.1:1".into(),
            address: "127.0.0.1:1".into(),
            model_ids: vec!["local-model".into()],
        }]);
        let job = service
            .create(request(
                "local",
                Schedule::every(Duration::minutes(5), Utc::now()),
            ))
            .await
            .unwrap();
        let mut job = job;
        job.payload = Payload::AgentMessage {
            message: "say hello".into(),
            model: Some("local-model".into()),
            timeout_seconds: None,
        };
        let job = service.update(&job).await.unwrap();
        let run = service.run_now(&job.id).await.unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Skipped);
        assert!(run
            .error
            .unwrap()
            .contains("local provider for model 'local-model'"));
    }

    #[tokio::test]
    async fn preflight_probes_only_the_endpoint_that_owns_the_jobs_model() {
        use crate::automations::service::{probe_local_endpoint, LocalEndpoint, Preflight};

        let local = LocalEndpoint {
            provider: "ollama".into(),
            base_url: "http://127.0.0.1:1".into(),
            address: "127.0.0.1:1".into(),
            model_ids: vec!["job-model".into()],
        };
        let unrelated = LocalEndpoint {
            provider: "another-local".into(),
            base_url: "http://127.0.0.1:2".into(),
            address: "127.0.0.1:2".into(),
            model_ids: vec!["other-model".into()],
        };
        assert!(!probe_local_endpoint(&local).await);
        assert!(!probe_local_endpoint(&unrelated).await);
        let preflight = Preflight::new(vec![local, unrelated]);

        // No configured model: nothing to attribute, so nothing is probed.
        assert!(preflight.check_for_model(None).await.is_ok());
        // An unrecognised model is not blamed on unrelated providers.
        assert!(preflight
            .check_for_model(Some("unmapped-model"))
            .await
            .is_ok());
        // Only the owning provider's failure is reported.
        let error = preflight
            .check_for_model(Some("job-model"))
            .await
            .unwrap_err();
        assert!(error.contains("ollama"));
        assert!(error.contains("job-model"));
        assert!(!error.contains("another-local"));
    }

    #[tokio::test]
    async fn one_reachable_alias_is_enough_to_service_a_model() {
        use crate::automations::service::{LocalEndpoint, Preflight};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let alive = LocalEndpoint {
            provider: "alive".into(),
            base_url: format!("http://{address}"),
            address: address.clone(),
            model_ids: vec!["shared-model".into()],
        };
        let dead = LocalEndpoint {
            provider: "dead".into(),
            base_url: "http://127.0.0.1:1".into(),
            address: "127.0.0.1:1".into(),
            model_ids: vec!["shared-model".into()],
        };
        let preflight = Preflight::new(vec![dead, alive]);
        assert!(
            preflight
                .check_for_model(Some("shared-model"))
                .await
                .is_ok(),
            "a dead alias must not skip a job whose model is served elsewhere"
        );
    }

    #[tokio::test]
    async fn a_cached_unreachable_endpoint_is_reprobed_after_the_short_ttl() {
        use crate::automations::service::{LocalEndpoint, Preflight};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let endpoint = LocalEndpoint {
            provider: "recovered".into(),
            base_url: format!("http://{address}"),
            address: address.clone(),
            model_ids: vec!["recovered-model".into()],
        };
        let preflight = Preflight::new(vec![endpoint]);
        preflight.cache.lock().unwrap().insert(
            address.clone(),
            (
                false,
                Utc::now() - Duration::seconds(PREFLIGHT_FAILURE_CACHE_SECONDS + 1),
            ),
        );
        assert!(preflight
            .check_for_model(Some("recovered-model"))
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn a_prolonged_skip_streak_auto_disables_the_job_with_a_reason() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor)).with_preflight(vec![
            crate::automations::service::LocalEndpoint {
                provider: "ollama".into(),
                base_url: "http://127.0.0.1:1".into(),
                address: "127.0.0.1:1".into(),
                model_ids: vec!["local-model".into()],
            },
        ]);
        let mut request = request("skipped", Schedule::every(Duration::minutes(5), Utc::now()));
        request.payload = Payload::AgentMessage {
            message: "say hello".into(),
            model: Some("local-model".into()),
            timeout_seconds: None,
        };
        let job = service.create(request).await.unwrap();
        // The provider has been down for longer than the duration gate. Only a
        // couple of skips are needed: the count is deliberately not the trigger.
        {
            let mut row = job_to_row(&job).unwrap();
            set_provider_unavailable_since(
                &mut row,
                Some(Utc::now() - Duration::seconds(PROVIDER_UNAVAILABLE_DISABLE_SECONDS + 1)),
            );
            service.store().update_automation(&row).await.unwrap();
        }
        for _ in 0..2 {
            let run = service.run_now(&job.id).await.unwrap().unwrap();
            assert_eq!(run.status, RunStatus::Skipped);
        }
        let updated = service.get(&job.id).await.unwrap().unwrap();
        assert!(!updated.enabled);
        assert_eq!(
            updated.state.auto_disabled,
            Some(crate::automations::job::AutoDisableReason::ConsecutiveSkipped)
        );
        assert!(updated
            .state
            .last_error
            .unwrap()
            .contains("local provider for model"));
    }

    #[tokio::test]
    async fn ten_fast_preflight_skips_do_not_disable_a_fast_job() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor)).with_preflight(vec![
            crate::automations::service::LocalEndpoint {
                provider: "ollama".into(),
                base_url: "http://127.0.0.1:1".into(),
                address: "127.0.0.1:1".into(),
                model_ids: vec!["local-model".into()],
            },
        ]);
        let mut request = request("fast", Schedule::every(Duration::seconds(30), Utc::now()));
        request.payload = Payload::AgentMessage {
            message: "say hello".into(),
            model: Some("local-model".into()),
            timeout_seconds: None,
        };
        let job = service.create(request).await.unwrap();
        for _ in 0..MAX_CONSECUTIVE_RUN_FAILURES {
            let run = service.run_now(&job.id).await.unwrap().unwrap();
            assert_eq!(run.status, RunStatus::Skipped);
        }
        let updated = service.get(&job.id).await.unwrap().unwrap();
        assert!(
            updated.enabled,
            "a short provider blip must not disable a fast-cadence job"
        );
        assert_eq!(updated.state.auto_disabled, None);
        assert_eq!(
            updated.state.consecutive_skipped,
            MAX_CONSECUTIVE_RUN_FAILURES
        );
        let row = service
            .store()
            .get_automation(&job.id)
            .await
            .unwrap()
            .unwrap();
        assert!(
            provider_unavailable_since(&row).is_some(),
            "the outage clock must be durable so a restart cannot reset it"
        );
    }

    #[tokio::test]
    async fn a_command_run_is_not_preflighted() {
        let dir = tempdir().unwrap();
        let executor = RecordingExecutor::new(ExecutionOutcome::ok("done"));
        let service = service(&dir, Some(executor));
        let service = service.with_preflight(vec![crate::automations::service::LocalEndpoint {
            provider: "ollama".into(),
            base_url: "http://127.0.0.1:1".into(),
            address: "127.0.0.1:1".into(),
            model_ids: vec!["local-model".into()],
        }]);
        let mut request = request("command", Schedule::every(Duration::minutes(5), Utc::now()));
        request.payload = Payload::Command {
            argv: vec!["echo".into(), "hello".into()],
            cwd: None,
            env: Default::default(),
            timeout_seconds: None,
            max_output_bytes: None,
        };
        let job = service.create(request).await.unwrap();
        let run = service.run_now(&job.id).await.unwrap().unwrap();
        assert_eq!(run.status, RunStatus::Ok);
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
    async fn equiv_facade_failure_backoff_matches_b1() {
        let dir = tempdir().unwrap();
        let service = service(&dir, None);
        // The facade and kernel caps must be the same number.
        assert_eq!(
            MAX_FAILURE_BACKOFF_SECONDS,
            BackoffPolicy::AUTOMATION_FAILURE_CAP_SECONDS
        );
        // The facade's historical numbers are pinned verbatim.
        assert_eq!(service.failure_backoff(1).num_seconds(), 60);
        assert_eq!(service.failure_backoff(2).num_seconds(), 120);
        assert_eq!(
            service.failure_backoff(30).num_seconds(),
            MAX_FAILURE_BACKOFF_SECONDS
        );
        // Prove the kernel delegation is identical to the old arithmetic for
        // every reachable exponent and beyond the cap.
        for attempt in 0..=64u32 {
            let exponent = attempt.min(10);
            let seconds = 30i64
                .saturating_mul(2i64.saturating_pow(exponent))
                .min(MAX_FAILURE_BACKOFF_SECONDS);
            assert_eq!(
                service.failure_backoff(attempt),
                Duration::seconds(seconds),
                "attempt {attempt}"
            );
            assert_eq!(
                service.failure_backoff(attempt),
                Duration::milliseconds(BackoffPolicy::EXPONENTIAL_30.delay_ms(attempt, 0) as i64),
                "attempt {attempt}"
            );
        }
        assert_eq!(
            service.failure_backoff(u32::MAX),
            Duration::seconds(MAX_FAILURE_BACKOFF_SECONDS)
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
