use std::collections::HashMap;
use std::sync::Arc;

use chrono::DateTime;
use parking_lot::Mutex;
use uuid::Uuid;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::telemetry::deadletter::DeadLetter;
use crate::types::*;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SwarmMetrics {
    pub swarm_id: String,
    pub queue_depth: u64,
    pub queue_age_secs: u64,
    pub active_claims: u64,
    pub lease_expiry_count: u64,
    pub retries: u64,
    pub event_lag: u64,
    pub provider_capacity: u64,
    pub worker_capacity: u64,
    pub active_workers: u64,
    pub db_health: String,
}

pub struct Telemetry {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,

    last_consumed: Mutex<u64>,
    dead_letters: Mutex<Vec<DeadLetter>>,
}

impl Telemetry {
    pub fn new(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>) -> Self {
        Telemetry {
            store,
            config,
            last_consumed: Mutex::new(0),
            dead_letters: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn last_consumed_lock(&self) -> &Mutex<u64> {
        &self.last_consumed
    }

    pub(crate) fn dead_letters_lock(&self) -> &Mutex<Vec<DeadLetter>> {
        &self.dead_letters
    }

    pub fn mark_consumed(&self, seq: EventSeq) {
        let mut guard = self.last_consumed.lock();
        if seq > *guard {
            *guard = seq;
        }
    }

    pub async fn snapshot(&self, swarm_id: &str, now: &str) -> Result<SwarmMetrics> {
        let active_workers = self.store.active_sessions(swarm_id).await?.len() as u64;

        let expired = self.store.expired_leases(now).await?;
        let lease_expiry_count = expired.len() as u64;

        let next = self.store.next_event_seq().await?;
        let event_lag = next.saturating_sub(*self.last_consumed.lock());

        let total = next as usize;
        let events = self.store.replay_events(0, total.saturating_add(1)).await?;

        let mut states: HashMap<String, (LeaseState, Option<String>)> = HashMap::new();
        let mut retries: u64 = 0;
        for e in &events {
            let task = match &e.task_id {
                Some(t) => t.clone(),
                None => continue,
            };
            let entry = states.entry(task).or_insert((LeaseState::Available, None));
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

    pub fn dead_letters(&self) -> Vec<DeadLetter> {
        self.dead_letters_lock().lock().clone()
    }

    pub async fn recover(&self, id: &str, now: &str) -> Result<()> {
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

fn age_secs(now: &str, then: &str) -> u64 {
    match (
        DateTime::parse_from_rfc3339(now),
        DateTime::parse_from_rfc3339(then),
    ) {
        (Ok(n), Ok(t)) => (n - t).num_seconds().max(0) as u64,
        _ => 0,
    }
}
