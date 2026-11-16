use crate::error::Result;
use crate::storage::SwarmStore;
use crate::types::*;

use super::claim::LeaseService;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReconcileReport {
    pub evaluated: u64,
    pub reclaimed: u64,
    pub expired: u64,
    pub orphans: u64,
}

impl LeaseService {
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
                    matches!(
                        s.status,
                        SessionStatus::Disconnected | SessionStatus::Revoked
                    )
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
