//! Backend-neutral persistence contract for the cron API and scheduler.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{Result, ThreadId};
use std::sync::Arc;

use crate::{CronJobRow, CronJobRunRow, CronJobUpdate, NewCronJob, Store};

/// Owner-scoped persistence for cron jobs and their execution history.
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

/// Compatibility adapter for SQLite's cron tables.
///
/// The legacy methods query installation-wide tables. This adapter applies the
/// authenticated owner at the API boundary and only passes through rows that
/// belong to that owner; newly-created rows always receive the bound owner.
pub struct StoreCronRepository {
    store: Store,
    owner_id: String,
}

impl StoreCronRepository {
    pub fn new(store: Store, owner_id: impl Into<String>) -> Self {
        Self {
            store,
            owner_id: owner_id.into(),
        }
    }
}

#[async_trait]
impl CronRepository for StoreCronRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn CronRepository> {
        Arc::new(Self::new(self.store.clone(), owner_id))
    }

    async fn create_cron_job(&self, mut job: NewCronJob) -> Result<CronJobRow> {
        job.owner_id = Some(self.owner_id.clone());
        Store::create_cron_job(&self.store, job).await
    }

    async fn list_cron_jobs(&self, limit: usize) -> Result<Vec<CronJobRow>> {
        Store::list_cron_jobs_for_owner(&self.store, &self.owner_id, limit).await
    }

    async fn get_cron_job(&self, id: &str) -> Result<Option<CronJobRow>> {
        Ok(Store::get_cron_job(&self.store, id)
            .await?
            .filter(|j| j.owner_id.as_deref() == Some(self.owner_id.as_str())))
    }

    async fn update_cron_job(&self, id: &str, update: CronJobUpdate) -> Result<CronJobRow> {
        if self.get_cron_job(id).await?.is_none() {
            return Err(phoenix_core::PhoenixError::NotFound {
                entity: "cron job",
                id: id.to_owned(),
            });
        }
        Store::update_cron_job(&self.store, id, update).await
    }

    async fn delete_cron_job(&self, id: &str) -> Result<bool> {
        if self.get_cron_job(id).await?.is_none() {
            return Ok(false);
        }
        Store::delete_cron_job(&self.store, id).await
    }

    async fn due_cron_jobs(&self, now: DateTime<Utc>, limit: usize) -> Result<Vec<CronJobRow>> {
        Store::due_cron_jobs_for_owner(&self.store, &self.owner_id, now, limit).await
    }

    async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> Result<CronJobRunRow> {
        if self.get_cron_job(job_id).await?.is_none() {
            return Err(phoenix_core::PhoenixError::NotFound {
                entity: "cron job",
                id: job_id.to_owned(),
            });
        }
        Store::record_cron_run(
            &self.store,
            job_id,
            thread_id,
            run_id,
            status,
            error,
            next_run_at,
        )
        .await
    }

    async fn list_cron_runs(&self, job_id: &str, limit: usize) -> Result<Vec<CronJobRunRow>> {
        if self.get_cron_job(job_id).await?.is_none() {
            return Ok(Vec::new());
        }
        Store::list_cron_runs(&self.store, job_id, limit).await
    }
}
