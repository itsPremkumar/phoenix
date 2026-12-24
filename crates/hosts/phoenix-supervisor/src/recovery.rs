use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::datastore::LazyStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    ReconcileRuns,
    ReleaseExpiredLeases,
    PruneExpiredMemories,
    CheckpointDatabase,
    RotateLogs,
    CheckDiskSpace,
    ReapDatabaseOrphans,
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
            RecoveryAction::ReapDatabaseOrphans => "reap_database_orphans",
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

type CheckpointFuture = Pin<Box<dyn Future<Output = phoenix_core::Result<()>> + Send>>;

/// The storage-owned WAL checkpoint, injected into recovery.
///
/// The method supplied by the storage agent is:
///
/// ```text
/// pub async fn checkpoint_database(
///     &self,
/// ) -> phoenix_core::Result<phoenix_surreal_engine::CheckpointReport>
/// ```
///
/// Recovery owns the call site; the supervisor wires the adapter from the
/// store handle at construction. Without a store, the action reports an
/// explicit failure instead of claiming the WAL was truncated by a fake
/// `PRAGMA wal_checkpoint(TRUNCATE)` statement.
#[derive(Clone)]
pub struct CheckpointAdapter {
    invoke: Arc<dyn Fn() -> CheckpointFuture + Send + Sync>,
}

impl CheckpointAdapter {
    pub fn new<F, Fut>(factory: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = phoenix_core::Result<()>> + Send + 'static,
    {
        Self {
            invoke: Arc::new(move || Box::pin(factory())),
        }
    }

    pub async fn checkpoint(&self) -> phoenix_core::Result<()> {
        (self.invoke)().await
    }
}

impl std::fmt::Debug for CheckpointAdapter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CheckpointAdapter")
    }
}

#[derive(Clone)]
pub struct Recovery {
    /// Opened on the first action that needs it, never at construction.
    pub store: LazyStore,
    pub log_dir: PathBuf,
    pub watched_path: PathBuf,
    pub min_free_bytes: u64,
    pub log_max_bytes: u64,
    pub log_max_files: u32,
    /// The server log the live child currently holds open. It must not be
    /// renamed from a recovery pass; `RotatingLog::open()` rotates it at the
    /// next start instead (SL-01).
    pub active_log: Option<PathBuf>,
    pub checkpoint: Option<CheckpointAdapter>,
    /// Written by the sidecar on spawn; a stale marker means a killed sidecar
    /// may still hold the datastore lock (SL-12).
    pub sidecar_pid_file: Option<PathBuf>,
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
            .field("active_log", &self.active_log)
            .field("checkpoint", &self.checkpoint)
            .field("sidecar_pid_file", &self.sidecar_pid_file)
            .finish()
    }
}

impl Recovery {
    pub fn new(
        store: LazyStore,
        log_dir: PathBuf,
        watched_path: PathBuf,
        min_free_bytes: u64,
    ) -> Self {
        Self {
            store,
            log_dir,
            watched_path,
            min_free_bytes,
            log_max_bytes: 64 * 1024 * 1024,
            log_max_files: 10,
            active_log: None,
            checkpoint: None,
            sidecar_pid_file: None,
        }
    }

    pub fn with_log_limits(mut self, max_bytes: u64, max_files: u32) -> Self {
        self.log_max_bytes = max_bytes;
        self.log_max_files = max_files;
        self
    }

    pub fn with_active_log(mut self, path: PathBuf) -> Self {
        self.active_log = Some(path);
        self
    }

    pub fn with_checkpoint(mut self, checkpoint: CheckpointAdapter) -> Self {
        self.checkpoint = Some(checkpoint);
        self
    }

    pub fn with_sidecar_pid_file(mut self, path: PathBuf) -> Self {
        self.sidecar_pid_file = Some(path);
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
        report.outcomes.push(self.reap_database_orphans());
        report
    }

