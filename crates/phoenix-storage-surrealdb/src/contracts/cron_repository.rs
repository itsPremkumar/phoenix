//! Owner-scoped cron scheduling and execution history repository contract.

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

/// Compatibility view over the selected owner-scoped primary repository.
pub struct StoreCronRepository {
    repository: Arc<dyn CronRepository>,
}

impl StoreCronRepository {
    pub fn new(store: crate::Store, owner_id: impl Into<String>) -> Self {
        Self {
            repository: store.repositories().cron.scoped_to(&owner_id.into()),
        }
    }
}

macro_rules! delegate_cron {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $output:ty;)*) => {
        #[async_trait]
        impl CronRepository for StoreCronRepository {
            fn scoped_to(&self, owner_id: &str) -> Arc<dyn CronRepository> {
                self.repository.scoped_to(owner_id)
            }
            $(async fn $name(&self, $($arg: $ty),*) -> Result<$output> {
                self.repository.$name($($arg),*).await
            })*
        }
    };
}

delegate_cron! {
    create_cron_job(job: NewCronJob) -> CronJobRow;
    list_cron_jobs(limit: usize) -> Vec<CronJobRow>;
    get_cron_job(id: &str) -> Option<CronJobRow>;
    update_cron_job(id: &str, update: CronJobUpdate) -> CronJobRow;
    delete_cron_job(id: &str) -> bool;
    due_cron_jobs(now: DateTime<Utc>, limit: usize) -> Vec<CronJobRow>;
    record_cron_run(job_id: &str, thread_id: Option<ThreadId>, run_id: Option<String>, status: &str, error: Option<&str>, next_run_at: Option<String>) -> CronJobRunRow;
    list_cron_runs(job_id: &str, limit: usize) -> Vec<CronJobRunRow>;
}
