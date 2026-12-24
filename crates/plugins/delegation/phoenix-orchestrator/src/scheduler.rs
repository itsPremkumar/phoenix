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
                    if let Err(error) = self.tick_once_with_cancellation(cancellation.clone()).await {
                        tracing::warn!(error = %error, "the scheduler tick failed");
                    }
                }
            }
        }
    }

    pub async fn tick_once(&self) -> Result<SchedulerTick> {
        self.tick_once_with_cancellation(CancellationToken::new())
            .await
    }

    async fn tick_once_with_cancellation(
        &self,
        cancellation: CancellationToken,
    ) -> Result<SchedulerTick> {
        let now = Utc::now();
        let jobs_future = async {
            match &self.cron_repository {
                Some(repository) => repository.due_cron_jobs(now, 100).await,
                None => self.store.due_cron_jobs(now, 100).await,
            }
        };
        let jobs = tokio::select! {
            _ = cancellation.cancelled() => return Ok(SchedulerTick::default()),
            result = jobs_future => result?,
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
            let permit = tokio::select! {
                _ = cancellation.cancelled() => {
                    tick.skipped.push((job.id, "scheduler shutdown before dispatch".into()));
                    continue;
                }
                result = semaphore.clone().acquire_owned() => match result {
                    Ok(permit) => permit,
                    Err(_) => break,
                }
            };
            let store = self.store.clone();
            let cron_repository = self.cron_repository.clone();
            let agent = self.agent.clone();
            let settings = self.settings.clone();
            let job_cancellation = cancellation.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let job_id = job.id.clone();
                let outcome = run_job(
                    &store,
                    cron_repository.as_deref(),
                    &agent,
                    &settings,
                    job,
                    job_cancellation,
                )
                .await;
                (job_id, outcome)
            }));
        }
        for handle in handles {
            match handle.await {
                Ok((_, Ok(CronJobOutcome::Completed))) => tick.ran += 1,
                Ok((id, Ok(CronJobOutcome::Interrupted))) => {
                    tick.skipped
                        .push((id, "the scheduler shut down during this run".into()));
                }
                Ok((id, Ok(CronJobOutcome::Skipped(reason)))) => {
                    tick.skipped.push((id, reason));
                }
                Ok((id, Ok(CronJobOutcome::Failed(error)))) => {
                    tick.failed += 1;
                    tracing::warn!(job = %id, %error, "a scheduled job failed");
                }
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
    shutdown: CancellationToken,
) -> Result<CronJobOutcome> {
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
        return Ok(CronJobOutcome::Skipped(
            "the job was overdue and catch-up is off".into(),
        ));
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
    let cancellation = shutdown.child_token();
    let mut events =
        agent.execute_turn_stream_cancellable(thread_id, job.prompt.clone(), cancellation.clone());
    let outcome = wait_for_turn(
        &mut events,
        settings.run_timeout,
        shutdown,
        cancellation.clone(),
    )
    .await;

    match outcome {
        CronJobOutcome::Completed => {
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
            Ok(CronJobOutcome::Completed)
        }
        CronJobOutcome::Failed(error) => {
            record_cron_run(
                store,
                cron_repository,
                &job.id,
                Some(thread_id),
                None,
                "failed",
                Some(error.as_str()),
                next_run_at,
            )
            .await?;
            Ok(CronJobOutcome::Failed(error))
        }
        CronJobOutcome::Skipped(reason) => Ok(CronJobOutcome::Skipped(reason)),
        CronJobOutcome::Interrupted => {
            record_cron_run(
                store,
                cron_repository,
                &job.id,
                Some(thread_id),
                None,
                "interrupted",
                Some("the scheduler shut down while the agent turn was active"),
                next_run_at,
            )
            .await?;
            Ok(CronJobOutcome::Interrupted)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CronJobOutcome {
    Completed,
    Failed(String),
    Skipped(String),
    Interrupted,
}

async fn wait_for_turn(
    events: &mut tokio::sync::mpsc::Receiver<AgentStreamEvent>,
    timeout: Duration,
    shutdown: CancellationToken,
    turn_cancellation: CancellationToken,
) -> CronJobOutcome {
    let completion = async {
        loop {
            match events.recv().await {
                Some(AgentStreamEvent::Completed { .. }) => return CronJobOutcome::Completed,
                Some(AgentStreamEvent::Error {
                    cancelled: true, ..
                }) => return CronJobOutcome::Interrupted,
                Some(AgentStreamEvent::Error {
                    message,
                    cancelled: false,
                }) => return CronJobOutcome::Failed(message),
                Some(_) => {}
                None => {
                    return CronJobOutcome::Failed(
                        "the agent event stream ended without a terminal event".into(),
                    );
                }
            }
        }
    };
    tokio::select! {
        biased;
        outcome = tokio::time::timeout(timeout, completion) => match outcome {
            Ok(outcome) => outcome,
            Err(_) => {
                turn_cancellation.cancel();
                CronJobOutcome::Failed(format!(
                    "the scheduled run exceeded its {} second budget",
                    timeout.as_secs()
                ))
            }
        },
        _ = shutdown.cancelled() => {
            turn_cancellation.cancel();
            CronJobOutcome::Interrupted
        }
    }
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

    async fn test_store() -> Result<Store> {
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await?;
        Ok(repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE))
    }

    #[test]
    fn the_default_settings_are_bounded() {
        let defaults = SchedulerSettings::default();
        assert!(defaults.max_concurrency >= 1);
        assert!(defaults.tick.as_secs() >= 1);
    }

    #[tokio::test]
    async fn scheduler_shutdown_interrupts_an_active_turn() {
        let (_sender, mut events) = tokio::sync::mpsc::channel(1);
        let shutdown = CancellationToken::new();
        let turn_cancellation = shutdown.child_token();
        let shutdown_signal = shutdown.clone();
        let signal_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1)).await;
            shutdown_signal.cancel();
        });

        let outcome = wait_for_turn(
            &mut events,
            Duration::from_secs(60),
            shutdown,
            turn_cancellation.clone(),
        )
        .await;
        let signal_result = signal_task.await;

        assert_eq!(outcome, CronJobOutcome::Interrupted);
        assert!(turn_cancellation.is_cancelled());
        assert!(signal_result.is_ok());
    }

    #[tokio::test]
    async fn run_timeout_cancels_the_turn() {
        let (_sender, mut events) = tokio::sync::mpsc::channel(1);
        let shutdown = CancellationToken::new();
        let turn_cancellation = CancellationToken::new();

        let outcome = wait_for_turn(
            &mut events,
            Duration::from_millis(1),
            shutdown,
            turn_cancellation.clone(),
        )
        .await;

        assert!(matches!(outcome, CronJobOutcome::Failed(_)));
        assert!(turn_cancellation.is_cancelled());
    }

    #[tokio::test]
    async fn completed_turns_end_the_event_wait() {
        let (sender, mut events) = tokio::sync::mpsc::channel(1);
        let sent = sender
            .send(AgentStreamEvent::Completed {
                message_id: "message-1".into(),
                run_id: "run-1".into(),
            })
            .await;
        assert!(sent.is_ok());

        let outcome = wait_for_turn(
            &mut events,
            Duration::from_secs(1),
            CancellationToken::new(),
            CancellationToken::new(),
        )
        .await;

        assert_eq!(outcome, CronJobOutcome::Completed);
    }

    #[tokio::test]
    async fn failed_turn_errors_are_not_reported_as_success() {
        let (sender, mut events) = tokio::sync::mpsc::channel(1);
        let sent = sender
            .send(AgentStreamEvent::Error {
                message: "provider failed".into(),
                cancelled: false,
            })
            .await;
        assert!(sent.is_ok());

        let outcome = wait_for_turn(
            &mut events,
            Duration::from_secs(1),
            CancellationToken::new(),
            CancellationToken::new(),
        )
        .await;

        assert_eq!(outcome, CronJobOutcome::Failed("provider failed".into()));
    }

    #[tokio::test]
    async fn a_stream_without_a_terminal_event_is_a_failure() {
        let (sender, mut events) = tokio::sync::mpsc::channel(1);
        drop(sender);

        let outcome = wait_for_turn(
            &mut events,
            Duration::from_secs(1),
            CancellationToken::new(),
            CancellationToken::new(),
        )
        .await;

        assert!(matches!(outcome, CronJobOutcome::Failed(_)));
    }

    #[tokio::test]
    async fn a_job_is_due_only_after_its_next_run_time() -> Result<()> {
        let store = test_store().await?;
        let schedule = CronSchedule::parse("0 3 * * *", "UTC")
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        let next = schedule.next_after(Utc::now()).ok_or_else(|| {
            PhoenixError::Invalid("the valid cron schedule has no next run time".into())
        })?;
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
            .await?;

        let not_due = store.due_cron_jobs(Utc::now(), 10).await?;
        assert!(not_due.is_empty(), "the job is not due yet");
        Ok(())
    }

    #[tokio::test]
    async fn a_past_job_is_due() -> Result<()> {
        let store = test_store().await?;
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
            .await?;

        let due = store.due_cron_jobs(Utc::now(), 10).await?;
        assert_eq!(due.len(), 1);
        Ok(())
    }
}
