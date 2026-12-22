use super::{
    McpTaskDriverRegistry, McpTaskNotificationDispatchError, McpTaskNotificationRuntime,
    McpTaskReference, McpTaskSnapshot, McpTaskStatus, McpTaskSubmission, McpTaskSubmitRequest,
};
use chrono::{DateTime, SecondsFormat, Utc};
use parking_lot::RwLock;
use phoenix_storage_surrealdb::{McpTaskRepository, McpTaskRow, SnapshotApplyRequest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const MAX_RESULT_BYTES: usize = 65_536;
const MAX_PREVIEW_CHARS: usize = 2_000;
const MAX_AUXILIARY_JSON_BYTES: usize = 65_536;
const MAX_ERROR_CHARS: usize = 4_000;
const MAX_POLL_AFTER_SECONDS: u64 = 86_400;
const INPUT_REQUIRED_POLL_SECONDS: u64 = 60;
const MAX_NOTIFICATION_ATTEMPTS: u32 = 5;

#[derive(Debug, Clone)]
pub struct McpTaskServiceConfig {
    pub poll_interval: Duration,
    pub lease_duration: Duration,
    pub max_concurrent: usize,
    pub max_backoff: Duration,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McpTaskServiceSettings {
    pub enabled: bool,
    pub poll_interval_seconds: u64,
    pub lease_seconds: u64,
    pub max_concurrent_polls: usize,
    pub max_poll_backoff_seconds: u64,
    pub tracking_degraded_after_errors: u32,
}

impl Default for McpTaskServiceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            poll_interval_seconds: 5,
            lease_seconds: 30,
            max_concurrent_polls: 16,
            max_poll_backoff_seconds: 300,
            tracking_degraded_after_errors: 3,
        }
    }
}

impl McpTaskServiceSettings {
    /// # Errors
    ///
    /// Returns an error when a poll, lease, concurrency or backoff bound is out
    /// of range.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=3_600).contains(&self.poll_interval_seconds) {
            return Err("MCP task poll_interval_seconds must be between 1 and 3600".into());
        }
        if !(5..=3_600).contains(&self.lease_seconds) {
            return Err("MCP task lease_seconds must be between 5 and 3600".into());
        }
        if !(1..=128).contains(&self.max_concurrent_polls) {
            return Err("MCP task max_concurrent_polls must be between 1 and 128".into());
        }
        if self.max_poll_backoff_seconds < self.poll_interval_seconds
            || self.max_poll_backoff_seconds > 86_400
        {
            return Err("MCP task max_poll_backoff_seconds must be at least poll_interval_seconds and at most 86400".into());
        }
        if !(1..=100).contains(&self.tracking_degraded_after_errors) {
            return Err("MCP task tracking_degraded_after_errors must be between 1 and 100".into());
        }
        Ok(())
    }
}

impl From<&McpTaskServiceSettings> for McpTaskServiceConfig {
    fn from(settings: &McpTaskServiceSettings) -> Self {
        Self {
            poll_interval: Duration::from_secs(settings.poll_interval_seconds),
            lease_duration: Duration::from_secs(settings.lease_seconds),
            max_concurrent: settings.max_concurrent_polls,
            max_backoff: Duration::from_secs(settings.max_poll_backoff_seconds),
        }
    }
}

impl Default for McpTaskServiceConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(5),
            lease_duration: Duration::from_secs(30),
            max_concurrent: 16,
            max_backoff: Duration::from_secs(300),
        }
    }
}

pub struct McpTaskService {
    repository: Arc<dyn McpTaskRepository>,
    drivers: McpTaskDriverRegistry,
    config: McpTaskServiceConfig,
    lease_owner: String,
    notification_runtime: Arc<RwLock<Option<Arc<dyn McpTaskNotificationRuntime>>>>,
}

impl std::fmt::Debug for McpTaskService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpTaskService")
            .field("config", &self.config)
            .field("lease_owner", &self.lease_owner)
            .finish_non_exhaustive()
    }
}

impl McpTaskService {
    /// # Errors
    ///
    /// Returns an error when the configured poll, lease or backoff bounds are
    /// invalid.
    pub fn new(
        repository: Arc<dyn McpTaskRepository>,
        drivers: McpTaskDriverRegistry,
        config: McpTaskServiceConfig,
    ) -> Result<Self, String> {
        if config.poll_interval.is_zero()
            || config.lease_duration.is_zero()
            || config.max_concurrent == 0
            || config.max_concurrent > 128
            || config.max_backoff < config.poll_interval
        {
            return Err("invalid MCP task service bounds".into());
        }
        Ok(Self {
            repository,
            drivers,
            config,
            lease_owner: format!("phoenix-mcp:{}", uuid::Uuid::new_v4()),
            notification_runtime: Arc::new(RwLock::new(None)),
        })
    }

