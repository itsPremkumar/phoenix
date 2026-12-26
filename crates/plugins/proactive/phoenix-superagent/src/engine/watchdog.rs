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

/// Force-terminates `pid` with the platform's own process utility.
///
/// A tracked job only carries a process id, so there is no
/// [`std::process::Child`] handle to call [`std::process::Child::kill`] on.
/// Both platform branches run the operating system's termination command
/// through safe [`std::process::Command`] APIs; failures are intentionally
/// ignored because the job is being reaped either way.
fn terminate_process(pid: u32) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
    }
    #[cfg(not(any(unix, windows)))]
    let _ = pid;
}

type ToolInvocationHistory = Arc<Mutex<HashMap<String, Vec<(String, Instant)>>>>;

#[derive(Default, Clone)]
pub struct WatchdogSupervisor {
    tracked_jobs: Arc<Mutex<HashMap<String, TrackedJob>>>,
    tool_invocation_history: ToolInvocationHistory,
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
                    terminate_process(pid);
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

#[cfg(test)]
mod tests {
    use super::*;

    async fn insert_expired_job(supervisor: &WatchdogSupervisor, job_id: &str, pid: Option<u32>) {
        let started_at = Instant::now()
            .checked_sub(BACKGROUND_JOB_HARD_TIMEOUT + Duration::from_secs(1))
            .expect("the hard timeout fits in an instant");
        supervisor.tracked_jobs.lock().await.insert(
            job_id.to_string(),
            TrackedJob {
                job_id: job_id.to_string(),
                ticket_id: "ticket".to_string(),
                command: "long-running".to_string(),
                started_at,
                pid,
            },
        );
    }

    #[cfg(any(windows, unix))]
    fn spawn_long_running_child() -> std::process::Child {
        // A real child process, so the reap path has a real pid to terminate.
        #[cfg(windows)]
        let mut command = std::process::Command::new("ping");
        #[cfg(windows)]
        command.args(["-n", "60", "127.0.0.1"]);

        #[cfg(unix)]
        let mut command = std::process::Command::new("sleep");
        #[cfg(unix)]
        command.arg("60");

        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a long-running child process")
    }

    #[tokio::test]
    async fn reaping_an_empty_supervisor_is_a_no_op() {
        let supervisor = WatchdogSupervisor::new();

        assert!(supervisor.reap_expired_jobs().await.is_empty());

        supervisor.job_completed("unknown").await;
        assert!(supervisor.tracked_jobs.lock().await.is_empty());
    }

    #[tokio::test]
    async fn a_fresh_job_is_kept_until_it_completes() {
        let supervisor = WatchdogSupervisor::new();
        supervisor
            .register_background_job(
                "job".to_string(),
                "ticket".to_string(),
                "command".to_string(),
                None,
            )
            .await;

        assert!(
            supervisor.reap_expired_jobs().await.is_empty(),
            "a fresh job is below the hard timeout"
        );
        assert_eq!(supervisor.tracked_jobs.lock().await.len(), 1);

        // Clones share the tracked state, so completion through one clone is
        // visible through the other.
        let clone = supervisor.clone();
        clone.job_completed("job").await;
        assert!(supervisor.tracked_jobs.lock().await.is_empty());
        assert!(clone.reap_expired_jobs().await.is_empty());
    }

    #[tokio::test]
    async fn an_expired_job_without_a_pid_is_reaped_without_process_work() {
        let supervisor = WatchdogSupervisor::new();
        insert_expired_job(&supervisor, "expired-job", None).await;

        let expired = supervisor.reap_expired_jobs().await;

        assert_eq!(expired.len(), 1);
        assert_eq!(
            expired.first().expect("the reaped job").job_id,
            "expired-job"
        );
        assert!(supervisor.tracked_jobs.lock().await.is_empty());
    }

    #[cfg(any(windows, unix))]
    #[tokio::test]
    async fn an_expired_job_is_reaped_and_its_process_terminated() {
        let supervisor = WatchdogSupervisor::new();
        let mut child = spawn_long_running_child();
        assert!(
            child.try_wait().expect("query the child").is_none(),
            "the child is running before the reap"
        );
        insert_expired_job(&supervisor, "expired-job", Some(child.id())).await;

        let expired = supervisor.reap_expired_jobs().await;

        assert_eq!(expired.len(), 1);
        assert_eq!(
            expired.first().expect("the reaped job").job_id,
            "expired-job"
        );
        assert!(supervisor.tracked_jobs.lock().await.is_empty());

        let mut exited = false;
        for _ in 0..100 {
            if child.try_wait().expect("query the child").is_some() {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !exited {
            child
                .kill()
                .expect("clean up the child after a failed reap");
        }
        assert!(exited, "the watchdog terminated the tracked process");
    }

    #[tokio::test]
    async fn repeated_identical_tool_calls_trip_the_loop_guard() {
        let supervisor = WatchdogSupervisor::new();
        for _ in 0..5 {
            assert!(
                !supervisor
                    .record_and_check_loop("ticket", "shell", "hash")
                    .await
            );
        }
        assert!(
            supervisor
                .record_and_check_loop("ticket", "shell", "hash")
                .await
        );
    }

    #[tokio::test]
    async fn differing_tool_calls_do_not_trip_the_loop_guard() {
        let supervisor = WatchdogSupervisor::new();
        for index in 0..10 {
            assert!(
                !supervisor
                    .record_and_check_loop("ticket", "shell", &index.to_string())
                    .await
            );
        }
    }

    #[tokio::test]
    async fn loop_history_is_per_ticket_and_prunes_old_entries() {
        let supervisor = WatchdogSupervisor::new();
        for _ in 0..5 {
            assert!(
                !supervisor
                    .record_and_check_loop("ticket-a", "shell", "hash")
                    .await
            );
        }
        // Another ticket has its own history and does not inherit the count.
        assert!(
            !supervisor
                .record_and_check_loop("ticket-b", "shell", "hash")
                .await
        );
        // The sixth identical call on the first ticket trips the guard.
        assert!(
            supervisor
                .record_and_check_loop("ticket-a", "shell", "hash")
                .await
        );

        // Entries older than the two-minute window are pruned on the next call.
        {
            let mut history = supervisor.tool_invocation_history.lock().await;
            history.insert(
                "ticket-c".to_string(),
                vec![(
                    "shell:old".to_string(),
                    Instant::now()
                        .checked_sub(Duration::from_secs(121))
                        .expect("121 seconds fit in an instant"),
                )],
            );
        }
        assert!(
            !supervisor
                .record_and_check_loop("ticket-c", "shell", "new")
                .await
        );
        let history = supervisor.tool_invocation_history.lock().await;
        let entries = history.get("ticket-c").expect("the ticket's history");
        assert_eq!(entries.len(), 1, "only the fresh entry remains");
        assert_eq!(entries.first().expect("the fresh entry").0, "shell:new");
    }
}
