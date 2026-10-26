//! Startup / shutdown reconciliation of task leases against worker-session liveness.
//!
//! At startup we want to reclaim any lease still `Claimed`/`Held` by a worker whose
//! session is `Disconnected` or `Revoked` (or missing entirely) — those workers can no
//! longer make progress, so their work must be reassigned. At shutdown we mark any lease
//! still `Held` as `Expired` so the next startup reclaims and reassigns it.

use crate::error::Result;
use crate::storage::SwarmStore;
use crate::types::*;

use super::claim::LeaseService;

/// A summary of a reconciliation pass.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReconcileReport {
    /// Number of leases evaluated during the pass.
    pub evaluated: u64,
    /// Number of leases reclaimed from dead/orphaned workers.
    pub reclaimed: u64,
    /// Number of leases transitioned to `Expired`.
    pub expired: u64,
    /// Number of leases whose holding worker session is missing.
    pub orphans: u64,
}

// NOTE: Reconciliation must enumerate *all* leased tasks, but the `SwarmStore` trait
// currently has no `all_leases` / `leases_for_swarm` enumeration method (only
// `expired_leases`, which is TTL-scoped). To keep this change scoped to the `lease`
// module we call `store.all_leases()` below; that method must be added to `SwarmStore`
// (and every backend) for this to compile. Wire it in when extending the store.

impl LeaseService {
    /// Startup reconciliation: reclaim leases held by dead or orphaned workers.
    ///
    /// Scans every `Claimed`/`Held` lease. For each, looks up the holding worker's
    /// session via [`SwarmStore::session_by_worker`]. If the session is missing
    /// (`orphans`) or its status is `Disconnected`/`Revoked` (`reclaimed`), the lease is
    /// reclaimed (emit `LeaseExpired` then `LeaseReclaimed`). Returns an aggregate report.
    pub async fn reconcile_on_startup(&self, now: &str) -> Result<ReconcileReport> {
        let mut report = ReconcileReport {
            evaluated: 0,
            reclaimed: 0,
            expired: 0,
            orphans: 0,
        };

        let leases = self.store.all_leases().await?;
        for lease in leases {
            if !matches!(lease.state, LeaseState::Claimed | LeaseState::Held) {
                continue;
            }
            report.evaluated += 1;

            let worker_id = match &lease.worker_id {
                Some(w) => w,
                None => continue,
            };

            let session = self
                .store
                .session_by_worker(&lease.swarm_id, worker_id)
                .await?;

            let dead = match &session {
                None => true,
                Some(s) => {
                    matches!(s.status, SessionStatus::Disconnected | SessionStatus::Revoked)
                }
            };

            if !dead {
                continue;
            }

            if session.is_none() {
                report.orphans += 1;
            }

            let expired_event = SwarmEvent::new(
                format!("evt:{}:expired", lease.lease_id),
                Some(lease.swarm_id.clone()),
                Some(lease.task_id.clone()),
                lease.worker_id.clone(),
                SwarmEventKind::LeaseExpired,
                serde_json::json!({
                    "lease_id": lease.lease_id,
                    "session_status": session.as_ref().map(|s| s.status.as_str()),
                }),
                now.to_string(),
            );
            self.store.append_event(&expired_event).await?;

            self.store
                .reclaim_lease(&lease.lease_id, "session_dead_on_startup", now)
                .await?;

            let reclaimed_event = SwarmEvent::new(
                format!("evt:{}:reclaimed", lease.lease_id),
                Some(lease.swarm_id.clone()),
                Some(lease.task_id.clone()),
                None,
                SwarmEventKind::LeaseReclaimed,
                serde_json::json!({
                    "lease_id": lease.lease_id,
                    "reason": "session_dead_on_startup",
                }),
                now.to_string(),
            );
            self.store.append_event(&reclaimed_event).await?;
            report.reclaimed += 1;
        }

        Ok(report)
    }

    /// Shutdown reconciliation: mark any still-`Held` leases as `Expired`.
    ///
    /// These will be reclaimed and reassigned on the next startup. We mutate via
    /// [`SwarmStore::put_lease`] and emit `LeaseExpired` for each. (No `Reclaimed` event:
    /// reassignment happens later.)
    pub async fn reconcile_on_shutdown(&self, now: &str) -> Result<ReconcileReport> {
        let mut report = ReconcileReport {
            evaluated: 0,
            reclaimed: 0,
            expired: 0,
            orphans: 0,
        };

        let leases = self.store.all_leases().await?;
        for mut lease in leases {
            if lease.state != LeaseState::Held {
                continue;
            }
            report.evaluated += 1;

            lease.state = LeaseState::Expired;
            self.store.put_lease(&lease).await?;

            let event = SwarmEvent::new(
                format!("evt:{}:expired", lease.lease_id),
                Some(lease.swarm_id.clone()),
                Some(lease.task_id.clone()),
                lease.worker_id.clone(),
                SwarmEventKind::LeaseExpired,
                serde_json::json!({
                    "lease_id": lease.lease_id,
                    "reason": "shutdown",
                }),
                now.to_string(),
            );
            self.store.append_event(&event).await?;
            report.expired += 1;
        }

        Ok(report)
    }
}

// Keep `Arc` referenced for downstream tooling/clarity even though it is only used via
// the fields of `LeaseService` (which are already `Arc`). Imported for symmetry with the
// other lease modules; harmless if unused.
#[allow(unused_imports)]
use Arc as _ArcAlias;
