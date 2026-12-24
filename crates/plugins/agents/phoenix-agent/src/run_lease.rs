//! Executor lease for in-flight runs.
//!
//! The `run` row carries `lease_owner`/`lease_expires` (migration 0123). The
//! process driving a run claims the lease when it starts and renews it on a
//! cadence, so the supervisor's periodic recovery pass can tell a crashed
//! process from a live one: it only settles runs whose lease is absent or
//! expired (see `recover_in_flight_runs_for_owner`).

use phoenix_core::RunId;
use phoenix_storage_surrealdb::RunRepository;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// How long a lease stays valid without a renewal. The longest a live step can
/// stay silent is one model call (operator `timeout_ms`, 120 s by default) plus
/// one contended statement (engine query timeout, 30 s); 300 s leaves margin
/// before recovery could mistake a live run for a stopped one.
pub(crate) const RUN_LEASE_TTL: Duration = Duration::from_secs(300);
/// Renewal cadence: five renewals fit inside one TTL, so a few failed renewals
/// (a busy database) still never let the lease lapse under a live executor.
pub(crate) const RUN_LEASE_RENEW_INTERVAL: Duration = Duration::from_secs(60);

/// This process's lease identity: unique per process instance, so two Phoenix
/// processes can never renew each other's lease.
fn lease_owner() -> &'static str {
    static OWNER: OnceLock<String> = OnceLock::new();
    OWNER.get_or_init(|| format!("phoenix-{}-{}", std::process::id(), uuid::Uuid::now_v7()))
}

/// Holds the executor lease of one run for as long as it lives.
///
/// Dropping the guard only stops the renewal task; it never clears the lease
/// by itself. That is deliberate: the lease must outlive the gap between the
/// run loop returning and the caller settling the run's state, and an expired
/// lease on a settled run is inert. Call [`RunLeaseGuard::release`] once the
/// run is settled; until then the lease simply expires.
pub(crate) struct RunLeaseGuard {
    runs: Option<Arc<dyn RunRepository>>,
    run_id: RunId,
    owner: &'static str,
    cancel: Option<CancellationToken>,
    renewal: Option<tokio::task::JoinHandle<()>>,
}

impl RunLeaseGuard {
    /// Claims the run lease and renews it with the production cadence.
    pub(crate) async fn acquire(runs: Arc<dyn RunRepository>, run_id: RunId) -> Self {
        Self::acquire_with(runs, run_id, RUN_LEASE_TTL, RUN_LEASE_RENEW_INTERVAL).await
    }

    /// Claims the run lease and renews it every `renew_every` for `ttl`.
    ///
    /// A claim that fails (unsupported backend, or the run is no longer in an
    /// active state) is logged, never fatal: recovery then keeps its pre-lease
    /// behavior for this run.
    pub(crate) async fn acquire_with(
        runs: Arc<dyn RunRepository>,
        run_id: RunId,
        ttl: Duration,
        renew_every: Duration,
    ) -> Self {
        let owner = lease_owner();
        match runs.claim_run_lease(run_id, owner, ttl).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(
                    run = %run_id,
                    "the run lease was not claimed; recovery may settle this run if it appears interrupted"
                );
                return Self {
                    runs: None,
                    run_id,
                    owner,
                    cancel: None,
                    renewal: None,
                };
            }
            Err(error) => {
                tracing::warn!(run = %run_id, %error, "the run lease could not be claimed");
                return Self {
                    runs: None,
                    run_id,
                    owner,
                    cancel: None,
                    renewal: None,
                };
            }
        }
        let cancel = CancellationToken::new();
        let renewal = tokio::spawn(renew_loop(
            runs.clone(),
            run_id,
            owner,
            ttl,
            renew_every,
            cancel.clone(),
        ));
        Self {
            runs: Some(runs),
            run_id,
            owner,
            cancel: Some(cancel),
            renewal: Some(renewal),
        }
    }

    /// This process's lease identity, for diagnostics and tests.
    pub(crate) fn owner(&self) -> &'static str {
        self.owner
    }

    /// Stops renewing and clears the lease. Call only after the run's state is
    /// settled (completed, failed, cancelled or paused); a second call is a
    /// no-op.
    pub(crate) async fn release(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if let Some(renewal) = self.renewal.take() {
            if let Err(error) = renewal.await {
                tracing::warn!(%error, "the run lease renewal task did not stop cleanly");
            }
        }
        if let Some(runs) = self.runs.take() {
            if let Err(error) = runs.release_run_lease(self.run_id, self.owner).await {
                tracing::warn!(run = %self.run_id, %error, "the run lease could not be released");
            }
        }
    }
}

