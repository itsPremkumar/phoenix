use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use phoenix_agent::{AgentRunner, AgentStreamEvent};
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_scheduler::cron::CronSchedule;
use phoenix_storage_surrealdb::{CronJobRow, CronJobUpdate, CronRepository, Store};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct SchedulerSettings {
    pub tick: Duration,
    pub max_concurrency: usize,
    pub run_timeout: Duration,
    pub catch_up: bool,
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SchedulerTick {
    pub due: usize,
    pub ran: usize,
    pub failed: usize,
    pub skipped: Vec<(String, String)>,
}

pub struct CronScheduler {
    store: Store,
    cron_repository: Option<Arc<dyn CronRepository>>,
    agent: Arc<AgentRunner>,
    settings: SchedulerSettings,
}

impl CronScheduler {
    pub fn new(store: Store, agent: Arc<AgentRunner>, settings: SchedulerSettings) -> Self {
        Self {
            store,
            cron_repository: None,
            agent,
            settings,
        }
    }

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

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub async fn run(&self, cancellation: CancellationToken) {
        let mut ticker = tokio::time::interval(self.settings.tick);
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

    // Keep the re-arm timestamp for the outcome record too. Passing None to
    // record_cron_run clears next_run_at and permanently hides the job from
    // due_cron_jobs after its first run (QA-122).
    let next_run_at = schedule.next_after(now).map(|at| at.to_rfc3339());
    update_cron_job(
        store,
        cron_repository,
        &job.id,
        CronJobUpdate {
            next_run_at: Some(next_run_at.clone()),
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

    // The job's model, when set, is the turn's model; the configured default
    // is only the fallback.
    let agent = match job
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
    {
        Some(model) => agent.with_model_override(model)?,
        None => agent.clone(),
    };

    // The cancellation token must reach the turn: on timeout it is cancelled
    // so the run stops instead of continuing unobserved in the background.
    let cancellation = CancellationToken::new();
    let mut events = agent.execute_turn_stream_cancellable(
        thread_id,
        job.prompt.clone(),
        cancellation.clone(),
    );
    let outcome = match tokio::time::timeout(settings.run_timeout, async {
        let mut failure = None;
        while let Some(event) = events.recv().await {
            if let AgentStreamEvent::Error { message, .. } = event {
                failure = Some(message);
            }
        }
        match failure {
            Some(message) => Err(PhoenixError::Internal(message)),
            None => Ok(()),
        }
    })
    .await
    {
        Ok(result) => result,
        Err(_) => {
            cancellation.cancel();
            Err(PhoenixError::Internal(format!(
                "the scheduled run exceeded its {} second budget",
                settings.run_timeout.as_secs()
            )))
        }
    };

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
                next_run_at.clone(),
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
                next_run_at,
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

async fn create_thread(store: &Store, job: &CronJobRow) -> Result<ThreadId> {
    let thread_id = ThreadId::new();
    let title = format!("Scheduled: {}", job.name);
    // `owner_id` is not a workspace: the thread's workspace stays unset unless
    // the job actually carries one, and ownership comes from the store scope.
    store.create_thread(thread_id, Some(&title), None).await?;
    Ok(thread_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::NewCronJob;

    fn settings() -> SchedulerSettings {
        SchedulerSettings {
            tick: Duration::from_millis(50),
            max_concurrency: 2,
            run_timeout: Duration::from_secs(30),
            catch_up: false,
            max_catch_up_age: Duration::from_secs(3600),
        }
    }

    async fn test_store() -> Store {
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .expect("the isolated SurrealDB test store is configured")
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
    }

    #[test]
    fn the_default_settings_are_bounded() {
        let defaults = SchedulerSettings::default();
        assert!(defaults.max_concurrency >= 1);
        assert!(defaults.tick.as_secs() >= 1);
    }

    #[tokio::test]
    async fn a_job_is_due_only_after_its_next_run_time() {
        let store = test_store().await;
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
        let store = test_store().await;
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