    #[must_use]
    pub fn with_notification_runtime(self, runtime: Arc<dyn McpTaskNotificationRuntime>) -> Self {
        self.set_notification_runtime(runtime);
        self
    }

    pub fn set_notification_runtime(&self, runtime: Arc<dyn McpTaskNotificationRuntime>) {
        *self.notification_runtime.write() = Some(runtime);
    }

    /// # Errors
    ///
    /// Returns an error when the request is invalid, its driver is missing, or
    /// the remote submission cannot be persisted.
    pub async fn submit(&self, request: McpTaskSubmitRequest) -> Result<McpTaskRow, String> {
        request.validate()?;
        let driver = self
            .drivers
            .get(&request.server_name)
            .await
            .ok_or_else(|| {
                format!(
                    "MCP task driver `{}` is not registered",
                    request.server_name
                )
            })?;
        let submitted_at = Utc::now();
        let submission = driver.submit(&request).await?;
        if let Err(error) = submission.validate() {
            let reference = submission_reference(&request, &submission);
            self.compensate_untracked(driver.clone(), &reference).await;
            return Err(error);
        }
        let remote_reference = submission_reference(&request, &submission);
        let snapshot = match normalize_snapshot(submission.snapshot, MAX_RESULT_BYTES) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.compensate_untracked(driver.clone(), &remote_reference)
                    .await;
                return Err(error);
            }
        };
        let local_id = format!("mcp-task-{}", uuid::Uuid::new_v4().simple());
        let driver_data_json =
            match merge_driver_data(&request.driver_data, &submission.driver_data) {
                Ok(value) => value,
                Err(error) => {
                    self.compensate_untracked(driver.clone(), &remote_reference)
                        .await;
                    return Err(error);
                }
            };
        let result_json = match encode_optional(snapshot.result.as_ref(), MAX_RESULT_BYTES) {
            Ok(value) => value,
            Err(error) => {
                self.compensate_untracked(driver.clone(), &remote_reference)
                    .await;
                return Err(error);
            }
        };
        let result_artifact_json =
            match encode_optional(snapshot.result_artifact.as_ref(), MAX_AUXILIARY_JSON_BYTES) {
                Ok(value) => value,
                Err(error) => {
                    self.compensate_untracked(driver.clone(), &remote_reference)
                        .await;
                    return Err(error);
                }
            };
        let input_required_json =
            match encode_optional(snapshot.input_required.as_ref(), MAX_AUXILIARY_JSON_BYTES) {
                Ok(value) => value,
                Err(error) => {
                    self.compensate_untracked(driver.clone(), &remote_reference)
                        .await;
                    return Err(error);
                }
            };
        let task_status = status_name(snapshot.status).to_string();
        let poll_tool = driver
            .poll_tool_name()
            .unwrap_or_else(|| "driver-status".into());
        let cancel_tool = driver.cancel_tool_name();
        let first_next_poll_at = next_poll_at(&snapshot, submitted_at);
        let completed_at = is_terminal(snapshot.status).then(|| timestamp(submitted_at));
        let error = bound_error(snapshot.error.clone());
        let task = McpTaskRow {
            id: local_id.clone(),
            owner_id: request.user_id.clone(),
            thread_id: request.thread_id.clone(),
            run_id: request.run_id.clone(),
            tool_call_id: request.tool_call_id.clone(),
            server_id: request.server_name.clone(),
            driver_name: request.server_name.clone(),
            remote_task_id: submission.remote_task_id.clone(),
            task_name: request.task_name,
            status: task_status,
            poll_tool,
            cancel_tool,
            result_json,
            result_preview: snapshot.result_preview,
            result_truncated: snapshot.result_truncated,
            result_artifact_json,
            input_required_json,
            driver_data_json,
            error,
            cancel_requested: false,
            last_polled_at: None,
            last_poll_error: None,
            poll_attempt_count: 0,
            consecutive_poll_error_count: 0,
            next_poll_at: first_next_poll_at,
            cancel_attempt_count: 0,
            last_cancel_error: None,
            next_cancel_at: None,
            notification_status: if is_terminal(snapshot.status) {
                "pending"
            } else {
                "none"
            }
            .into(),
            notification_error: None,
            notification_attempt_count: 0,
            notification_run_id: None,
            notification_next_at: completed_at.clone(),
            notification_lease_owner: None,
            notification_lease_expires_at: None,
            notification_dispatch_attempt: 0,
            notification_capacity_wait_count: 0,
            lease_owner: None,
            lease_expires_at: None,
            completed_at,
            created_at: timestamp(submitted_at),
            updated_at: timestamp(submitted_at),
        };
        if let Err(error) = task.validate() {
            self.compensate_untracked(driver.clone(), &remote_reference)
                .await;
            return Err(error.to_string());
        }
        let repository = self.repository.scoped_to(&request.user_id);
        if let Err(error) = repository.insert(&task).await {
            self.compensate_untracked(driver.clone(), &remote_reference)
                .await;
            return Err(format!("could not persist submitted MCP task: {error}"));
        }
        Ok(task)
    }

    /// # Errors
    ///
    /// Returns an error when the owner or thread is missing or the submission
    /// fails.
    pub async fn submit_configured_tool(
        &self,
        tool_name: &str,
        owner_id: Option<&str>,
        thread_id: Option<&str>,
        run_id: Option<&str>,
        call_id: Option<&str>,
        arguments: Value,
    ) -> Result<Option<McpTaskRow>, String> {
        let Some((server_name, submit_tool)) = self.drivers.submit_target(tool_name).await else {
            return Ok(None);
        };
        let Some(owner_id) = owner_id else {
            return Err("durable MCP task submission requires an authenticated owner".into());
        };
        let Some(thread_id) = thread_id else {
            return Err("durable MCP task submission requires a conversation thread".into());
        };
        let task = self
            .submit(McpTaskSubmitRequest {
                user_id: owner_id.to_string(),
                thread_id: thread_id.to_string(),
                run_id: run_id.map(str::to_string),
                tool_call_id: call_id.map(str::to_string),
                server_name,
                task_name: submit_tool,
                arguments,
                driver_data: Value::Object(serde_json::Map::default()),
            })
            .await?;
        Ok(Some(task))
    }

    async fn compensate_untracked(
        &self,
        driver: Arc<dyn super::McpTaskDriver>,
        reference: &McpTaskReference,
    ) {
        if let Err(error) = driver.cancel(reference).await {
            tracing::error!(
                task_id = %reference.local_task_id,
                remote_task_id = %reference.remote_task_id,
                %error,
                "MCP submission finalization failed and remote compensation also failed"
            );
        }
    }

    /// # Errors
    ///
    /// Returns an error when the repository cannot list or claim work.
    pub async fn run_once(self: &Arc<Self>) -> Result<(), String> {
        let owners = self
            .repository
            .list_worker_owners()
            .await
            .map_err(|error| error.to_string())?;
        for owner in owners {
            let repository = self.repository.scoped_to(&owner);
            let now = Utc::now();
            let expires = now
                + chrono::Duration::from_std(self.config.lease_duration)
                    .map_err(|error| error.to_string())?;
            let cancel_claims = repository
                .claim_cancel_requests(
                    &timestamp(now),
                    &self.lease_owner,
                    &timestamp(expires),
                    self.config.max_concurrent,
                )
                .await
                .map_err(|error| error.to_string())?;
            let mut workers = tokio::task::JoinSet::new();
            for task in cancel_claims {
                let service = self.clone();
                let repository = repository.clone();
                workers.spawn(async move { service.cancel_one(repository, task).await });
            }
            while let Some(result) = workers.join_next().await {
                if let Err(error) = result {
                    tracing::error!(%error, "MCP cancellation worker task failed");
                }
            }

            let now = Utc::now();
            let expires = now
                + chrono::Duration::from_std(self.config.lease_duration)
                    .map_err(|error| error.to_string())?;
            let claims = repository
                .claim_due_tasks(
                    &timestamp(now),
                    &self.lease_owner,
                    &timestamp(expires),
                    self.config.max_concurrent,
                )
                .await
                .map_err(|error| error.to_string())?;
            let mut workers = tokio::task::JoinSet::new();
            for task in claims {
                let service = self.clone();
                let repository = repository.clone();
                workers.spawn(async move { service.poll_one(repository, task).await });
            }
            while let Some(result) = workers.join_next().await {
                if let Err(error) = result {
                    tracing::error!(%error, "MCP poll worker task failed");
                }
            }
            self.run_notification_cycle(repository, Utc::now()).await?;
        }
        Ok(())
    }

    async fn run_notification_cycle(
        self: &Arc<Self>,
        repository: Arc<dyn McpTaskRepository>,
        now: DateTime<Utc>,
    ) -> Result<(), String> {
        let Some(runtime) = self.notification_runtime.read().clone() else {
            return Ok(());
        };
        let expires = now
            + chrono::Duration::from_std(self.config.lease_duration)
                .map_err(|error| error.to_string())?;
        let tasks = repository
            .claim_notification_work(
                &timestamp(now),
                &self.lease_owner,
                &timestamp(expires),
                self.config.max_concurrent,
            )
            .await
            .map_err(|error| error.to_string())?;
        let mut workers = tokio::task::JoinSet::new();
        for task in tasks {
            let service = self.clone();
            let repository = repository.clone();
            let runtime = runtime.clone();
            let task_now = now;
            workers.spawn(async move {
                service
                    .deliver_notification(repository, runtime, task, task_now)
                    .await;
            });
        }
        while let Some(result) = workers.join_next().await {
            if let Err(error) = result {
                tracing::error!(%error, "MCP task notification worker failed");
            }
        }
        Ok(())
    }

    async fn deliver_notification(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        runtime: Arc<dyn McpTaskNotificationRuntime>,
        task: McpTaskRow,
        now: DateTime<Utc>,
    ) {
        if task.notification_status == "dispatched" {
            self.observe_dispatched_notification(repository, runtime, task, now)
                .await;
            return;
        }
        self.dispatch_new_notification(repository, runtime, task, now)
            .await;
    }

    async fn observe_dispatched_notification(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        runtime: Arc<dyn McpTaskNotificationRuntime>,
        task: McpTaskRow,
        now: DateTime<Utc>,
    ) {
        let task_id = task.id.as_str();
        let lease_owner = self.lease_owner.as_str();
        let Some(run_id) = task.notification_run_id.as_deref() else {
            self.retry_notification(
                repository,
                task_id,
                lease_owner,
                &task,
                now,
                "notification was marked dispatched without a run identifier",
                true,
            )
            .await;
            return;
        };
        match runtime.observe(&task.owner_id, run_id).await {
            Ok(Some(run)) if run.status == "completed" || run.status == "success" => {
                if let Err(error) = repository
                    .finish_notification_run(
                        task_id,
                        lease_owner,
                        true,
                        None,
                        None,
                        &timestamp(Utc::now()),
                    )
                    .await
                {
                    tracing::error!(task_id, %error, "could not commit delivered MCP notification");
                }
            }
            Ok(Some(run))
                if matches!(
                    run.status.as_str(),
                    "failed" | "cancelled" | "error" | "timeout" | "interrupted"
                ) =>
            {
                let message = run
                    .error
                    .unwrap_or_else(|| format!("notification run ended as {}", run.status));
                self.retry_observed_notification(
                    repository,
                    task_id,
                    lease_owner,
                    &task,
                    now,
                    &message,
                )
                .await;
            }
            Ok(Some(_)) => {
                let next =
                    now + chrono::Duration::from_std(self.config.poll_interval).unwrap_or_default();
                if let Err(error) = repository
                    .defer_notification_run(
                        task_id,
                        lease_owner,
                        &timestamp(next),
                        &timestamp(Utc::now()),
                    )
                    .await
                {
                    tracing::error!(task_id, %error, "could not defer in-flight MCP notification");
                }
            }
            Ok(None) => {
                self.retry_observed_notification(
                    repository,
                    task_id,
                    lease_owner,
                    &task,
                    now,
                    "the recorded notification run was not found",
                )
                .await;
            }
            Err(error) => {
                self.retry_observed_notification(
                    repository,
                    task_id,
                    lease_owner,
                    &task,
                    now,
                    &error,
                )
                .await;
            }
        }
    }

    async fn dispatch_new_notification(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        runtime: Arc<dyn McpTaskNotificationRuntime>,
        task: McpTaskRow,
        now: DateTime<Utc>,
    ) {
        let task_id = task.id.as_str();
        let lease_owner = self.lease_owner.as_str();
        if task.notification_attempt_count >= MAX_NOTIFICATION_ATTEMPTS {
            self.dead_letter_exhausted(&repository, task_id, lease_owner, &task)
                .await;
            return;
        }

        let attempt = task.notification_dispatch_attempt.saturating_add(1);
        match runtime.dispatch(&task, attempt).await {
            Ok(run_id) => {
                self.record_dispatch(&repository, task_id, lease_owner, &run_id, now)
                    .await;
            }
            Err(McpTaskNotificationDispatchError::Permanent(error)) => {
                self.dead_letter_permanent(&repository, task_id, lease_owner, &error)
                    .await;
            }
            Err(McpTaskNotificationDispatchError::Capacity(error)) => {
                self.defer_for_capacity(&repository, task_id, lease_owner, &task, now, &error)
                    .await;
            }
            Err(McpTaskNotificationDispatchError::Retryable(error)) => {
                self.retry_notification(repository, task_id, lease_owner, &task, now, &error, true)
                    .await;
            }
        }
    }

    async fn dead_letter_exhausted(
        &self,
        repository: &Arc<dyn McpTaskRepository>,
        task_id: &str,
        lease_owner: &str,
        task: &McpTaskRow,
    ) {
        let error = task
            .notification_error
            .as_deref()
            .unwrap_or("delivery failed");
        let dead = format!(
            "notification delivery stopped after {} failed attempts: {error}",
            task.notification_attempt_count
        );
        if let Err(error) = repository
            .dead_letter_notification(task_id, lease_owner, &dead, false, &timestamp(Utc::now()))
            .await
        {
            tracing::error!(task_id, %error, "could not dead-letter MCP notification");
        }
    }

    async fn record_dispatch(
        &self,
        repository: &Arc<dyn McpTaskRepository>,
        task_id: &str,
        lease_owner: &str,
        run_id: &str,
        now: DateTime<Utc>,
    ) {
        let next = now + chrono::Duration::from_std(self.config.poll_interval).unwrap_or_default();
        if let Err(error) = repository
            .mark_notification_dispatched(
                task_id,
                lease_owner,
                run_id,
                &timestamp(next),
                &timestamp(Utc::now()),
            )
            .await
        {
            tracing::error!(task_id, %error, "could not record MCP notification run admission");
        }
    }

    async fn dead_letter_permanent(
        &self,
        repository: &Arc<dyn McpTaskRepository>,
        task_id: &str,
        lease_owner: &str,
        error: &str,
    ) {
        if let Err(storage_error) = repository
            .dead_letter_notification(task_id, lease_owner, error, true, &timestamp(Utc::now()))
            .await
        {
            tracing::error!(task_id, %storage_error, "could not dead-letter permanent MCP notification failure");
        }
    }

    async fn defer_for_capacity(
        &self,
        repository: &Arc<dyn McpTaskRepository>,
        task_id: &str,
        lease_owner: &str,
        task: &McpTaskRow,
        now: DateTime<Utc>,
        error: &str,
    ) {
        let delay = capacity_backoff(
            self.config.poll_interval,
            self.config.max_backoff,
            task.notification_capacity_wait_count,
            error,
        );
        let next = now + delay;
        tracing::warn!(task_id, capacity_wait = task.notification_capacity_wait_count.saturating_add(1), retry_ms = delay.num_milliseconds(), %error, "MCP task Agent notification is waiting for run capacity");
        if let Err(storage_error) = repository
            .defer_notification_capacity(
                task_id,
                lease_owner,
                &timestamp(next),
                error,
                &timestamp(Utc::now()),
            )
            .await
        {
            tracing::error!(task_id, %storage_error, "could not release capacity-deferred MCP notification");
        }
    }

    async fn retry_observed_notification(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        task_id: &str,
        lease_owner: &str,
        task: &McpTaskRow,
        now: DateTime<Utc>,
        error: &str,
    ) {
        if task.notification_attempt_count >= MAX_NOTIFICATION_ATTEMPTS {
            if let Err(storage_error) = repository
                .dead_letter_notification(
                    task_id,
                    lease_owner,
                    error,
                    false,
                    &timestamp(Utc::now()),
                )
                .await
            {
                tracing::error!(task_id, %storage_error, "could not dead-letter failed MCP notification run");
            }
            return;
        }
        let next = now + self.notification_backoff(task.notification_attempt_count);
        if let Err(storage_error) = repository
            .finish_notification_run(
                task_id,
                lease_owner,
                false,
                Some(&timestamp(next)),
                Some(error),
                &timestamp(Utc::now()),
            )
            .await
        {
            tracing::error!(task_id, %storage_error, "could not schedule MCP notification retry");
        }
    }

    async fn retry_notification(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        task_id: &str,
        lease_owner: &str,
        task: &McpTaskRow,
        now: DateTime<Utc>,
        error: &str,
        count_failure: bool,
    ) {
        let failures = task
            .notification_attempt_count
            .saturating_add(u32::from(count_failure));
        if count_failure && failures >= MAX_NOTIFICATION_ATTEMPTS {
            if let Err(storage_error) = repository
                .dead_letter_notification(task_id, lease_owner, error, true, &timestamp(Utc::now()))
                .await
            {
                tracing::error!(task_id, %storage_error, "could not dead-letter MCP notification");
            }
            return;
        }
        let next = now + self.notification_backoff(failures);
        if let Err(storage_error) = repository
            .release_notification_claim(
                task_id,
                lease_owner,
                &timestamp(next),
                Some(error),
                count_failure,
            )
            .await
        {
            tracing::error!(task_id, %storage_error, "could not release MCP notification claim");
        }
    }

    fn notification_backoff(&self, failures: u32) -> chrono::Duration {
        let multiplier = 1_u32.checked_shl(failures.min(16)).unwrap_or(u32::MAX);
        let seconds = self
            .config
            .poll_interval
            .as_secs()
            .saturating_mul(u64::from(multiplier))
            .min(self.config.max_backoff.as_secs())
            .max(1);
        chrono::Duration::seconds(i64::try_from(seconds).unwrap_or(i64::MAX))
    }

    #[must_use]
    pub fn start(self: Arc<Self>, shutdown: CancellationToken) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    result = self.run_once() => {
                        if let Err(error) = result {
                            tracing::error!(%error, "MCP task reconciliation cycle failed");
                        }
                    }
                }
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    () = tokio::time::sleep(self.config.poll_interval) => {}
                }
            }
        })
    }

    async fn poll_one(&self, repository: Arc<dyn McpTaskRepository>, task: McpTaskRow) {
        let now = Utc::now();
        let driver = self.drivers.get(&task.driver_name).await;
        let Some(driver) = driver else {
            self.release_poll_error(repository, &task, now, "MCP task driver is not registered")
                .await;
            return;
        };
        let reference = match task_reference(&task) {
            Ok(reference) => reference,
            Err(error) => {
                self.fail_poll_contract(repository, &task, error).await;
                return;
            }
        };
        let result = driver.get_status(&reference).await;
        match result {
            Ok(snapshot) => match normalize_snapshot(snapshot, MAX_RESULT_BYTES) {
                Ok(snapshot) => {
                    let next = next_poll_at(&snapshot, Utc::now());
                    let encoded = (
                        encode_optional(snapshot.result.as_ref(), MAX_RESULT_BYTES),
                        encode_optional(
                            snapshot.result_artifact.as_ref(),
                            MAX_AUXILIARY_JSON_BYTES,
                        ),
                        encode_optional(snapshot.input_required.as_ref(), MAX_AUXILIARY_JSON_BYTES),
                    );
                    let (result_json, result_artifact_json, input_required_json) = match encoded {
                        (Ok(result), Ok(artifact), Ok(input)) => (result, artifact, input),
                        (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
                            self.fail_poll_contract(repository, &task, error).await;
                            return;
                        }
                    };
                    let polled_at = timestamp(Utc::now());
                    let response = repository
                        .apply_snapshot(SnapshotApplyRequest {
                            task_id: &task.id,
                            lease_owner: &self.lease_owner,
                            status: status_name(snapshot.status),
                            result_json: result_json.as_deref(),
                            result_preview: snapshot.result_preview.as_deref(),
                            result_truncated: snapshot.result_truncated,
                            result_artifact_json: result_artifact_json.as_deref(),
                            input_required_json: input_required_json.as_deref(),
                            error: snapshot.error.as_deref(),
                            next_poll_at: next.as_deref(),
                            polled_at: &polled_at,
                        })
                        .await;
                    if let Err(error) = response {
                        tracing::warn!(task_id = %task.id, %error, "could not apply MCP task poll result");
                    }
                }
                Err(error) => self.fail_poll_contract(repository, &task, error).await,
            },
            Err(error) => {
                self.release_poll_error(repository, &task, Utc::now(), &error)
                    .await;
            }
        }
    }

    async fn fail_poll_contract(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        task: &McpTaskRow,
        error: String,
    ) {
        let now = Utc::now();
        if let Err(storage_error) = repository
            .apply_snapshot(SnapshotApplyRequest {
                task_id: &task.id,
                lease_owner: &self.lease_owner,
                status: "failed",
                result_json: None,
                result_preview: None,
                result_truncated: false,
                result_artifact_json: None,
                input_required_json: None,
                error: Some(&error),
                next_poll_at: None,
                polled_at: &timestamp(now),
            })
            .await
        {
            tracing::error!(task_id = %task.id, %storage_error, "could not persist terminal MCP contract error");
        }
    }

    async fn release_poll_error(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        task: &McpTaskRow,
        now: DateTime<Utc>,
        error: &str,
    ) {
        let exponent = task.consecutive_poll_error_count.min(16);
        let multiplier = 1u32 << exponent;
        let retry = self
            .config
            .poll_interval
            .saturating_mul(multiplier)
            .min(self.config.max_backoff);
        let next = now + chrono::Duration::from_std(retry).unwrap_or(chrono::Duration::seconds(30));
        if let Err(storage_error) = repository
            .release_claim(
                &task.id,
                &self.lease_owner,
                &timestamp(next),
                &error.chars().take(MAX_ERROR_CHARS).collect::<String>(),
            )
            .await
        {
            tracing::error!(task_id = %task.id, %storage_error, "could not release failed MCP poll claim");
        }
    }

    async fn cancel_one(&self, repository: Arc<dyn McpTaskRepository>, task: McpTaskRow) {
        let now = Utc::now();
        let driver = self.drivers.get(&task.driver_name).await;
        let reference = task_reference(&task);
        let result = match (driver, reference) {
            (Some(driver), Ok(reference)) => driver.cancel(&reference).await,
            (None, _) => Err("MCP task driver is not registered".into()),
            (_, Err(error)) => Err(error),
        };
        match result.and_then(|snapshot| {
            snapshot.validate()?;
            if !is_terminal(snapshot.status) {
                return Err("MCP task cancellation response is not terminal".into());
            }
            Ok(snapshot)
        }) {
            Ok(snapshot) => {
                let result_json = match encode_optional(snapshot.result.as_ref(), MAX_RESULT_BYTES)
                {
                    Ok(value) => value,
                    Err(error) => {
                        self.release_cancel_error(repository, &task, now, &error)
                            .await;
                        return;
                    }
                };
                if let Err(error) = repository
                    .apply_cancel_snapshot(
                        &task.id,
                        &self.lease_owner,
                        status_name(snapshot.status),
                        result_json.as_deref(),
                        snapshot.error.as_deref(),
                        &timestamp(Utc::now()),
                    )
                    .await
                {
                    tracing::warn!(task_id = %task.id, %error, "could not apply MCP cancellation result");
                }
            }
            Err(error) => {
                self.release_cancel_error(repository, &task, now, &error)
                    .await;
            }
        }
    }

    async fn release_cancel_error(
        &self,
        repository: Arc<dyn McpTaskRepository>,
        task: &McpTaskRow,
        now: DateTime<Utc>,
        error: &str,
    ) {
        let exponent = task.cancel_attempt_count.saturating_sub(1).min(16);
        let retry = self
            .config
            .poll_interval
            .saturating_mul(1u32 << exponent)
            .min(self.config.max_backoff);
        let next = now + chrono::Duration::from_std(retry).unwrap_or(chrono::Duration::seconds(30));
        if let Err(storage_error) = repository
            .release_cancel_claim(
                &task.id,
                &self.lease_owner,
                &timestamp(next),
                &error.chars().take(MAX_ERROR_CHARS).collect::<String>(),
            )
            .await
        {
            tracing::error!(task_id = %task.id, %storage_error, "could not release failed MCP cancellation claim");
        }
    }
}

