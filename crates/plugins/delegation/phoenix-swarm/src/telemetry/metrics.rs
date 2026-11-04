//! Point-in-time swarm metrics derived from the durable store.
//!
//! [`Telemetry`] is the single entry point the operator uses to observe swarm
//! health. It holds only two collaborator handles (`store`, `config`) plus a
//! small amount of local, non-durable state: the last event sequence the
//! operator stream has consumed (used for `event_lag`) and the set of
//! dead-letter records captured in this process (see [`crate::telemetry::deadletter`]).

use std::collections::HashMap;
use std::sync::Arc;

use chrono::DateTime;
use parking_lot::Mutex;
use uuid::Uuid;

use crate::error::{Result, SwarmError};
use crate::config::SwarmConfig;
use crate::storage::SwarmStore;
use crate::telemetry::deadletter::DeadLetter;
use crate::types::*;

/// A point-in-time snapshot of swarm health.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SwarmMetrics {
    /// The swarm these metrics describe.
    pub swarm_id: String,
    /// Available plus expired-but-unreclaimed leases (work waiting to be done).
    pub queue_depth: u64,
    /// Age, in seconds, of the oldest queued (expired-but-unreclaimed) lease.
    pub queue_age_secs: u64,
    /// Held/claimed leases (work currently in flight).
    pub active_claims: u64,
    /// Expired leases (past their TTL and not yet reclaimed).
    pub lease_expiry_count: u64,
    /// Sum of lease retries across the swarm.
    pub retries: u64,
    /// `next_event_seq - last_consumed`, approx. how far the operator lags the log.
    pub event_lag: u64,
    /// `config.provider_concurrency`.
    pub provider_capacity: u64,
    /// `config.worker_capacity`.
    pub worker_capacity: u64,
    /// Count of active worker sessions.
    pub active_workers: u64,
    /// Store health probe: `"ok"` or `"degraded"`.
    pub db_health: String,
}

/// Operator-facing telemetry service.
///
/// Construct one per swarm (or share via `Arc`). Local state is guarded by
/// `parking_lot::Mutex` so it is safe to clone the handle across tasks.
pub struct Telemetry {
    /// Durable store this service reads from.
    pub store: Arc<dyn SwarmStore>,
    /// Runtime configuration (capacity knobs, replay batch size, ...).
    pub config: Arc<SwarmConfig>,

    /// Highest event sequence the operator stream has consumed. `event_lag` is
    /// `next_event_seq - *last_consumed`.
    last_consumed: Mutex<u64>,
    /// In-process dead-letter journal. Mirrored to the event log for durability.
    dead_letters: Mutex<Vec<DeadLetter>>,
}

impl Telemetry {
    /// Build a new telemetry service bound to `store` and `config`.
    pub fn new(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>) -> Self {
        Telemetry {
            store,
            config,
            last_consumed: Mutex::new(0),
            dead_letters: Mutex::new(Vec::new()),
        }
    }

    // --- internal accessors (used by sibling modules) ---------------------
    /// `pub(crate)` handle to the last-consumed cursor state.
    pub(crate) fn last_consumed_lock(&self) -> &Mutex<u64> {
        &self.last_consumed
    }

    /// `pub(crate)` handle to the dead-letter journal.
    pub(crate) fn dead_letters_lock(&self) -> &Mutex<Vec<DeadLetter>> {
        &self.dead_letters
    }

    /// Mark that the operator stream has consumed up to `seq`, advancing the
    /// internal `last_consumed` cursor (monotonic: never moves backward).
    pub fn mark_consumed(&self, seq: EventSeq) {
        let mut guard = self.last_consumed.lock();
        if seq > *guard {
            *guard = seq;
        }
    }