impl Drop for RunLeaseGuard {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}

async fn renew_loop(
    runs: Arc<dyn RunRepository>,
    run_id: RunId,
    owner: &'static str,
    ttl: Duration,
    renew_every: Duration,
    cancel: CancellationToken,
) {
    loop {
        tokio::select! {
            () = cancel.cancelled() => return,
            () = tokio::time::sleep(renew_every) => {
                match runs.renew_run_lease(run_id, owner, ttl).await {
                    Ok(true) => {}
                    // The run settled or another executor took over: nothing
                    // left to renew, and nothing to report.
                    Ok(false) => return,
                    Err(error) => {
                        tracing::warn!(run = %run_id, %error, "the run lease could not be renewed");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{RunState, ThreadId};
    use phoenix_storage_surrealdb::{SurrealRepositories, LOCAL_OWNER_SCOPE};

    async fn seeded_running_run() -> (Arc<dyn RunRepository>, RunId) {
        let repositories = SurrealRepositories::open_isolated(LOCAL_OWNER_SCOPE)
            .await
            .expect("open isolated");
        let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
        let runs: Arc<dyn RunRepository> = Arc::new(store.clone());
        let thread = ThreadId::new();
        store
            .create_thread(thread, None, None)
            .await
            .expect("create thread");
        let run_id = RunId::new();
        store
            .create_run(run_id, thread, "lease test")
            .await
            .expect("create run");
        store
            .transition_run_state(run_id, RunState::Ready)
            .await
            .expect("ready");
        store
            .transition_run_state(run_id, RunState::Running)
            .await
            .expect("running");
        (runs, run_id)
    }

    /// The guard must keep renewing past the original TTL: a recovery pass
    /// running while the executor is alive may never settle the run.
    #[tokio::test]
    async fn run_lease_guard_protects_a_live_run_past_its_ttl() {
        let (runs, run_id) = seeded_running_run().await;
        let mut lease = RunLeaseGuard::acquire_with(
            runs.clone(),
            run_id,
            Duration::from_secs(2),
            Duration::from_millis(100),
        )
        .await;

        tokio::time::sleep(Duration::from_secs(3)).await;
        let summary = runs.recover_in_flight_runs().await.expect("recover");
        assert_eq!(
            (summary.failed, summary.cancelled, summary.resumable),
            (0, 0, 0),
            "renewal keeps the lease alive past the original TTL"
        );

        lease.release().await;
        let summary = runs.recover_in_flight_runs().await.expect("recover");
        assert_eq!(
            summary.failed, 1,
            "a released lease no longer protects the run"
        );
    }

    /// Releasing clears the lease, so the same owner can no longer renew it.
    #[tokio::test]
    async fn run_lease_guard_release_clears_the_lease() {
        let (runs, run_id) = seeded_running_run().await;
        let mut lease = RunLeaseGuard::acquire_with(
            runs.clone(),
            run_id,
            Duration::from_secs(60),
            Duration::from_secs(60),
        )
        .await;
        assert!(
            runs.renew_run_lease(run_id, lease.owner(), Duration::from_secs(60))
                .await
                .expect("renew while held"),
            "the guard owns the lease"
        );
        let owner = lease.owner();
        lease.release().await;
        assert!(
            !runs
                .renew_run_lease(run_id, owner, Duration::from_secs(60))
                .await
                .expect("renew after release"),
            "a released lease cannot be renewed even by its old owner"
        );
    }
}
