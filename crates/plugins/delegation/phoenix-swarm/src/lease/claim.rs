//! The [`LeaseService`]: creation, atomic claiming, fencing-guarded state transitions,
//! completion, and TTL-based reclamation of task leases.

use std::sync::Arc;

use uuid::Uuid;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

/// Service for managing the lifecycle of fenced task leases.
///
/// All operations go through the injected [`SwarmStore`] (atomic compare-and-set for the
/// claim, plain reads/writes elsewhere) and emit durable [`SwarmEvent`]s for replay.
pub struct LeaseService {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,
}

impl LeaseService {
    pub fn new(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>) -> Self {
        Self { store, config }
    }

    /// Create an `Available` lease for a task.
    ///
    /// Fence starts at `FencingToken(0)`, `generation` at `0`, and `state` at `Available`
    /// with no holding worker. Nothing is claimed yet; a worker claims it via [`Self::claim`].
    pub async fn create_for_task(
        &self,
        task_id: &str,
        swarm_id: &str,
        owner_id: &str,
        _now: &str,
    ) -> Result<TaskLease> {
        let lease = TaskLease {
            lease_id: format!("lease:{}", Uuid::new_v4()),
            task_id: task_id.to_string(),
            swarm_id: swarm_id.to_string(),
            owner_id: owner_id.to_string(),
            worker_id: None,
            fence: FencingToken(0),
            generation: 0,
            state: LeaseState::Available,
            claimed_at: None,
            expires_at: None,
            partial_result: None,
            reclaim_reason: None,
            retries: 0,
        };
        self.store.put_lease(&lease).await?;
        Ok(lease)
    }

    /// Atomically claim the lease for a task.
    ///
    /// The worker passes the `fence` (and `generation`) it obtained from its session, so a
    /// zombie worker carrying a stale, lower fence is rejected by the store's
    /// compare-and-set on `(task_id, generation)`. On success the claim is persisted (with
    /// `claimed_at`/`expires_at` derived from `config.lease_ttl_secs`) and a
    /// [`SwarmEventKind::LeaseClaimed`] event is emitted. On a lost race the store returns
    /// [`SwarmError::ClaimRaceLost`], which is propagated unchanged.
    pub async fn claim(
        &self,
        task_id: &str,
        worker_id: &str,
        fence: FencingToken,
        generation: u64,
        now: &str,
    ) -> Result<TaskLease> {
        let lease = self
            .store
            .claim_lease(
                task_id,
                worker_id,
                fence,
                generation,
                now,
                self.config.lease_ttl_secs,
            )
            .await?;

        let event = SwarmEvent::new(
            format!("evt:{}:{}", lease.lease_id, lease.generation),
            Some(lease.swarm_id.clone()),
            Some(lease.task_id.clone()),
            Some(worker_id.to_string()),
            SwarmEventKind::LeaseClaimed,
            serde_json::json!({
                "lease_id": lease.lease_id,
                "generation": lease.generation,
                "fence": lease.fence.as_u64(),
            }),
            now.to_string(),
        );
        self.store.append_event(&event).await?;
        Ok(lease)
    }

    /// Mark a claimed lease `Held` (work started) only if `fence` matches the lease fence.
    ///
    /// An exact fence match is required: any mismatch (stale zombie, or unknown worker)
    /// yields [`SwarmError::FenceConflict`]. A lease that is not currently `Claimed`
    /// yields [`SwarmError::LeaseStateInvalid`].
    pub async fn begin_work(&self, lease_id: &str, fence: FencingToken) -> Result<TaskLease> {
        let mut lease = self
            .store
            .get_lease(lease_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(lease_id.to_string()))?;

        if fence != lease.fence {
            return Err(SwarmError::FenceConflict(
                lease_id.to_string(),
                lease.fence.as_u64(),
                fence.as_u64(),
            ));
        }

        match lease.state {
            LeaseState::Claimed => {
                lease.state = LeaseState::Held;
                self.store.put_lease(&lease).await?;
                Ok(lease)
            }
            other => Err(SwarmError::LeaseStateInvalid(
                lease_id.to_string(),
                other.as_str().to_string(),
            )),
        }
    }