fn task_reference(task: &McpTaskRow) -> Result<McpTaskReference, String> {
    let driver_data: Value = serde_json::from_str(&task.driver_data_json)
        .map_err(|error| format!("persisted MCP task driver data is invalid: {error}"))?;
    let reference = McpTaskReference {
        local_task_id: task.id.clone(),
        user_id: task.owner_id.clone(),
        thread_id: task.thread_id.clone(),
        server_name: task.server_id.clone(),
        remote_task_id: task.remote_task_id.clone(),
        driver_data,
    };
    reference.validate()?;
    Ok(reference)
}

fn submission_reference(
    request: &McpTaskSubmitRequest,
    submission: &McpTaskSubmission,
) -> McpTaskReference {
    McpTaskReference {
        local_task_id: request
            .tool_call_id
            .clone()
            .unwrap_or_else(|| format!("mcp-task-submit:{}", uuid::Uuid::new_v4().simple())),
        user_id: request.user_id.clone(),
        thread_id: request.thread_id.clone(),
        server_name: request.server_name.clone(),
        remote_task_id: submission.remote_task_id.clone(),
        driver_data: request.driver_data.clone(),
    }
}

fn merge_driver_data(request: &Value, submission: &Value) -> Result<String, String> {
    let mut merged = match request {
        Value::Object(map) => map.clone(),
        Value::Null => serde_json::Map::new(),
        _ => return Err("MCP task driver data must be a JSON object".into()),
    };
    match submission {
        Value::Object(map) => merged.extend(map.clone()),
        Value::Null => {}
        _ => return Err("MCP task driver response data must be a JSON object".into()),
    }
    encode_json(&Value::Object(merged), MAX_AUXILIARY_JSON_BYTES)
}

