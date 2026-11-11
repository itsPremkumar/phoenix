//! The wall-clock scheduler.
//!
//! Phoenix stored cron-shaped rows for a long time but nothing ever evaluated them, so a
//! "scheduled" job was an inert row. This module is the thing that makes those rows
//! real.
//!
//! Three properties matter more than the scheduling itself:
//!
//! * **A scheduled job has no privileged path.** It runs through the same
//!   [`AgentRunner`] an operator drives, with the same tools, the same budget and the
//!   same approval rules. A job that could do more than an interactive turn would be a
//!   way around the approval flow, not a feature.
//! * **A failure is isolated.** One job that errors does not stop the loop, and does
//!   not stop the other jobs. The error is recorded on the job, and `phoenix doctor`
//!   reports it.
//! * **The next fire time is written before the job runs.** A crash in the middle of a
//!   run must not make the job fire twice on the next start. A row whose `next_run_at`
//!   is far in the past is a row whose scheduler died; `phoenix doctor --fix` repairs
//!   it.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use phoenix_agent::AgentRunner;
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_scheduler::cron::CronSchedule;
use phoenix_storage_surrealdb::{CronJobRow, CronJobUpdate, CronRepository, Store};
use tokio_util::sync::CancellationToken;

/// The settings the scheduler runs with.
#[derive(Debug, Clone)]
pub struct SchedulerSettings {
    /// How often the scheduler looks for a job that is due.
    pub tick: Duration,
    /// How many jobs may run at the same time.
    pub max_concurrency: usize,
    /// The wall-clock budget for one scheduled run.
    pub run_timeout: Duration,
    /// Fire the runs that were missed while Phoenix was stopped.
    pub catch_up: bool,
    /// How far in the past a job may be and still fire. A job that is older than this is
    /// skipped rather than run late.
    pub max_catch_up_age: Duration,
}

impl Default for SchedulerSettings {
    fn default() -> Self {
        Self {
            tick: Duration::from_secs(30),
            max_concurrency: 4,
            run_timeout: Duration::from_secs(3600),
            catch_up: false,
            max_catch_up_age: Duration::from_secs(3600),
        }
    }
}

/// What one tick did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SchedulerTick {
    /// The jobs that were due.
    pub due: usize,
    /// The jobs that ran.
    pub ran: usize,
    /// The jobs that failed.
    pub failed: usize,
    /// The jobs that were skipped, with the reason.
    pub skipped: Vec<(String, String)>,
}

/// The scheduler.
pub struct CronScheduler {
    store: Store,
    cron_repository: Option<Arc<dyn CronRepository>>,
    agent: Arc<AgentRunner>,
    settings: SchedulerSettings,
}

impl CronScheduler {
    /// Build a scheduler.
    pub fn new(store: Store, agent: Arc<AgentRunner>, settings: SchedulerSettings) -> Self {
        Self {
            store,
            cron_repository: None,
            agent,
            settings,
        }
    }

    /// Build a scheduler whose cron definitions and run history use a selected backend.
    ///
    /// Thread creation and agent execution still use `store`; this constructor only
    /// replaces cron persistence and is not a full SurrealDB runtime by itself.
    pub fn with_repository(
        store: Store,
        cron_repository: Arc<dyn CronRepository>,
        agent: Arc<AgentRunner>,
        settings: SchedulerSettings,
    ) -> Self {
        Self {
            store,
            cron_repository: Some(cron_repository),
            agent,
            settings,
        }
    }

    /// The store the scheduler reads and writes.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Run the scheduler until the cancellation token is cancelled.
    ///
    /// A tick that panics or errors does not stop the loop: the next tick still runs.
    pub async fn run(&self, cancellation: CancellationToken) {
        let mut ticker = tokio::time::interval(self.settings.tick);
        // The first tick fires immediately; that is how a job that came due while
        // Phoenix was stopped gets picked up.
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = cancellation.cancelled() => break,
                _ = ticker.tick() => {
                    if let Err(error) = self.tick_once().await {
                        tracing::warn!(error = %error, "the scheduler tick failed");
                    }
                }
            }
        }
    }

    /// Evaluate the due jobs once.
    pub async fn tick_once(&self) -> Result<SchedulerTick> {
        let now = Utc::now();
        let jobs = match &self.cron_repository {
            Some(repository) => repository.due_cron_jobs(now, 100).await?,
            None => self.store.due_cron_jobs(now, 100).await?,
        };
        if jobs.is_empty() {
            return Ok(SchedulerTick::default());
        }
        let mut tick = SchedulerTick {
            due: jobs.len(),
            ..SchedulerTick::default()
        };
        let permits = self.settings.max_concurrency.clamp(1, 32);
        let semaphore = Arc::new(tokio::sync::Semaphore::new(permits));
        let mut handles = Vec::new();
        for job in jobs {
            let permit = match semaphore.clone().acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => break,
            };
            let store = self.store.clone();
            let cron_repository = self.cron_repository.clone();
            let agent = self.agent.clone();
            let settings = self.settings.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let job_id = job.id.clone();
                let outcome =
                    run_job(&store, cron_repository.as_deref(), &agent, &settings, job).await;
                (job_id, outcome)
            }));
        }
        for handle in handles {
            match handle.await {
                Ok((_, Ok(()))) => tick.ran += 1,
                Ok((id, Err(error))) => {
                    tick.failed += 1;
                    tracing::warn!(job = %id, error = %error, "a scheduled job failed");
                }
                Err(error) => {
                    tick.failed += 1;
                    tracing::warn!(error = %error, "a scheduled job panicked");
                }
            }
        }
        Ok(tick)
    }
}

