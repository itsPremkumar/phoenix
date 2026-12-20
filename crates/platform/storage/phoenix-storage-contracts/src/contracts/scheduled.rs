use async_trait::async_trait;
use phoenix_core::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Active,
    Paused,
    Completed,
    Failed,
}

impl JobState {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobState::Active => "active",
            JobState::Paused => "paused",
            JobState::Completed => "completed",
            JobState::Failed => "failed",
        }
    }
    pub fn parse(value: &str) -> Self {
        match value {
            "paused" => JobState::Paused,
            "completed" => JobState::Completed,
            "failed" => JobState::Failed,
            _ => JobState::Active,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub schedule: String,
    pub schedule_kind: String,
    pub schedule_interval_seconds: Option<i64>,
    pub schedule_instant: Option<String>,
    pub schedule_cron: Option<String>,
    pub next_run_at: String,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub state: JobState,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub workdir: Option<String>,
    pub context_from: Option<String>,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct NewScheduledJob {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub schedule: String,
    pub schedule_kind: String,
    pub schedule_interval_seconds: Option<i64>,
    pub schedule_instant: Option<String>,
    pub schedule_cron: Option<String>,
    pub next_run_at: String,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub workdir: Option<String>,
    pub context_from: Option<String>,
    pub owner_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledRun {
    pub id: String,
    pub job_id: String,
    pub scheduled_instant: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: String,
    pub run_id: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedOccurrence {
    pub job: ScheduledJob,
    pub instant: String,
    pub next_run_at: Option<String>,
}

/// One keyset-paginated page of scheduled jobs.
///
/// `next_cursor` is opaque to callers: pass it back to
/// [`ScheduledJobRepository::list_scheduled_jobs_page`] to fetch the next page.
/// `None` means the page was the last one. The plain
/// [`ScheduledJobRepository::list_scheduled_jobs`] returns one bounded page;
/// this page type is how a caller walks every row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduledJobPage {
    pub jobs: Vec<ScheduledJob>,
    pub next_cursor: Option<String>,
}

/// Rows requested per page when draining scheduled jobs.
pub const SCHEDULED_JOB_PAGE_SIZE: usize = 500;
/// Hard cap on drained pages, so one request can never read without bound even
/// if the repository keeps reporting a next page.
pub const SCHEDULED_JOB_MAX_PAGES: usize = 100;

/// Read every scheduled job (optionally one state) through bounded keyset
/// pages. One [`ScheduledJobRepository::list_scheduled_jobs`] call only reads a
/// single page, so a caller that needs the whole set drains it here: each
/// statement is limited, and the total is capped at
/// `SCHEDULED_JOB_PAGE_SIZE * SCHEDULED_JOB_MAX_PAGES` rows.
pub async fn drain_scheduled_jobs(
    repository: &dyn ScheduledJobRepository,
    state: Option<&str>,
) -> Result<Vec<ScheduledJob>> {
    let mut jobs = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..SCHEDULED_JOB_MAX_PAGES {
        let page = repository
            .list_scheduled_jobs_page(cursor.as_deref(), SCHEDULED_JOB_PAGE_SIZE, state)
            .await?;
        jobs.extend(page.jobs);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return Ok(jobs),
        }
    }
    Ok(jobs)
}

#[async_trait]
pub trait ScheduledJobRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ScheduledJobRepository>;
    async fn create_scheduled_job(&self, job: &NewScheduledJob) -> Result<()>;
    /// `limit` is clamped by the implementation; `offset` skips that many rows.
    async fn list_scheduled_jobs(&self, limit: usize, offset: usize) -> Result<Vec<ScheduledJob>>;
    /// Keyset-paginated listing ordered exactly like [`Self::list_scheduled_jobs`]
    /// (`created_at DESC, record_id DESC`). `cursor` is an opaque value from a
    /// previous [`ScheduledJobPage::next_cursor`]; `limit` is clamped by the
    /// implementation. `state` optionally filters by job state.
    async fn list_scheduled_jobs_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
        state: Option<&str>,
    ) -> Result<ScheduledJobPage>;
    async fn get_scheduled_job(&self, id: &str) -> Result<Option<ScheduledJob>>;
    async fn set_scheduled_job_state(&self, id: &str, state: JobState) -> Result<()>;
    /// Atomically replace a job's editable definition and, when `state` is
    /// set, its lifecycle state. `job.id` selects the row; the repository's
    /// owner scope decides authorization. Run history, deliveries and
    /// incidents keyed by the job id are untouched, and `last_run_at` /
    /// `last_status` are preserved. Returns the row after the update, or
    /// `None` when the job does not exist in scope.
    ///
    /// The whole change is one transaction: a failed write leaves the
    /// previous row intact. Lifecycle rules (a finished job does not change
    /// state again) belong to the caller, exactly as they do for
    /// [`Self::set_scheduled_job_state`]. The default implementation reports
    /// the capability as unavailable so repositories without mutable job rows
    /// keep compiling.
    async fn update_scheduled_job(
        &self,
        id: &str,
        job: &NewScheduledJob,
        state: Option<JobState>,
    ) -> Result<Option<ScheduledJob>> {
        let _ = (id, job, state);
        Err(phoenix_core::PhoenixError::Unavailable(
            "this scheduled-job repository does not support updates".into(),
        ))
    }
    async fn queue_scheduled_job_now(&self, id: &str, now: &str) -> Result<bool>;
    async fn remove_scheduled_job(&self, id: &str) -> Result<bool>;
    async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> Result<Option<ClaimedOccurrence>>;
    async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> Result<()>;
    async fn interrupt_stale_scheduled_runs(&self, older_than: &str, detail: &str)
        -> Result<usize>;
    async fn list_scheduled_runs(&self, job_id: &str, limit: usize) -> Result<Vec<ScheduledRun>>;
}
