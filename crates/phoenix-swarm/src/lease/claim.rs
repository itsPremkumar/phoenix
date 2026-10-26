//! The [`LeaseService`]: creation, atomic claiming, fencing-guarded state transitions,
//! completion, and TTL-based reclamation of task leases.

use std::sync::Arc;

use uuid::Uuid;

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

    /// Reclaim every lease whose `expires_at` is before `now` and is still `Claimed`/`Held`.
    ///
    /// For each expired lease we emit [`SwarmEventKind::LeaseExpired`], then call the
    /// store's atomic [`SwarmStore::reclaim_lease`] (which bumps `generation`, mints a new
    /// fence, preserves the previous `partial_result`, clears the worker, and sets `state`
    /// to `Reclaimed`), then emit [`SwarmEventKind::LeaseReclaimed`]. The reclaimed leases
    /// are returned for the caller's bookkeeping.
    pub async fn reclaim_expired(&self, now: &str) -> Result<Vec<TaskLease>> {
        let expired = self.store.expired_leases(now).await?;
        let mut reclaimed = Vec::with_capacity(expired.len());

        for lease in &expired {
            let expired_event = SwarmEvent::new(
                format!("evt:{}:expired", lease.lease_id),
                Some(lease.swarm_id.clone()),
                Some(lease.task_id.clone()),
                lease.worker_id.clone(),
                SwarmEventKind::LeaseExpired,
                serde_json::json!({
                    "lease_id": lease.lease_id,
                    "expires_at": lease.expires_at,
                }),
                now.to_string(),
            );
            self.store.append_event(&expired_event).await?;

            let reclaimed_lease = self
                .store
                .reclaim_lease(&lease.lease_id, "ttl_expired", now)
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
                    "reason": "ttl_expired",
                }),
                now.to_string(),
            );
            self.store.append_event(&reclaimed_event).await?;
            reclaimed.push(reclaimed_lease);
        }

        Ok(reclaimed)
    }
}