/// Run one job.
async fn run_job(
    store: &Store,
    cron_repository: Option<&dyn CronRepository>,
    agent: &AgentRunner,
    settings: &SchedulerSettings,
    job: CronJobRow,
) -> Result<()> {
    let schedule = CronSchedule::parse(&job.expression, &job.timezone)
        .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
    let now = Utc::now();

    // A job that is badly overdue is skipped rather than run late. Running a week-old
    // "send the daily summary" job a week late is worse than not running it.
    let overdue = job
        .next_run_at
        .as_deref()
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|value| now.signed_duration_since(value.with_timezone(&Utc)))
        .filter(|age| age.num_seconds() > settings.max_catch_up_age.as_secs() as i64)
        .is_some();
    if overdue && !settings.catch_up {
        let next = schedule.next_after(now);
        record_cron_run(
            store,
            cron_repository,
            &job.id,
            None,
            None,
            "skipped",
            Some("the job was overdue and catch-up is off"),
            next.map(|at| at.to_rfc3339()),
        )
        .await?;
        return Ok(());
    }

    // The next fire time is written before the job runs, so a crash cannot make it fire
    // twice.
    let next = schedule.next_after(now);
    update_cron_job(
        store,
        cron_repository,
        &job.id,
        CronJobUpdate {
            next_run_at: Some(next.map(|at| at.to_rfc3339())),
            ..CronJobUpdate::default()
        },
    )
    .await?;

    let thread_id = match job.session_mode.as_str() {
        "reuse" => match job
            .thread_id
            .as_deref()
            .and_then(|value| value.parse().ok())
        {
            Some(thread) => thread,
            None => create_thread(store, &job).await?,
        },
        _ => create_thread(store, &job).await?,
    };

    let cancellation = CancellationToken::new();
    let timeout = tokio::time::timeout(
        settings.run_timeout,
        agent.execute_turn(thread_id, &job.prompt),
    );
    let outcome = match timeout.await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(PhoenixError::Internal(format!(
            "the scheduled run exceeded its {} second budget",
            settings.run_timeout.as_secs()
        ))),
    };
    let _ = &cancellation;

    match &outcome {
        Ok(()) => {
            record_cron_run(
                store,
                cron_repository,
                &job.id,
                Some(thread_id),
                None,
                "completed",
                None,
                None,
            )
            .await?;
        }
        Err(error) => {
            record_cron_run(
                store,
                cron_repository,
                &job.id,
                Some(thread_id),
                None,
                "failed",
                Some(&error.to_string()),
                None,
            )
            .await?;
        }
    }
    outcome
}

async fn update_cron_job(
    store: &Store,
    cron_repository: Option<&dyn CronRepository>,
    job_id: &str,
    update: CronJobUpdate,
) -> Result<()> {
    match cron_repository {
        Some(repository) => repository.update_cron_job(job_id, update).await?,
        None => store.update_cron_job(job_id, update).await?,
    };
    Ok(())
}

async fn record_cron_run(
    store: &Store,
    cron_repository: Option<&dyn CronRepository>,
    job_id: &str,
    thread_id: Option<ThreadId>,
    run_id: Option<String>,
    status: &str,
    error: Option<&str>,
    next_run_at: Option<String>,
) -> Result<()> {
    match cron_repository {
        Some(repository) => {
            repository
                .record_cron_run(job_id, thread_id, run_id, status, error, next_run_at)
                .await?;
        }
        None => {
            store
                .record_cron_run(job_id, thread_id, run_id, status, error, next_run_at)
                .await?;
        }
    }
    Ok(())
}

/// Create the thread a scheduled run writes into.
async fn create_thread(store: &Store, job: &CronJobRow) -> Result<ThreadId> {
    let thread_id = ThreadId::new();
    let title = format!("Scheduled: {}", job.name);
    store
        .create_thread(thread_id, Some(&title), job.owner_id.as_deref())
        .await?;
    Ok(thread_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::NewCronJob;
    use tempfile::tempdir;

    fn settings() -> SchedulerSettings {
        SchedulerSettings {
            tick: Duration::from_millis(50),
            max_concurrency: 2,
            run_timeout: Duration::from_secs(30),
            catch_up: false,
            max_catch_up_age: Duration::from_secs(3600),
        }
    }

    #[test]
    fn the_default_settings_are_bounded() {
        let defaults = SchedulerSettings::default();
        assert!(defaults.max_concurrency >= 1);
        assert!(defaults.tick.as_secs() >= 1);
    }

    #[tokio::test]
    async fn a_job_is_due_only_after_its_next_run_time() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("cron.db")).unwrap();
        let schedule = CronSchedule::parse("0 3 * * *", "UTC").unwrap();
        let next = schedule.next_after(Utc::now()).unwrap();
        store
            .create_cron_job(NewCronJob {
                name: "nightly".into(),
                expression: "0 3 * * *".into(),
                timezone: "UTC".into(),
                prompt: "summarise".into(),
                session_mode: "new".into(),
                next_run_at: Some(next.to_rfc3339()),
                ..NewCronJob::default()
            })
            .await
            .unwrap();

        let not_due = store.due_cron_jobs(Utc::now(), 10).await.unwrap();
        assert!(not_due.is_empty(), "the job is not due yet");
    }

    #[tokio::test]
    async fn a_past_job_is_due() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("cron.db")).unwrap();
        store
            .create_cron_job(NewCronJob {
                name: "nightly".into(),
                expression: "0 3 * * *".into(),
                timezone: "UTC".into(),
                prompt: "summarise".into(),
                session_mode: "new".into(),
                next_run_at: Some((Utc::now() - chrono::Duration::minutes(1)).to_rfc3339()),
                ..NewCronJob::default()
            })
            .await
            .unwrap();

        let due = store.due_cron_jobs(Utc::now(), 10).await.unwrap();
        assert_eq!(due.len(), 1);
    }
}
