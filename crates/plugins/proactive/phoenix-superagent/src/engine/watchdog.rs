use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::domain::limits::BACKGROUND_JOB_HARD_TIMEOUT;

#[derive(Debug, Clone)]
pub struct TrackedJob {
    pub job_id: String,
    pub ticket_id: String,
    pub command: String,
    pub started_at: Instant,
    pub pid: Option<u32>,
}

#[derive(Default, Clone)]
pub struct WatchdogSupervisor {
    tracked_jobs: Arc<Mutex<HashMap<String, TrackedJob>>>,
    tool_invocation_history: Arc<Mutex<HashMap<String, Vec<(String, Instant)>>>>,
}

impl WatchdogSupervisor {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn register_background_job(
        &self,
        job_id: String,
        ticket_id: String,
        command: String,
        pid: Option<u32>,
    ) {
        info!(
            job_id = %job_id,
            ticket_id = %ticket_id,
            command = %command,
            "offloading foreground shell command to background job (>5s elapsed)"
        );

        let mut jobs = self.tracked_jobs.lock().await;
        jobs.insert(
            job_id.clone(),
            TrackedJob {
                job_id,
                ticket_id,
                command,
                started_at: Instant::now(),
                pid,
            },
        );
    }

    pub async fn reap_expired_jobs(&self) -> Vec<TrackedJob> {
        let mut expired = Vec::new();
        let mut jobs = self.tracked_jobs.lock().await;
        let now = Instant::now();

        jobs.retain(|_, job| {
            if now.duration_since(job.started_at) >= BACKGROUND_JOB_HARD_TIMEOUT {
                warn!(
                    job_id = %job.job_id,
                    ticket_id = %job.ticket_id,
                    elapsed_mins = (now.duration_since(job.started_at).as_secs() / 60),
                    "background job exceeded 30-minute hard timeout, terminating process"
                );
                if let Some(pid) = job.pid {
                    #[cfg(unix)]
                    if let Ok(pid) = libc::pid_t::try_from(pid) {
                        // SAFETY: `kill` has no memory-safety preconditions; the pid came from
                        // a spawned background job, the signal is a valid libc constant, and a
                        // stale pid can only make the call fail with ESRCH, which is
                        // intentionally ignored because the job is already being reaped.
                        unsafe {
                            libc::kill(pid, libc::SIGKILL);
                        }
                    }
                    #[cfg(windows)]
                    {
                        let _ = std::process::Command::new("taskkill")
                            .args(["/F", "/PID", &pid.to_string()])
                            .output();
                    }
                }
                expired.push(job.clone());
                false
            } else {
                true
            }
        });

        expired
    }

    pub async fn job_completed(&self, job_id: &str) {
        let mut jobs = self.tracked_jobs.lock().await;
        jobs.remove(job_id);
    }

    pub async fn record_and_check_loop(
        &self,
        ticket_id: &str,
        tool_name: &str,
        arg_hash: &str,
    ) -> bool {
        let mut history = self.tool_invocation_history.lock().await;
        let entries = history.entry(ticket_id.to_string()).or_default();
        let now = Instant::now();
        entries.push((format!("{tool_name}:{arg_hash}"), now));

        entries.retain(|(_, time)| now.duration_since(*time) < Duration::from_secs(120));

        if entries.len() >= 6 {
            let last_signature = &entries.last().unwrap().0;
            let repetition_count = entries
                .iter()
                .filter(|(sig, _)| sig == last_signature)
                .count();
            if repetition_count >= 5 {
                warn!(
                    ticket_id = %ticket_id,
                    tool = %tool_name,
                    "watchdog detected repetitive tool loop (>=5 identical calls within 2m)"
                );
                return true;
            }
        }
        false
    }
}