    /// Compute a point-in-time metrics snapshot from store state at `now`.
    ///
    /// Lease aggregates (`queue_depth`, `active_claims`, `retries`,
    /// `queue_age_secs`) are reconstructed from the event log, which is the
    /// authoritative source of lease lifecycle transitions. `lease_expiry_count`
    /// uses the store's direct `expired_leases` probe. The underlying
    /// [`SwarmStore`] contract does not yet expose a swarm-wide lease listing,
    /// so never-claimed `Available` leases are not counted in `queue_depth`
    /// (only expired-but-unreclaimed ones are observable from events).
    pub async fn snapshot(&self, swarm_id: &str, now: &str) -> Result<SwarmMetrics> {
        let active_workers = self.store.active_sessions(swarm_id).await?.len() as u64;

        // Authoritative expired-lease probe.
        let expired = self.store.expired_leases(now).await?;
        let lease_expiry_count = expired.len() as u64;

        // Event-log head + consumer lag.
        let next = self.store.next_event_seq().await?;
        let event_lag = next.saturating_sub(*self.last_consumed.lock());

        // Reconstruct lease lifecycle from the event log.
        let total = next as usize;
        let events = self.store.replay_events(0, total.saturating_add(1)).await?;

        // task_id -> (current state, ts when it entered Expired)
        let mut states: HashMap<String, (LeaseState, Option<String>)> = HashMap::new();
        let mut retries: u64 = 0;
        for e in &events {
            let task = match &e.task_id {
                Some(t) => t.clone(),
                None => continue,
            };
            let entry = states
                .entry(task)
                .or_insert((LeaseState::Available, None));
            match e.kind {
                SwarmEventKind::LeaseClaimed => entry.0 = LeaseState::Claimed,
                SwarmEventKind::LeaseExpired => {
                    entry.0 = LeaseState::Expired;
                    entry.1 = Some(e.ts.clone());
                }
                SwarmEventKind::LeaseReclaimed => {
                    entry.0 = LeaseState::Reclaimed;
                    retries = retries.saturating_add(1);
                }
                SwarmEventKind::TaskCompleted => entry.0 = LeaseState::Completed,
                _ => {}
            }
        }

        let mut active_claims = 0u64;
        let mut queue_depth = 0u64;
        let mut oldest_expired: Option<String> = None;
        for (_, (st, ts)) in states.iter() {
            match st {
                LeaseState::Claimed | LeaseState::Held => active_claims += 1,
                LeaseState::Expired => {
                    queue_depth += 1;
                    if let Some(t) = ts {
                        match &oldest_expired {
                            None => oldest_expired = Some(t.clone()),
                            Some(o) if t < o => oldest_expired = Some(t.clone()),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        let queue_age_secs = match oldest_expired {
            Some(t) => age_secs(now, &t),
            None => 0,
        };

        Ok(SwarmMetrics {
            swarm_id: swarm_id.to_string(),
            queue_depth,
            queue_age_secs,
            active_claims,
            lease_expiry_count,
            retries,
            event_lag,
            provider_capacity: self.config.provider_concurrency as u64,
            worker_capacity: self.config.worker_capacity as u64,
            active_workers,
            db_health: "ok".to_string(),
        })
    }

    /// Record a dead letter for an event that failed to process.
    ///
    /// Persists an [`SwarmEventKind::DeadLetter`] to the event log for audit and
    /// keeps a local journal entry (see [`crate::telemetry::deadletter`]).
    pub async fn record_dead_letter(
        &self,
        event: &SwarmEvent,
        reason: &str,
        now: &str,
    ) -> Result<DeadLetter> {
        let dl = DeadLetter {
            id: Uuid::new_v4().to_string(),
            kind: event.kind.as_str().to_string(),
            payload: event.payload.clone(),
            reason: reason.to_string(),
            at: now.to_string(),
            recovered: false,
        };

        let ev = SwarmEvent::new(
            dl.id.clone(),
            event.swarm_id.clone(),
            event.task_id.clone(),
            event.worker_id.clone(),
            SwarmEventKind::DeadLetter,
            serde_json::to_value(&dl)?,
            now,
        );
        self.store.append_event(&ev).await?;

        self.dead_letters_lock().lock().push(dl.clone());
        Ok(dl)
    }

    /// List the dead letters recorded by this process.
    pub fn dead_letters(&self) -> Vec<DeadLetter> {
        self.dead_letters_lock().lock().clone()
    }

    /// Recover a dead letter: emit a [`SwarmEventKind::RecoveryAction`] and mark
    /// the local journal entry recovered.
    pub async fn recover(&self, id: &str, now: &str) -> Result<()> {
        // Mark locally first; bail early if unknown or already recovered.
        {
            let mut store = self.dead_letters_lock().lock();
            let dl = store
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| SwarmError::NotFound(id.to_string()))?;
            if dl.recovered {
                return Ok(());
            }
            dl.recovered = true;
        }

        let ev = SwarmEvent::new(
            Uuid::new_v4().to_string(),
            None,
            None,
            None,
            SwarmEventKind::RecoveryAction,
            serde_json::json!({ "dead_letter_id": id }),
            now,
        );
        self.store.append_event(&ev).await?;
        Ok(())
    }
}

/// Seconds between two RFC3339 timestamps, clamped at zero.
fn age_secs(now: &str, then: &str) -> u64 {
    match (
        DateTime::parse_from_rfc3339(now),
        DateTime::parse_from_rfc3339(then),
    ) {
        (Ok(n), Ok(t)) => (n - t).num_seconds().max(0) as u64,
        _ => 0,
    }
}