fn encode_optional(value: Option<&Value>, max_bytes: usize) -> Result<Option<String>, String> {
    value.map(|value| encode_json(value, max_bytes)).transpose()
}

fn encode_json(value: &Value, max_bytes: usize) -> Result<String, String> {
    let encoded = serde_json::to_string(value).map_err(|error| error.to_string())?;
    if encoded.len() > max_bytes {
        return Err(format!("MCP task JSON field exceeds {max_bytes} bytes"));
    }
    Ok(encoded)
}

fn normalize_snapshot(
    mut snapshot: McpTaskSnapshot,
    max_result_bytes: usize,
) -> Result<McpTaskSnapshot, String> {
    snapshot.validate()?;
    if let Some(error) = snapshot.error.take() {
        snapshot.error = Some(error.chars().take(MAX_ERROR_CHARS).collect());
    }
    if let Some(value) = snapshot.result.as_ref() {
        let encoded = serde_json::to_string(value).map_err(|error| error.to_string())?;
        if encoded.len() > max_result_bytes {
            let preview = match value {
                Value::String(text) => text.clone(),
                _ => encoded,
            };
            snapshot.result = None;
            snapshot.result_preview = Some(preview.chars().take(MAX_PREVIEW_CHARS).collect());
            snapshot.result_truncated = true;
        }
    }
    encode_optional(snapshot.result_artifact.as_ref(), MAX_AUXILIARY_JSON_BYTES)?;
    encode_optional(snapshot.input_required.as_ref(), MAX_AUXILIARY_JSON_BYTES)?;
    Ok(snapshot)
}