    /// Complete a held lease.
    ///
    /// Preserves an optional `partial` result and a `reason`, sets `state` to `Completed`,
    /// and emits [`SwarmEventKind::TaskCompleted`]. A terminal (already completed/reclaimed)
    /// lease is refused with [`SwarmError::LeaseStateInvalid`].
    pub async fn complete(
        &self,
        lease_id: &str,
        partial: Option<serde_json::Value>,
        reason: Option<&str>,
        now: &str,
    ) -> Result<()> {
        let lease = self
            .store
            .get_lease(lease_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(lease_id.to_string()))?;

        if lease.state.is_terminal() {
            return Err(SwarmError::LeaseStateInvalid(
                lease_id.to_string(),
                lease.state.as_str().to_string(),
            ));
        }

        self.store.complete_lease(lease_id, partial, reason).await?;

        let event = SwarmEvent::new(
            format!("evt:{}:completed", lease_id),
            Some(lease.swarm_id.clone()),
            Some(lease.task_id.clone()),
            lease.worker_id.clone(),
            SwarmEventKind::TaskCompleted,
            serde_json::json!({
                "lease_id": lease_id,
                "generation": lease.generation,
                "reason": reason,
            }),
            now.to_string(),
        );
        self.store.append_event(&event).await?;
        Ok(())
    }

    /// Manually reassign a non-terminal lease and record the new fenced generation.
    ///
    /// The storage adapter performs the terminal-state guard and increments the
    /// fence/generation. This service owns the corresponding durable lifecycle event.
    pub async fn reassign(&self, lease_id: &str, reason: &str, now: &str) -> Result<TaskLease> {
        let current = self
            .store
            .get_lease(lease_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(lease_id.into()))?;
        if current.state.is_terminal() {
            return Err(SwarmError::LeaseStateInvalid(
                lease_id.into(),
                current.state.as_str().into(),
            ));
        }

        let reassigned = self.store.reclaim_lease(lease_id, reason, now).await?;
        let event = SwarmEvent::new(
            format!("evt:{}:reassigned:{}", lease_id, reassigned.generation),
            Some(reassigned.swarm_id.clone()),
            Some(reassigned.task_id.clone()),
            None,
            SwarmEventKind::LeaseReclaimed,
            serde_json::json!({
                "lease_id": lease_id,
                "previous_generation": current.generation,
                "generation": reassigned.generation,
                "fence": reassigned.fence.as_u64(),
                "reason": reason,
                "operator_reassignment": true,
            }),
            now.to_string(),
        );
        self.store.append_event(&event).await?;
        Ok(reassigned)
    }

    /// Reclaim every lease whose `expires_at` is before `now` and is still `Claimed`/`Held`.
    ///
    /// For each expired lease we emit [`SwarmEventKind::LeaseExpired`], then call the
    /// store's atomic [`SwarmStore::reclaim_lease`] (which bumps `generation`, mints a new
    /// fence, preserves the previous `partial_result`, clears the worker, and sets `state`
    /// to `Reclaimed`), then emit [`SwarmEventKind::LeaseReclaimed`]. The reclaimed leases
    /// are returned for the caller's bookkeeping.
    pub async fn reclaim_expired(&self, now: &str) -> Result<Vec<TaskLease>> {
        self.reclaim_expired_matching(None, None, "ttl_expired", now)
            .await
    }

    /// Reclaim expired leases in one swarm only.
    ///
    /// This is the request-scoped variant for operator routes; it prevents a
    /// swarm-specific action from changing leases owned by unrelated swarms.
    pub async fn reclaim_expired_in_swarm(
        &self,
        swarm_id: &str,
        now: &str,
    ) -> Result<Vec<TaskLease>> {
        self.reclaim_expired_matching(Some(swarm_id), None, "ttl_expired", now)
            .await
    }