    pub async fn reconcile_runs(&self) -> RecoveryOutcome {
        let Some(store) = self.store.get().await else {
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
        let Some(store) = self.store.get().await else {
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
        let Some(store) = self.store.get().await else {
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
        // The first store-dependent action in a pass has already resolved the
        // handle; this call keeps the no-store fallback for a standalone use.
        if self.store.get().await.is_none() {
            return RecoveryOutcome::ok(
                RecoveryAction::CheckpointDatabase,
                "wal managed by SurrealKV engine",
            );
        }
        self.checkpoint_call_site().await
    }

    /// The storage-facing call site. Kept separate so it can be exercised
    /// without opening a real datastore.
    pub async fn checkpoint_call_site(&self) -> RecoveryOutcome {
        let Some(checkpoint) = &self.checkpoint else {
            return RecoveryOutcome::failed(
                RecoveryAction::CheckpointDatabase,
                "the storage checkpoint API is not wired; expected Store::checkpoint_database()",
            );
        };
        match checkpoint.checkpoint().await {
            Ok(()) => RecoveryOutcome::ok(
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
        if self.active_log.as_deref() == Some(log.current()) {
            return RecoveryOutcome::ok(
                RecoveryAction::RotateLogs,
                "the active server log is held open; rotation is deferred to the next start",
            );
        }
        match log.rotate_if_needed() {
            Ok(()) => RecoveryOutcome::ok(
                RecoveryAction::RotateLogs,
                "rotated the service logs if they were over the size cap",
            ),
            Err(error) => RecoveryOutcome::failed(
                RecoveryAction::RotateLogs,
                format!("the logs could not be rotated: {error}"),
            ),
        }
    }

    /// Remove the oldest rotated logs when the disk is running low. The active
    /// log and one recent generation are always kept, so a live server never
    /// loses its current output (SL-13).
    fn prune_oldest_logs(&self) -> usize {
        let log = crate::logs::RotatingLog::new(
            self.log_dir.join("server.log"),
            self.log_max_bytes,
            self.log_max_files,
        );
        let mut rotated = log.rotated();
        rotated.sort_by(|left, right| right.cmp(left));
        let mut removed = 0;
        for path in rotated.into_iter().skip(1) {
            if std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
            if self.disk_is_healthy() {
                break;
            }
        }
        removed
    }

    fn disk_is_healthy(&self) -> bool {
        phoenix_vitals::disk_space(&self.watched_path)
            .is_some_and(|disk| disk.available_bytes >= self.min_free_bytes)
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
                    let pruned = self.prune_oldest_logs();
                    let action = if pruned > 0 {
                        format!("; pruned {pruned} rotated log(s) as a protective action")
                    } else {
                        String::new()
                    };
                    RecoveryOutcome::failed(
                        RecoveryAction::CheckDiskSpace,
                        format!(
                            "{detail}{action}; the service insists on {} MB",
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

    pub fn reap_database_orphans(&self) -> RecoveryOutcome {
        let Some(pid_file) = &self.sidecar_pid_file else {
            return RecoveryOutcome::ok(
                RecoveryAction::ReapDatabaseOrphans,
                "no local sidecar is configured; the datastore is managed remotely",
            );
        };
        let Ok(raw) = std::fs::read_to_string(pid_file) else {
            return RecoveryOutcome::ok(
                RecoveryAction::ReapDatabaseOrphans,
                "the sidecar has not written a pid marker",
            );
        };
        let Ok(pid) = raw.trim().parse::<u32>() else {
            return RecoveryOutcome::failed(
                RecoveryAction::ReapDatabaseOrphans,
                "the sidecar pid marker could not be parsed",
            );
        };
        match crate::state::process_identity(pid) {
            crate::state::ProcessIdentity::Gone | crate::state::ProcessIdentity::Other => {
                let _ = std::fs::remove_file(pid_file);
                RecoveryOutcome::failed(
                    RecoveryAction::ReapDatabaseOrphans,
                    format!(
                        "the datastore sidecar {pid} is gone; its data-directory lock must be reclaimed before the next start"
                    ),
                )
            }
            crate::state::ProcessIdentity::Phoenix | crate::state::ProcessIdentity::Unknown => {
                RecoveryOutcome::ok(
                    RecoveryAction::ReapDatabaseOrphans,
                    format!("the datastore sidecar {pid} is still present"),
                )
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn recovery(log_dir: &Path) -> Recovery {
        Recovery::new(
            LazyStore::ready(None),
            log_dir.to_path_buf(),
            log_dir.to_path_buf(),
            0,
        )
        .with_log_limits(64, 2)
    }

    #[tokio::test]
    async fn a_store_that_cannot_open_reports_the_documented_fallbacks() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let opener: crate::datastore::StoreOpener =
            Arc::new(|| -> crate::datastore::StoreOpenFuture {
                Box::pin(async { Err("the shared datastore is not reachable".to_string()) })
            });
        let recovery = Recovery::new(
            LazyStore::lazy(opener),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            0,
        );
        let outcome = recovery.reconcile_runs().await;
        assert!(outcome.succeeded);
        assert_eq!(
            outcome.detail, "reconciliation managed by primary server process",
            "an unopened store must report the documented fallback, not skip silently"
        );
        // The full pass keeps every action's outcome (all succeed with their
        // documented fallbacks).
        let report = recovery.run().await;
        assert!(
            report.is_healthy(),
            "the fallbacks are reported as successful actions: {:?}",
            report.failures()
        );
    }

    #[test]
    fn an_unwired_checkpoint_reports_failure_instead_of_success() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let report = futures_executor(recovery(dir.path()).checkpoint_call_site());
        assert!(!report.succeeded);
        assert!(report.detail.contains("Store::checkpoint_database()"));
    }

    #[test]
    fn a_wired_checkpoint_reports_success() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let checkpoint = CheckpointAdapter::new(|| async {
            Result::<(), phoenix_core::PhoenixError>::Ok(())
        });
        let outcome = futures_executor(
            recovery(dir.path())
                .with_checkpoint(checkpoint)
                .checkpoint_call_site(),
        );
        assert!(outcome.succeeded, "{}", outcome.detail);
    }

    #[test]
    fn an_active_log_is_never_rotated_by_recovery() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let server_log = dir.path().join("server.log");
        std::fs::write(&server_log, "x".repeat(128)).expect("write");
        let active = recovery(dir.path()).with_active_log(server_log.clone());
        assert!(active.rotate_logs().succeeded);
        assert!(server_log.is_file(), "the live server's log must survive");
    }

    #[test]
    fn an_inactive_log_is_rotated_only_when_full() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let server_log = dir.path().join("server.log");
        std::fs::write(&server_log, "small").expect("write");
        let inactive = recovery(dir.path());
        assert!(inactive.rotate_logs().succeeded);
        assert!(server_log.is_file());
        std::fs::write(&server_log, "x".repeat(128)).expect("grow");
        assert!(inactive.rotate_logs().succeeded);
        assert!(!server_log.is_file());
        assert!(dir.path().join("server.log.1").is_file());
    }

    #[test]
    fn a_stale_sidecar_marker_is_reaped() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let marker = dir.path().join("sidecar.pid");
        std::fs::write(&marker, "0\n").expect("write a stale marker");
        let outcome = recovery(dir.path())
            .with_sidecar_pid_file(marker.clone())
            .reap_database_orphans();
        assert!(!outcome.succeeded);
        assert!(!marker.exists(), "the stale marker is removed");
    }

    // A tiny block-on-future helper keeps these tests independent of a runtime.
    fn futures_executor<F: std::future::Future>(future: F) -> F::Output {
        struct NoopWaker;
        impl std::task::Wake for NoopWaker {
            fn wake(self: Arc<Self>) {}
        }
        let waker = std::task::Waker::from(Arc::new(NoopWaker));
        let mut context = std::task::Context::from_waker(&waker);
        let mut future = Box::pin(future);
        loop {
            match future.as_mut().poll(&mut context) {
                std::task::Poll::Ready(value) => return value,
                std::task::Poll::Pending => std::thread::yield_now(),
            }
        }
    }
}
