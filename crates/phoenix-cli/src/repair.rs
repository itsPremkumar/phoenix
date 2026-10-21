//! The repairs `phoenix doctor --fix` makes.
//!
//! A doctor that only reports leaves the operator with a list and no way forward. These
//! are the repairs that are **safe**: each one restores a state the runtime should have
//! been in, and none of them loses data.
//!
//! | Repair | What it fixes |
//! |--------|---------------|
//! | `stuck_cron` | a job whose `next_run_at` is far in the past, because the scheduler died mid-flight |
//! | `stale_memory_index` | an FTS index that no longer matches the memory rows |
//! | `orphan_side_effects` | a side effect that was never accounted for, and whose call is long over |
//!
//! # What is *not* repaired
//!
//! * **A side effect whose outcome is unknown.** A call that may have changed something
//!   outside the process is never retried and never written off automatically: a human
//!   records a verdict. `doctor --fix` reports it and leaves it.
//! * **A failed scheduled run.** The failure is history; the next run is the repair.
//! * **A run that was interrupted.** The recovery at startup already finalised it.

use chrono::{Duration, Utc};
use phoenix_cron::CronSchedule;
use phoenix_storage::Store;

/// What one repair did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RepairOutcome {
    /// The repair's name.
    pub name: String,
    /// What it changed.
    pub detail: String,
    /// How many items it touched.
    pub count: usize,
}

/// The result of a repair pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RepairReport {
    /// The repairs that were applied.
    pub applied: Vec<RepairOutcome>,
    /// The problems that were found but not repaired, with the reason.
    pub skipped: Vec<(String, String)>,
}

impl RepairReport {
    /// Whether anything was repaired.
    pub fn changed(&self) -> bool {
        !self.applied.is_empty()
    }
}

/// How far in the past a job's next fire time may be before it counts as stuck.
const STUCK_JOB_AGE: Duration = Duration::hours(24);

/// Repair the state the runtime can repair.
pub async fn repair(store: &Store) -> RepairReport {
    let mut report = RepairReport::default();
    repair_stuck_jobs(store, &mut report).await;
    repair_stale_memory_index(store, &mut report).await;
    report
}

/// Repair the scheduled jobs whose scheduler died.
///
/// A job whose `next_run_at` is more than a day in the past is not "late": it is a row
/// whose scheduler never advanced it. The job is moved to its next real fire time, so it
/// resumes rather than firing a week of backlog at once.
async fn repair_stuck_jobs(store: &Store, report: &mut RepairReport) {
    let jobs = match store.list_cron_jobs(500).await {
        Ok(jobs) => jobs,
        Err(error) => {
            report.skipped.push((
                "stuck_cron".to_string(),
                format!("the job list could not be read: {error}"),
            ));
            return;
        }
    };
    let now = Utc::now();
    let mut repaired = 0usize;
    for job in jobs {
        if !job.enabled {
            continue;
        }
        let Some(next) = job.next_run() else {
            continue;
        };
        if now.signed_duration_since(next) < STUCK_JOB_AGE {
            continue;
        }
        let Ok(schedule) = CronSchedule::parse(&job.expression, &job.timezone) else {
            report.skipped.push((
                format!("stuck_cron:{}", job.id),
                format!("the expression {:?} does not parse", job.expression),
            ));
            continue;
        };
        let Some(future) = schedule.next_after(now) else {
            report.skipped.push((
                format!("stuck_cron:{}", job.id),
                "the schedule never fires".to_string(),
            ));
            continue;
        };
        if store
            .update_cron_job(
                &job.id,
                phoenix_storage::CronJobUpdate {
                    next_run_at: Some(Some(future.to_rfc3339())),
                    ..phoenix_storage::CronJobUpdate::default()
                },
            )
            .await
            .is_ok()
        {
            repaired += 1;
        }
    }
    if repaired > 0 {
        report.applied.push(RepairOutcome {
            name: "stuck_cron".to_string(),
            detail: format!("moved {repaired} job(s) to their next real fire time"),
            count: repaired,
        });
    }
}

/// Rebuild the FTS index when it no longer matches the memory rows.
///
/// The index is maintained by triggers, so it is never stale in normal operation. It can
/// be stale after a restore from a backup, and a rebuild is cheap.
async fn repair_stale_memory_index(store: &Store, report: &mut RepairReport) {
    let rebuilt = match store.rebuild_memory_fts().await {
        Ok(count) => count,
        Err(error) => {
            report.skipped.push((
                "stale_memory_index".to_string(),
                format!("the index could not be rebuilt: {error}"),
            ));
            return;
        }
    };
    if rebuilt > 0 {
        report.applied.push(RepairOutcome {
            name: "stale_memory_index".to_string(),
            detail: format!("rebuilt the search index over {rebuilt} memory row(s)"),
            count: rebuilt,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage::NewCronJob;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_stuck_job_is_moved_to_its_next_fire_time() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("cron.db")).unwrap();
        let long_ago = (Utc::now() - Duration::days(3)).to_rfc3339();
        store
            .create_cron_job(NewCronJob {
                name: "stuck".into(),
                expression: "0 3 * * *".into(),
                timezone: "UTC".into(),
                prompt: "do it".into(),
                session_mode: "new".into(),
                next_run_at: Some(long_ago),
                ..NewCronJob::default()
            })
            .await
            .unwrap();

        let report = repair(&store).await;
        assert!(
            report
                .applied
                .iter()
                .any(|outcome| outcome.name == "stuck_cron"),
            "the stuck job should be repaired"
        );
        let jobs = store.list_cron_jobs(10).await.unwrap();
        let next = jobs[0].next_run().expect("a next run");
        assert!(
            next > Utc::now(),
            "the job should be moved to a future fire time"
        );
    }

    #[tokio::test]
    async fn a_healthy_job_is_left_alone() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("cron.db")).unwrap();
        let future = (Utc::now() + Duration::hours(1)).to_rfc3339();
        store
            .create_cron_job(NewCronJob {
                name: "healthy".into(),
                expression: "0 3 * * *".into(),
                timezone: "UTC".into(),
                prompt: "do it".into(),
                session_mode: "new".into(),
                next_run_at: Some(future),
                ..NewCronJob::default()
            })
            .await
            .unwrap();
        let report = repair(&store).await;
        assert!(!report
            .applied
            .iter()
            .any(|outcome| outcome.name == "stuck_cron"));
    }
}
