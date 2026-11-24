use crate::{CronJobRow, CronJobRunRow, CronJobUpdate, NewCronJob};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{Result, ThreadId};
use std::sync::Arc;

#[async_trait]
pub trait CronRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn CronRepository>;
    async fn create_cron_job(&self, job: NewCronJob) -> Result<CronJobRow>;
    async fn list_cron_jobs(&self, limit: usize) -> Result<Vec<CronJobRow>>;
    async fn get_cron_job(&self, id: &str) -> Result<Option<CronJobRow>>;
    async fn update_cron_job(&self, id: &str, update: CronJobUpdate) -> Result<CronJobRow>;
    async fn delete_cron_job(&self, id: &str) -> Result<bool>;
    async fn due_cron_jobs(&self, now: DateTime<Utc>, limit: usize) -> Result<Vec<CronJobRow>>;
    async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> Result<CronJobRunRow>;
    async fn list_cron_runs(&self, job_id: &str, limit: usize) -> Result<Vec<CronJobRunRow>>;
}