    /// Reclaim only the expired lease for one task in one swarm.
    pub async fn reclaim_expired_for_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        reason: &str,
        now: &str,
    ) -> Result<Vec<TaskLease>> {
        self.reclaim_expired_matching(Some(swarm_id), Some(task_id), reason, now)
            .await
    }

    async fn reclaim_expired_matching(
        &self,
        swarm_id: Option<&str>,
        task_id: Option<&str>,
        reason: &str,
        now: &str,
    ) -> Result<Vec<TaskLease>> {
        let expired = self.store.expired_leases(now).await?;
        let expired: Vec<_> = expired
            .into_iter()
            .filter(|lease| {
                swarm_id.is_none_or(|id| lease.swarm_id == id)
                    && task_id.is_none_or(|id| lease.task_id == id)
            })
            .collect();
        let mut reclaimed = Vec::with_capacity(expired.len());

        for lease in expired {
            let expired_event = SwarmEvent::new(
                format!("evt:{}:expired", lease.lease_id),
                Some(lease.swarm_id.clone()),
                Some(lease.task_id.clone()),
                lease.worker_id.clone(),
                SwarmEventKind::LeaseExpired,
                serde_json::json!({
                    "lease_id": lease.lease_id,
                    "expires_at": lease.expires_at,
                    "reason": reason,
                }),
                now.to_string(),
            );
            self.store.append_event(&expired_event).await?;

            let reclaimed_lease = self
                .store
                .reclaim_lease(&lease.lease_id, reason, now)
                .await?;

            let reclaimed_event = SwarmEvent::new(
                format!("evt:{}:reclaimed", lease.lease_id),
                Some(reclaimed_lease.swarm_id.clone()),
                Some(reclaimed_lease.task_id.clone()),
                None,
                SwarmEventKind::LeaseReclaimed,
                serde_json::json!({
                    "lease_id": reclaimed_lease.lease_id,
                    "generation": reclaimed_lease.generation,
                    "fence": reclaimed_lease.fence.as_u64(),
                    "reason": reason,
                }),
                now.to_string(),
            );
            self.store.append_event(&reclaimed_event).await?;
            reclaimed.push(reclaimed_lease);
        }

        Ok(reclaimed)
    }
}

#[cfg(test)]
mod scoped_reclaim_tests {
    use super::*;
    use crate::storage::{MemorySwarmStore, SwarmStore};

    fn expired_lease(task_id: &str, swarm_id: &str) -> TaskLease {
        TaskLease {
            lease_id: format!("lease:{task_id}"),
            task_id: task_id.into(),
            swarm_id: swarm_id.into(),
            owner_id: "owner".into(),
            worker_id: Some("worker".into()),
            fence: FencingToken(3),
            generation: 3,
            state: LeaseState::Claimed,
            claimed_at: Some("2020-01-01T00:00:00Z".into()),
            expires_at: Some("2020-01-01T00:01:00Z".into()),
            partial_result: None,
            reclaim_reason: None,
            retries: 0,
        }
    }

    #[tokio::test]
    async fn task_scoped_reclaim_does_not_change_another_swarms_lease() {
        let store = Arc::new(MemorySwarmStore::new());
        let target = expired_lease("task-a", "swarm-a");
        let other = expired_lease("task-b", "swarm-b");
        store.put_lease(&target).await.unwrap();
        store.put_lease(&other).await.unwrap();
        let service = LeaseService::new(store.clone(), Arc::new(SwarmConfig::default()));
        let now = chrono::Utc::now().to_rfc3339();

        let reclaimed = service
            .reclaim_expired_for_task("swarm-a", "task-a", "operator reassign", &now)
            .await
            .unwrap();

        assert_eq!(reclaimed.len(), 1);
        assert_eq!(reclaimed[0].swarm_id, "swarm-a");
        assert_eq!(
            store
                .get_lease(&other.lease_id)
                .await
                .unwrap()
                .unwrap()
                .state,
            LeaseState::Claimed
        );
    }

    #[tokio::test]
    async fn manual_reassignment_records_its_generation_transition() {
        let store = Arc::new(MemorySwarmStore::new());
        let mut lease = expired_lease("task-manual", "swarm-a");
        lease.state = LeaseState::Available;
        lease.worker_id = None;
        lease.expires_at = None;
        store.put_lease(&lease).await.unwrap();
        let service = LeaseService::new(store.clone(), Arc::new(SwarmConfig::default()));
        let now = chrono::Utc::now().to_rfc3339();

        let reassigned = service
            .reassign(&lease.lease_id, "operator requested", &now)
            .await
            .unwrap();
        let events = store.replay_events(0, 10).await.unwrap();

        assert_eq!(reassigned.state, LeaseState::Reclaimed);
        assert_eq!(reassigned.generation, lease.generation + 1);
        assert_eq!(events.len(), 1);
    }
}