fn next_poll_at(snapshot: &McpTaskSnapshot, now: DateTime<Utc>) -> Option<String> {
    if !snapshot.status.is_pollable() {
        return None;
    }
    let seconds = snapshot
        .poll_after_seconds
        .filter(|value| value.is_finite() && *value > 0.0)
        .and_then(|value| Duration::try_from_secs_f64(value).ok())
        .map_or(5, |delay| {
            delay.as_secs() + u64::from(delay.subsec_nanos() > 0)
        })
        .min(MAX_POLL_AFTER_SECONDS);
    let seconds = if snapshot.status == McpTaskStatus::InputRequired {
        seconds.max(INPUT_REQUIRED_POLL_SECONDS)
    } else {
        seconds
    };
    Some(timestamp(
        now + chrono::Duration::seconds(i64::try_from(seconds).unwrap_or(i64::MAX)),
    ))
}

fn status_name(status: McpTaskStatus) -> &'static str {
    match status {
        McpTaskStatus::Submitted => "submitted",
        McpTaskStatus::Working => "working",
        McpTaskStatus::InputRequired => "input_required",
        McpTaskStatus::Completed => "completed",
        McpTaskStatus::Failed => "failed",
        McpTaskStatus::Cancelled => "cancelled",
    }
}

fn is_terminal(status: McpTaskStatus) -> bool {
    status.is_terminal()
}

