use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use phoenix_storage_surrealdb::Store;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    ReconcileRuns,
    ReleaseExpiredLeases,
    PruneExpiredMemories,
    CheckpointDatabase,
    RotateLogs,
    CheckDiskSpace,
}

impl RecoveryAction {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryOutcome {
    pub action: RecoveryAction,
    pub succeeded: bool,
    pub detail: String,
}

impl RecoveryOutcome {
    pub fn ok(action: RecoveryAction, detail: impl Into<String>) -> Self {
        Self {
            action,
            succeeded: true,
            detail: detail.into(),
        }
    }

    pub fn failed(action: RecoveryAction, detail: impl Into<String>) -> Self {
        Self {
            action,
            succeeded: false,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryReport {
    pub outcomes: Vec<RecoveryOutcome>,
}

impl RecoveryReport {
    pub fn is_healthy(&self) -> bool {
        self.outcomes.iter().all(|outcome| outcome.succeeded)
    }

    pub fn failures(&self) -> Vec<&RecoveryOutcome> {
        self.outcomes
            .iter()
            .filter(|outcome| !outcome.succeeded)
            .collect()
    }
}

#[derive(Clone)]
pub struct Recovery {
    pub store: Option<std::sync::Arc<phoenix_storage_surrealdb::Store>>,
    pub log_dir: std::path::PathBuf,
    pub watched_path: std::path::PathBuf,
    pub min_free_bytes: u64,
    pub log_max_bytes: u64,
    pub log_max_files: u32,
}

impl std::fmt::Debug for Recovery {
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
    pub fn new(
        store: Option<std::sync::Arc<phoenix_storage_surrealdb::Store>>,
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

    pub fn with_log_limits(mut self, max_bytes: u64, max_files: u32) -> Self {
        self.log_max_bytes = max_bytes;
        self.log_max_files = max_files;
        self
    }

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

pub fn recovery_interval(config: &phoenix_config::ServiceConfig) -> Option<Duration> {
    if config.recovery_interval_seconds == 0 {
        return None;
    }
    Some(Duration::from_secs(config.recovery_interval_seconds))
}

pub fn watched_path(database_url: &str) -> std::path::PathBuf {
    let path = Path::new(database_url);
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}
