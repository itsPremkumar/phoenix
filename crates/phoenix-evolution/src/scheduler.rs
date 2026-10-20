//! The evolution scheduler: runs evolution jobs in the background.
//!
//! Evolution is a background activity. It must never block a user's turn, it must be
//! observable, and it must be cancellable. The scheduler therefore owns a set of jobs, each
//! with its own cancellation token, and it enforces the configured concurrency limit so two jobs
//! never fight over the same target.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::error::{EvolutionError, Result};

/// The state of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// The job is queued.
    Queued,
    /// The job is running.
    Running,
    /// The job finished successfully.
    Completed,
    /// The job failed.
    Failed,
    /// The job was cancelled.
    Cancelled,
}

/// A handle on a running job.
#[derive(Debug, Clone)]
pub struct JobHandle {
    /// The job's identifier.
    pub id: String,
    /// The state the job is in.
    pub state: JobState,
    /// The error, if the job failed.
    pub error: Option<String>,
    /// A cancellation flag the job polls.
    pub cancelled: Arc<AtomicUsize>,
}

impl JobHandle {
    /// Ask the job to stop.
    ///
    /// The flag is set, not a signal: the job checks it at its own safe points, so a cancelled
    /// job never leaves a half-written artifact behind.
    pub fn cancel(&self) {
        self.cancelled.store(1, Ordering::SeqCst);
    }

    /// Whether the job has been asked to stop.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst) != 0
    }
}

/// A record of a finished job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRecord {
    /// The job's identifier.
    pub id: String,
    /// The target the job optimises.
    pub target: String,
    /// The job's final state.
    pub state: JobState,
    /// The error, if the job failed.
    pub error: Option<String>,
}

/// Runs evolution jobs.
#[derive(Clone)]
pub struct EvolutionScheduler {
    max_concurrent: usize,
    jobs: Arc<Mutex<HashMap<String, JobRecord>>>,
    running: Arc<AtomicUsize>,
    /// The targets currently held by a job.
    held: Arc<Mutex<Vec<String>>>,
}

impl EvolutionScheduler {
    /// Build a scheduler.
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            max_concurrent: max_concurrent.max(1),
            jobs: Arc::new(Mutex::new(HashMap::new())),
            running: Arc::new(AtomicUsize::new(0)),
            held: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// How many jobs may run at once.
    pub fn max_concurrent(&self) -> usize {
        self.max_concurrent
    }

    /// How many jobs are running.
    pub fn running(&self) -> usize {
        self.running.load(Ordering::SeqCst)
    }

    /// The records of every job.
    pub fn jobs(&self) -> Vec<JobRecord> {
        let mut jobs: Vec<JobRecord> = self
            .jobs
            .lock()
            .map(|jobs| jobs.values().cloned().collect())
            .unwrap_or_default();
        jobs.sort_by(|left, right| left.id.cmp(&right.id));
        jobs
    }

    /// One job's record.
    pub fn job(&self, id: &str) -> Option<JobRecord> {
        self.jobs.lock().ok().and_then(|jobs| jobs.get(id).cloned())
    }

    /// Claim a target for a job.
    ///
    /// Two jobs must never write the same target, so a target that is already held is
    /// refused.
    pub fn claim(&self, job_id: &str, target: &str) -> Result<JobHandle> {
        let mut held = self
            .held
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
        self.record(JobRecord {
            id: job_id.to_string(),
            target: target.to_string(),
            state: JobState::Running,
            error: None,
        });
        Ok(handle)
    }

    /// Release a target and record the job's final state.
    pub fn finish(&self, job_id: &str, target: &str, state: JobState, error: Option<String>) {
        if let Ok(mut held) = self.held.lock() {
            held.retain(|entry| entry != target);
        }
        self.running.fetch_sub(1, Ordering::SeqCst);
        self.record(JobRecord {
            id: job_id.to_string(),
            target: target.to_string(),
            state,
            error,
        });
    }

    /// Cancel a job.
    pub fn cancel(&self, job_id: &str) -> Result<()> {
        let record = self
            .job(job_id)
            .ok_or_else(|| EvolutionError::TargetNotFound(format!("job {job_id}")))?;
        if record.state != JobState::Running {
            return Err(EvolutionError::InvalidTransition(format!(
                "the job {job_id} is not running"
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
}