fn bound_error(error: Option<String>) -> Option<String> {
    error.map(|error| error.chars().take(MAX_ERROR_CHARS).collect())
}

fn timestamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn capacity_backoff(
    poll_interval: Duration,
    max_backoff: Duration,
    previous_waits: u32,
    error: &str,
) -> chrono::Duration {
    let multiplier = u128::from(
        1_u32
            .checked_shl(previous_waits.min(16))
            .unwrap_or(u32::MAX),
    );
    let ceiling_ms = max_backoff.as_millis();
    let base_ms = poll_interval.as_millis();
    let hinted_ms = u128::from(
        error
            .split("retry_after_ms=")
            .nth(1)
            .and_then(|value| {
                value
                    .split(|character: char| !character.is_ascii_digit())
                    .next()
            })
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0),
    );
    let delay_ms = base_ms
        .saturating_mul(multiplier)
        .max(hinted_ms)
        .min(ceiling_ms)
        .max(1);
    chrono::Duration::milliseconds(i64::try_from(delay_ms).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::{capacity_backoff, McpTaskServiceSettings};
    use std::time::Duration;

    #[test]
    fn capacity_waits_back_off_without_exceeding_the_configured_ceiling() {
        let poll = Duration::from_secs(5);
        let ceiling = Duration::from_secs(60);
        assert_eq!(capacity_backoff(poll, ceiling, 0, "").num_seconds(), 5);
        assert_eq!(capacity_backoff(poll, ceiling, 1, "").num_seconds(), 10);
        assert_eq!(capacity_backoff(poll, ceiling, 4, "").num_seconds(), 60);
        assert_eq!(
            capacity_backoff(poll, ceiling, 0, "retry_after_ms=30000").num_seconds(),
            30
        );
        assert_eq!(
            capacity_backoff(poll, ceiling, 0, "retry_after_ms=120000").num_seconds(),
            60
        );
    }

    #[test]
    fn tracking_degradation_threshold_matches_alpha_bounds_and_default() {
        let mut settings = McpTaskServiceSettings::default();
        assert_eq!(settings.tracking_degraded_after_errors, 3);
        assert!(settings.validate().is_ok());

        settings.tracking_degraded_after_errors = 1;
        assert!(settings.validate().is_ok());
        settings.tracking_degraded_after_errors = 100;
        assert!(settings.validate().is_ok());
        settings.tracking_degraded_after_errors = 0;
        assert!(settings.validate().is_err());
        settings.tracking_degraded_after_errors = 101;
        assert!(settings.validate().is_err());
    }
}
