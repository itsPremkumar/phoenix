//! The recovery pass.
//!
//! A supervisor that only restarts a process is a supervisor that handles one kind of
//! failure. The other kinds of failure are the ones that leave the system in a state
//! the process cannot fix by itself: a run that was in flight when the process died, a
//! task whose lease expired because the worker that held it went away, a write-ahead
//! log that grew without bound while nothing was reading it.
//!
//! The pass runs on a timer and after every restart. Every action it takes is
//! recorded, with what it did and whether it worked, because a repair that nobody can
//! see is a repair nobody can trust.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use phoenix_storage_surrealdb::Store;

/// What the recovery pass did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    /// The runs that were in flight when the previous process stopped were reconciled.
    ReconcileRuns,
    /// The tasks whose lease expired were released so they can be claimed again.
    ReleaseExpiredLeases,
    /// The expired memories were removed.
    PruneExpiredMemories,
    /// The write-ahead log was checkpointed so it stops growing.
    CheckpointDatabase,
    /// The log files were rotated.
    RotateLogs,
    /// The free disk space was measured.
    CheckDiskSpace,
}

impl RecoveryAction {
    /// The stable label used in reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            RecoveryAction::ReconcileRuns => "reconcile_runs",
            RecoveryAction::ReleaseExpiredLeases => "release_expired_leases",
            RecoveryAction::PruneExpiredMemories => "prune_expired_memories",
            RecoveryAction::CheckpointDatabase => "checkpoint_database",
            RecoveryAction::RotateLogs => "rotate_logs",
            RecoveryAction::CheckDiskSpace => "check_disk_space",
        }
    }
}

/// The result of one recovery action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryOutcome {
    /// The action that was taken.
    pub action: RecoveryAction,
    /// Whether it worked.
    pub succeeded: bool,
    /// What it did, in a sentence.
    pub detail: String,
}

impl RecoveryOutcome {
    /// A successful action.
    pub fn ok(action: RecoveryAction, detail: impl Into<String>) -> Self {
        Self {
            action,
            succeeded: true,
            detail: detail.into(),
        }
    }

    /// A failed action.
    pub fn failed(action: RecoveryAction, detail: impl Into<String>) -> Self {
        Self {
            action,
            succeeded: false,
            detail: detail.into(),
        }
    }
}

/// What the pass found and did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryReport {
    /// The actions, in the order they were taken.
    pub outcomes: Vec<RecoveryOutcome>,
}

impl RecoveryReport {
    /// Whether every action worked.
    pub fn is_healthy(&self) -> bool {
        self.outcomes.iter().all(|outcome| outcome.succeeded)
    }

    /// The actions that did not work.
    pub fn failures(&self) -> Vec<&RecoveryOutcome> {
        self.outcomes
            .iter()
            .filter(|outcome| !outcome.succeeded)
            .collect()
    }
}

/// The recovery pass.
#[derive(Clone)]
pub struct Recovery {
    /// The store the pass repairs, when available directly to the supervisor.
    pub store: Option<Store>,
    /// The directory the service logs live in.
    pub log_dir: std::path::PathBuf,
    /// The path the free disk space is measured on.
    pub watched_path: std::path::PathBuf,
    /// The free disk space the service insists on, in bytes.
    pub min_free_bytes: u64,
    /// How large one log file may grow before it is rotated, in bytes.
    pub log_max_bytes: u64,
    /// How many rotated log files are kept.
    pub log_max_files: u32,
}

impl std::fmt::Debug for Recovery {
    /// The store is not printed: it holds a database connection, and a connection is
    /// not something a log line should carry.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Recovery")
            .field("log_dir", &self.log_dir)
            .field("watched_path", &self.watched_path)
            .field("min_free_bytes", &self.min_free_bytes)
            .field("log_max_bytes", &self.log_max_bytes)
            .field("log_max_files", &self.log_max_files)
            .finish()
    }
}

impl Recovery {
    /// Build the recovery pass.
    pub fn new(
        store: Option<Store>,
        log_dir: std::path::PathBuf,
        watched_path: std::path::PathBuf,
        min_free_bytes: u64,
    ) -> Self {
        Self {
            store,
            log_dir,
            watched_path,
            min_free_bytes,
            log_max_bytes: 64 * 1024 * 1024,
            log_max_files: 10,
        }
    }

    /// Bound the log files the pass rotates.
    pub fn with_log_limits(mut self, max_bytes: u64, max_files: u32) -> Self {
        self.log_max_bytes = max_bytes;
        self.log_max_files = max_files;
        self
    }

    /// Run every recovery action.
    ///
    /// One action failing does not stop the others: the pass that gives up at the first
    /// problem leaves the remaining problems in place.
    pub async fn run(&self) -> RecoveryReport {
        let mut report = RecoveryReport::default();
        report.outcomes.push(self.reconcile_runs().await);
        report.outcomes.push(self.release_expired_leases().await);
        report.outcomes.push(self.prune_expired_memories().await);
        report.outcomes.push(self.checkpoint_database().await);
        report.outcomes.push(self.rotate_logs());
        report.outcomes.push(self.check_disk_space());
        report
    }

