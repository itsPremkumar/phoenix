//! Scheduled job lifecycle, fenced occurrences, and execution receipt contract.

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

#[async_trait]
pub trait ScheduledJobRepository: Send + Sync {
    /// Return a view that can only access jobs owned by `owner_id`.
    ///
    /// An unscoped repository is reserved for trusted installation workers; API
    /// handlers must bind the repository to the authenticated owner first.
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ScheduledJobRepository>;
    async fn create_scheduled_job(&self, job: &NewScheduledJob) -> Result<()>;
    async fn list_scheduled_jobs(&self) -> Result<Vec<ScheduledJob>>;
    async fn get_scheduled_job(&self, id: &str) -> Result<Option<ScheduledJob>>;
    async fn set_scheduled_job_state(&self, id: &str, state: JobState) -> Result<()>;
    /// Put an active job at the head of the durable due queue for the worker to claim.
    /// Returns false when the job is inactive or already has an in-flight occurrence.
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
    /// Mark occurrences that stayed running past the worker's execution lease as interrupted.
    /// This is an at-most-once recovery path: it records an ambiguous outcome rather than
    /// silently replaying work that may already have performed external side effects.
    async fn interrupt_stale_scheduled_runs(&self, older_than: &str, detail: &str)
        -> Result<usize>;
    async fn list_scheduled_runs(&self, job_id: &str, limit: usize) -> Result<Vec<ScheduledRun>>;
}
