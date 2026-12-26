use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::{EvolutionError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct JobHandle {
    pub id: String,
    pub state: JobState,
    pub error: Option<String>,
    pub cancelled: Arc<AtomicUsize>,
}

impl JobHandle {
    pub fn cancel(&self) {
        self.cancelled.store(1, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst) != 0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    pub target: String,
    pub state: JobState,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct EvolutionScheduler {
    max_concurrent: usize,
    jobs: Arc<Mutex<HashMap<String, JobRecord>>>,
    running: Arc<AtomicUsize>,
    held: Arc<Mutex<Vec<String>>>,
    /// Cancellation flags of running handles, keyed by job id. Without this
    /// map `cancel()` only relabelled the journal record: the running job
    /// never saw a cancellation and later overwrote the label with a real
    /// terminal state.
    cancellations: Arc<Mutex<HashMap<String, Arc<AtomicUsize>>>>,
    /// Bounds in-flight jobs at the semaphore itself, independently of the
    /// bookkeeping counters. Callers must hold a permit for the whole run.
    permits: Arc<Semaphore>,
}

impl EvolutionScheduler {
    pub fn new(max_concurrent: usize) -> Self {
        let max_concurrent = max_concurrent.max(1);
        Self {
            max_concurrent,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            running: Arc::new(AtomicUsize::new(0)),
            held: Arc::new(Mutex::new(Vec::new())),
            cancellations: Arc::new(Mutex::new(HashMap::new())),
            permits: Arc::new(Semaphore::new(max_concurrent)),
        }
    }

    pub fn max_concurrent(&self) -> usize {
        self.max_concurrent
    }

    /// Try to take one of the bounded job slots. Fails immediately (never
    /// queues unboundedly) when `max_concurrent_jobs` slots are in use.
    pub fn try_acquire(&self) -> Result<OwnedSemaphorePermit> {
        Arc::clone(&self.permits).try_acquire_owned().map_err(|_| {
            EvolutionError::BudgetExhausted(format!(
                "{} evolution jobs are already running; the limit is {}",
                self.max_concurrent, self.max_concurrent
            ))
        })
    }

    /// Wait for a bounded job slot until the caller's cancellation completes.
    pub async fn acquire(&self) -> Result<OwnedSemaphorePermit> {
        Arc::clone(&self.permits)
            .acquire_owned()
            .await
            .map_err(|_| {
                EvolutionError::BudgetExhausted("the scheduler closed its job slots".into())
            })
    }

    pub fn available_permits(&self) -> usize {
        self.permits.available_permits()
    }

    pub fn running(&self) -> usize {
        self.running.load(Ordering::SeqCst)
    }

    pub fn jobs(&self) -> Vec<JobRecord> {
        let mut jobs: Vec<JobRecord> = self
            .jobs
            .lock()
            .map(|jobs| jobs.values().cloned().collect())
            .unwrap_or_default();
        jobs.sort_by(|left, right| left.id.cmp(&right.id));
        jobs
    }

    pub fn job(&self, id: &str) -> Option<JobRecord> {
        self.jobs.lock().ok().and_then(|jobs| jobs.get(id).cloned())
    }

    pub fn claim(&self, job_id: &str, target: &str) -> Result<JobHandle> {
        let mut held = self
            .held
            .lock()
            .map_err(|_| EvolutionError::Storage("the scheduler lock was poisoned".into()))?;
        let mut cancellations = self
            .cancellations
            .lock()
            .map_err(|_| EvolutionError::Storage("the scheduler lock was poisoned".into()))?;
        if held.iter().any(|entry| entry == target) {
            return Err(EvolutionError::TargetBusy {
                target: target.to_string(),
            });
        }
        if self.running() >= self.max_concurrent {
            return Err(EvolutionError::BudgetExhausted(format!(
                "{} evolution jobs are already running; the limit is {}",
                self.running(),
                self.max_concurrent
            )));
        }
        held.push(target.to_string());
        self.running.fetch_add(1, Ordering::SeqCst);
        let handle = JobHandle {
            id: job_id.to_string(),
            state: JobState::Running,
            error: None,
            cancelled: Arc::new(AtomicUsize::new(0)),
        };
        cancellations.insert(job_id.to_string(), Arc::clone(&handle.cancelled));
        self.record(JobRecord {
            id: job_id.to_string(),
            target: target.to_string(),
            state: JobState::Running,
            error: None,
        });
        Ok(handle)
    }

    pub fn finish(&self, job_id: &str, target: &str, state: JobState, error: Option<String>) {
        if let Ok(mut held) = self.held.lock() {
            held.retain(|entry| entry != target);
        }
        if let Ok(mut cancellations) = self.cancellations.lock() {
            cancellations.remove(job_id);
        }
        let mut current = self.running.load(Ordering::SeqCst);
        while let Some(next) = current.checked_sub(1) {
            match self.running.compare_exchange_weak(
                current,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break,
                Err(observed) => current = observed,
            }
        }
        // A cancelled job stays cancelled even if the work ignores the signal
        // and later reports success.
        let state = if state != JobState::Cancelled
            && self
                .job(job_id)
                .is_some_and(|record| record.state == JobState::Cancelled)
        {
            JobState::Cancelled
        } else {
            state
        };
        self.record(JobRecord {
            id: job_id.to_string(),
            target: target.to_string(),
            state,
            error,
        });
    }

    pub fn cancel(&self, job_id: &str) -> Result<()> {
        let record = self
            .job(job_id)
            .ok_or_else(|| EvolutionError::TargetNotFound(format!("job {job_id}")))?;
        if record.state != JobState::Running {
            return Err(EvolutionError::InvalidTransition(format!(
                "the job {job_id} is not running"
            )));
        }
        // Deliver the signal to the running pipeline, not just to the journal.
        let signalled = self
            .cancellations
            .lock()
            .ok()
            .and_then(|cancellations| cancellations.get(job_id).cloned())
            .is_some_and(|flag| {
                flag.store(1, Ordering::SeqCst);
                true
            });
        if !signalled {
            return Err(EvolutionError::TargetNotFound(format!(
                "the running handle for job {job_id}"
            )));
        }
        if let Ok(mut jobs) = self.jobs.lock() {
            if let Some(entry) = jobs.get_mut(job_id) {
                entry.state = JobState::Cancelled;
            }
        }
        Ok(())
    }

    fn record(&self, record: JobRecord) {
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.insert(record.id.clone(), record);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_can_only_be_held_by_one_job() {
        let scheduler = EvolutionScheduler::new(4);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        let error = scheduler.claim("job-2", "skill:release").unwrap_err();
        assert!(matches!(error, EvolutionError::TargetBusy { .. }));
    }

    #[test]
    fn a_different_target_is_allowed() {
        let scheduler = EvolutionScheduler::new(4);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        assert!(scheduler.claim("job-2", "skill:other").is_ok());
    }

    #[test]
    fn the_concurrency_limit_is_enforced() {
        let scheduler = EvolutionScheduler::new(1);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        let error = scheduler.claim("job-2", "skill:other").unwrap_err();
        assert!(matches!(error, EvolutionError::BudgetExhausted(_)));
    }

    #[test]
    fn finishing_a_job_releases_its_target() {
        let scheduler = EvolutionScheduler::new(1);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        scheduler.finish("job-1", "skill:release", JobState::Completed, None);
        assert_eq!(scheduler.running(), 0);
        assert!(scheduler.claim("job-2", "skill:release").is_ok());
    }

    #[test]
    fn a_job_can_be_cancelled_while_it_runs() {
        let scheduler = EvolutionScheduler::new(2);
        let handle = scheduler.claim("job-1", "skill:release").unwrap();
        assert!(!handle.is_cancelled());
        handle.cancel();
        assert!(handle.is_cancelled());
        scheduler.finish("job-1", "skill:release", JobState::Cancelled, None);
        assert_eq!(scheduler.job("job-1").unwrap().state, JobState::Cancelled);
    }

    #[test]
    fn cancelling_a_finished_job_is_refused() {
        let scheduler = EvolutionScheduler::new(2);
        let _handle = scheduler.claim("job-1", "skill:release").unwrap();
        scheduler.finish("job-1", "skill:release", JobState::Completed, None);
        assert!(scheduler.cancel("job-1").is_err());
    }

    #[test]
    fn cancelling_a_running_job_signals_it_and_stays_cancelled() {
        let scheduler = EvolutionScheduler::new(2);
        let handle = scheduler.claim("job-1", "skill:release").unwrap();
        scheduler
            .cancel("job-1")
            .expect("a running job can be cancelled");
        assert!(
            handle.is_cancelled(),
            "the running pipeline must observe the cancellation"
        );
        // The work may finish after the signal; the journal must not relabel
        // a cancelled job as successful.
        scheduler.finish("job-1", "skill:release", JobState::Completed, None);
        assert_eq!(scheduler.job("job-1").unwrap().state, JobState::Cancelled);
    }

    #[test]
    fn the_semaphore_bounds_in_flight_jobs_without_queueing() {
        let scheduler = EvolutionScheduler::new(1);
        let permit = scheduler.try_acquire().unwrap();
        assert_eq!(scheduler.available_permits(), 0);
        let error = scheduler.try_acquire().unwrap_err();
        assert!(matches!(error, EvolutionError::BudgetExhausted(_)));
        drop(permit);
        assert_eq!(scheduler.available_permits(), 1);
        assert!(scheduler.try_acquire().is_ok());
    }

    #[tokio::test]
    async fn a_waiting_job_receives_a_slot_when_the_first_job_finishes() {
        let scheduler = EvolutionScheduler::new(1);
        let permit = scheduler.try_acquire().unwrap();
        let waiter = scheduler.clone();
        let pending = tokio::spawn(async move { waiter.acquire().await });
        tokio::task::yield_now().await;
        scheduler.finish("job-1", "skill:release", JobState::Completed, None);
        drop(permit);
        let acquired = tokio::time::timeout(std::time::Duration::from_secs(1), pending)
            .await
            .expect("the waiting job must receive a released slot")
            .unwrap();
        assert!(acquired.is_ok());
    }
}