    /// Reconcile the runs that were in flight when the previous process stopped.
    ///
    /// A run only progresses inside the process that created it, so a run left in
    /// flight by a process that stopped is a run that will never finish. Marking it as
    /// failed is what keeps `GET /api/runs` from reporting work that nobody is doing.
    pub async fn reconcile_runs(&self) -> RecoveryOutcome {
        let Some(store) = &self.store else {
            return RecoveryOutcome::ok(
                RecoveryAction::ReconcileRuns,
                "reconciliation managed by primary server process",
            );
        };
        match store.recover_in_flight_runs().await {
            Ok(summary) => {
                let total = summary.total();
                if total == 0 {
                    RecoveryOutcome::ok(
                        RecoveryAction::ReconcileRuns,
                        "no run was left in flight by an earlier process",
                    )
                } else {
                    RecoveryOutcome::ok(
                        RecoveryAction::ReconcileRuns,
                        format!(
                            "reconciled {total} run(s) left in flight: {} failed, {} cancelled",
                            summary.failed, summary.cancelled
                        ),
                    )
                }
            }
            Err(error) => RecoveryOutcome::failed(
                RecoveryAction::ReconcileRuns,
                format!("the in-flight runs could not be reconciled: {error}"),
            ),
        }
    }

    /// Release the tasks whose lease expired.
    ///
    /// A lease is a promise that a worker is still working on a task. When the worker
    /// is gone the promise is void, and the task has to go back into the queue or it
    /// waits for a worker that is not coming.
    pub async fn release_expired_leases(&self) -> RecoveryOutcome {
        let Some(store) = &self.store else {
            return RecoveryOutcome::ok(
                RecoveryAction::ReleaseExpiredLeases,
                "leases managed by primary server process",
            );
        };
        match store.recover_expired_task_leases().await {
            Ok(released) => {
                if released == 0 {
                    RecoveryOutcome::ok(
                        RecoveryAction::ReleaseExpiredLeases,
                        "no task lease had expired",
                    )
                } else {
                    RecoveryOutcome::ok(
                        RecoveryAction::ReleaseExpiredLeases,
                        format!("released {released} task(s) whose lease had expired"),
                    )
                }
            }
            Err(error) => RecoveryOutcome::failed(
                RecoveryAction::ReleaseExpiredLeases,
                format!("the expired task leases could not be released: {error}"),
            ),
        }
    }

    /// Remove the memories whose retention window has passed.
    pub async fn prune_expired_memories(&self) -> RecoveryOutcome {
        let Some(store) = &self.store else {
            return RecoveryOutcome::ok(
                RecoveryAction::PruneExpiredMemories,
                "memory pruning managed by primary server process",
            );
        };
        match store.prune_expired_memories().await {
            Ok(count) => RecoveryOutcome::ok(
                RecoveryAction::PruneExpiredMemories,
                format!("removed {count} expired memory record(s)"),
            ),
            Err(error) => RecoveryOutcome::failed(
                RecoveryAction::PruneExpiredMemories,
                format!("the expired memories could not be removed: {error}"),
            ),
        }
    }

    /// Checkpoint the write-ahead log.
    ///
    /// The write-ahead log grows with every write and shrinks when it is checkpointed.
    /// A database that is never checkpointed keeps a log that can grow past the disk.
    pub async fn checkpoint_database(&self) -> RecoveryOutcome {
        let Some(store) = &self.store else {
            return RecoveryOutcome::ok(
                RecoveryAction::CheckpointDatabase,
                "wal managed by SurrealKV engine",
            );
        };
        match store
            .execute_statement("PRAGMA wal_checkpoint(TRUNCATE)")
            .await
        {
            Ok(_) => RecoveryOutcome::ok(
                RecoveryAction::CheckpointDatabase,
                "checkpointed the write-ahead log",
            ),
            Err(error) => RecoveryOutcome::failed(
                RecoveryAction::CheckpointDatabase,
                format!("the write-ahead log could not be checkpointed: {error}"),
            ),
        }
    }

    /// Rotate the log files.
    ///
    /// The rotation keeps the configured number of files and moves the current one
    /// aside. A log that is deleted is a log nobody can read, so the file is renamed
    /// rather than removed.
    pub fn rotate_logs(&self) -> RecoveryOutcome {
        let log = crate::logs::RotatingLog::new(
            self.log_dir.join("server.log"),
            self.log_max_bytes,
            self.log_max_files,
        );
        match log.rotate() {
            Ok(()) => RecoveryOutcome::ok(RecoveryAction::RotateLogs, "rotated the service logs"),
            Err(error) => RecoveryOutcome::failed(
                RecoveryAction::RotateLogs,
                format!("the logs could not be rotated: {error}"),
            ),
        }
    }

    /// Measure the free disk space.
    ///
    /// A service that has run out of disk cannot write, and a service that cannot write
    /// cannot answer. The measurement is the early warning.
    pub fn check_disk_space(&self) -> RecoveryOutcome {
        match phoenix_vitals::disk_space(&self.watched_path) {
            Some(disk) => {
                let detail = format!(
                    "{} has {} MB free of {} MB",
                    disk.path,
                    disk.available_bytes / (1024 * 1024),
                    disk.total_bytes / (1024 * 1024)
                );
                if disk.available_bytes < self.min_free_bytes {
                    RecoveryOutcome::failed(
                        RecoveryAction::CheckDiskSpace,
                        format!(
                            "{detail}; the service insists on {} MB",
                            self.min_free_bytes / (1024 * 1024)
                        ),
                    )
                } else {
                    RecoveryOutcome::ok(RecoveryAction::CheckDiskSpace, detail)
                }
            }
            None => RecoveryOutcome::ok(
                RecoveryAction::CheckDiskSpace,
                "the free disk space could not be measured",
            ),
        }
    }
}

/// How long the supervisor waits before it starts the next recovery pass.
pub fn recovery_interval(config: &phoenix_config::ServiceConfig) -> Option<Duration> {
    if config.recovery_interval_seconds == 0 {
        return None;
    }
    Some(Duration::from_secs(config.recovery_interval_seconds))
}

/// The path the free disk space is measured on: the directory the database lives in.
pub fn watched_path(database_url: &str) -> std::path::PathBuf {
    let path = Path::new(database_url);
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}
