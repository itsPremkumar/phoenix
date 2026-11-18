use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;
use parking_lot::Mutex as PlMutex;

use crate::error::{Result, SwarmError};
use crate::types::*;

pub mod migrate;
#[cfg(feature = "surrealdb")]
pub(crate) mod surreal_common;
pub mod surrealdb;

#[async_trait]
pub trait SwarmStore: Send + Sync + std::fmt::Debug {
    async fn migrate(&self) -> Result<()>;

    async fn put_credential(&self, c: &Credential) -> Result<()>;
    async fn get_credential(&self, id: &str) -> Result<Option<Credential>>;
    async fn revoke_credential(&self, id: &str, at: &str, reason: &str) -> Result<()>;

    async fn put_session(&self, s: &WorkerSession) -> Result<()>;
    async fn get_session(&self, id: &str) -> Result<Option<WorkerSession>>;
    async fn session_by_worker(
        &self,
        swarm_id: &str,
        worker_id: &str,
    ) -> Result<Option<WorkerSession>>;
    async fn active_sessions(&self, swarm_id: &str) -> Result<Vec<WorkerSession>>;
    async fn session_by_reconnect_token(&self, token: &str) -> Result<Option<WorkerSession>>;

    async fn put_lease(&self, l: &TaskLease) -> Result<()>;
    async fn get_lease(&self, id: &str) -> Result<Option<TaskLease>>;
    async fn lease_for_task(&self, task_id: &str) -> Result<Option<TaskLease>>;
    async fn claim_lease(
        &self,
        task_id: &str,
        worker_id: &str,
        fence: FencingToken,
        generation: u64,
        now: &str,
        ttl_secs: u64,
    ) -> Result<TaskLease>;
    async fn complete_lease(
        &self,
        lease_id: &str,
        partial: Option<serde_json::Value>,
        reason: Option<&str>,
    ) -> Result<()>;
    async fn reclaim_lease(&self, lease_id: &str, reason: &str, now: &str) -> Result<TaskLease>;
    async fn expired_leases(&self, now: &str) -> Result<Vec<TaskLease>>;

    async fn append_message(&self, m: &PeerMessage) -> Result<()>;
    async fn ack_message(&self, id: &str, at: &str) -> Result<()>;
    async fn messages_for_worker(&self, worker_id: &str, limit: usize) -> Result<Vec<PeerMessage>>;
    async fn messages_for_topic(&self, topic: &str, limit: usize) -> Result<Vec<PeerMessage>>;

    async fn append_event(&self, e: &SwarmEvent) -> Result<EventSeq>;
    async fn replay_events(&self, after_seq: EventSeq, limit: usize) -> Result<Vec<SwarmEvent>>;
    async fn replay_events_for_swarm(
        &self,
        swarm_id: &str,
        after_seq: EventSeq,
        limit: usize,
    ) -> Result<Vec<SwarmEvent>> {
        const SCAN_BATCH: usize = 256;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut cursor = after_seq;
        let mut scoped = Vec::with_capacity(limit.min(SCAN_BATCH));
        loop {
            let page = self.replay_events(cursor, SCAN_BATCH).await?;
            if page.is_empty() {
                break;
            }
            let exhausted = page.len() < SCAN_BATCH;
            cursor = page.last().map(|event| event.seq).unwrap_or(cursor);
            scoped.extend(
                page.into_iter()
                    .filter(|event| event.swarm_id.as_deref() == Some(swarm_id)),
            );
            if scoped.len() >= limit {
                scoped.truncate(limit);
                break;
            }
            if exhausted {
                break;
            }
        }
        Ok(scoped)
    }
    async fn next_event_seq(&self) -> Result<EventSeq>;

    async fn append_note(&self, n: &BlackboardNote) -> Result<()>;
    async fn notes(&self, swarm_id: &str, scope: &str) -> Result<Vec<BlackboardNote>>;
    async fn note_conflicts(&self, swarm_id: &str) -> Result<Vec<(NoteId, Vec<NoteId>)>>;

    async fn put_proposal(&self, p: &PlanProposal) -> Result<()>;
    async fn get_proposal(&self, id: &str) -> Result<Option<PlanProposal>>;
    async fn proposals_for_swarm(&self, swarm_id: &str) -> Result<Vec<PlanProposal>>;

    async fn all_leases(&self) -> Result<Vec<TaskLease>>;
    async fn active_leases(&self, swarm_id: &str) -> Result<Vec<TaskLease>>;
}

#[derive(Debug, Default)]
pub struct MemorySwarmStore {
    credentials: PlMutex<HashMap<String, Credential>>,
    sessions: PlMutex<HashMap<String, WorkerSession>>,
    leases: PlMutex<HashMap<String, TaskLease>>,
    task_to_lease: PlMutex<HashMap<String, String>>,
    messages: PlMutex<Vec<PeerMessage>>,
    events: PlMutex<Vec<SwarmEvent>>,
    event_seq: AtomicU64,
    notes: PlMutex<Vec<BlackboardNote>>,
    proposals: PlMutex<HashMap<String, PlanProposal>>,
}

impl MemorySwarmStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl SwarmStore for MemorySwarmStore {
    async fn migrate(&self) -> Result<()> {
        Ok(())
    }

    async fn put_credential(&self, c: &Credential) -> Result<()> {
        self.credentials.lock().insert(c.id.clone(), c.clone());
        Ok(())
    }

    async fn get_credential(&self, id: &str) -> Result<Option<Credential>> {
        Ok(self.credentials.lock().get(id).cloned())
    }

    async fn revoke_credential(&self, id: &str, at: &str, reason: &str) -> Result<()> {
        let mut creds = self.credentials.lock();
        let c = creds
            .get_mut(id)
            .ok_or_else(|| SwarmError::NotFound(id.into()))?;
        c.revoked_at = Some(at.into());
        c.revoke_reason = Some(reason.into());
        Ok(())
    }

    async fn put_session(&self, s: &WorkerSession) -> Result<()> {
        self.sessions.lock().insert(s.session_id.clone(), s.clone());
        Ok(())
    }

    async fn get_session(&self, id: &str) -> Result<Option<WorkerSession>> {
        Ok(self.sessions.lock().get(id).cloned())
    }

    async fn session_by_worker(
        &self,
        swarm_id: &str,
        worker_id: &str,
    ) -> Result<Option<WorkerSession>> {
        Ok(self
            .sessions
            .lock()
            .values()
            .find(|s| s.swarm_id == swarm_id && s.worker_id == worker_id)
            .cloned())
    }

    async fn active_sessions(&self, swarm_id: &str) -> Result<Vec<WorkerSession>> {
        Ok(self
            .sessions
            .lock()
            .values()
            .filter(|s| s.swarm_id == swarm_id && s.status.accepts_work())
            .cloned()
            .collect())
    }

    async fn session_by_reconnect_token(&self, token: &str) -> Result<Option<WorkerSession>> {
        Ok(self
            .sessions
            .lock()
            .values()
            .find(|s| s.reconnect_token.as_deref() == Some(token))
            .cloned())
    }

    async fn put_lease(&self, l: &TaskLease) -> Result<()> {
        self.task_to_lease
            .lock()
            .insert(l.task_id.clone(), l.lease_id.clone());
        self.leases.lock().insert(l.lease_id.clone(), l.clone());
        Ok(())
    }

    async fn get_lease(&self, id: &str) -> Result<Option<TaskLease>> {
        Ok(self.leases.lock().get(id).cloned())
    }

    async fn lease_for_task(&self, task_id: &str) -> Result<Option<TaskLease>> {
        let map = self.task_to_lease.lock();
        match map.get(task_id) {
            Some(lid) => Ok(self.leases.lock().get(lid).cloned()),
            None => Ok(None),
        }
    }

    async fn claim_lease(
        &self,
        task_id: &str,
        worker_id: &str,
        fence: FencingToken,
        generation: u64,
        now: &str,
        ttl_secs: u64,
    ) -> Result<TaskLease> {
        let mut leases = self.leases.lock();
        let lid = self.task_to_lease.lock().get(task_id).cloned();
        let lid = match lid {
            Some(l) => l,
            None => return Err(SwarmError::ClaimRaceLost(task_id.into())),
        };
        let lease = leases
            .get_mut(&lid)
            .ok_or_else(|| SwarmError::NotFound(lid.clone()))?;
        if lease.state != LeaseState::Available {
            return Err(SwarmError::ClaimRaceLost(task_id.into()));
        }
        lease.state = LeaseState::Claimed;
        lease.worker_id = Some(worker_id.into());
        lease.fence = fence;
        lease.generation = generation;
        lease.claimed_at = Some(now.into());
        lease.expires_at = Some(add_secs_rfc3339(now, ttl_secs));
        Ok(lease.clone())
    }

    async fn complete_lease(
        &self,
        lease_id: &str,
        partial: Option<serde_json::Value>,
        reason: Option<&str>,
    ) -> Result<()> {
        let mut leases = self.leases.lock();
        let l = leases
            .get_mut(lease_id)
            .ok_or_else(|| SwarmError::NotFound(lease_id.into()))?;
        l.state = LeaseState::Completed;
        l.partial_result = partial;
        if reason.is_some() {
            l.reclaim_reason = reason.map(str::to_string);
        }
        Ok(())
    }

    async fn reclaim_lease(&self, lease_id: &str, reason: &str, now: &str) -> Result<TaskLease> {
        let mut leases = self.leases.lock();
        let l = leases
            .get_mut(lease_id)
            .ok_or_else(|| SwarmError::NotFound(lease_id.into()))?;
        l.reclaim_reason = Some(reason.into());
        l.state = LeaseState::Reclaimed;
        l.worker_id = None;
        l.generation += 1;
        l.fence = l.fence.next();
        l.expires_at = Some(add_secs_rfc3339(now, 0));
        Ok(l.clone())
    }

    async fn expired_leases(&self, now: &str) -> Result<Vec<TaskLease>> {
        Ok(self
            .leases
            .lock()
            .values()
            .filter(|l| {
                (l.state == LeaseState::Claimed || l.state == LeaseState::Held)
                    && l.expires_at.as_deref().map(|e| now >= e).unwrap_or(false)
            })
            .cloned()
            .collect())
    }

    async fn append_message(&self, m: &PeerMessage) -> Result<()> {
        self.messages.lock().push(m.clone());
        Ok(())
    }

    async fn ack_message(&self, id: &str, at: &str) -> Result<()> {
        let mut msgs = self.messages.lock();
        let m = msgs
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| SwarmError::NotFound(id.into()))?;
        m.acked = true;
        m.acked_at = Some(at.into());
        Ok(())
    }

    async fn messages_for_worker(&self, worker_id: &str, limit: usize) -> Result<Vec<PeerMessage>> {
        let out: Vec<PeerMessage> = self
            .messages
            .lock()
            .iter()
            .filter(|m| matches!(&m.target, MessageTarget::Worker(w) if w == worker_id))
            .rev()
            .take(limit)
            .cloned()
            .collect();
        Ok(out)
    }

    async fn messages_for_topic(&self, topic: &str, limit: usize) -> Result<Vec<PeerMessage>> {
        let out: Vec<PeerMessage> = self
            .messages
            .lock()
            .iter()
            .filter(|m| matches!(&m.target, MessageTarget::Topic(t) if t == topic))
            .rev()
            .take(limit)
            .cloned()
            .collect();
        Ok(out)
    }

    async fn append_event(&self, e: &SwarmEvent) -> Result<EventSeq> {
        let mut events = self.events.lock();
        let seq = self.event_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let mut e = e.clone();
        e.seq = seq;
        events.push(e.clone());
        Ok(seq)
    }

    async fn replay_events(&self, after_seq: EventSeq, limit: usize) -> Result<Vec<SwarmEvent>> {
        let out: Vec<SwarmEvent> = self
            .events
            .lock()
            .iter()
            .filter(|e| e.seq > after_seq)
            .take(limit)
            .cloned()
            .collect();
        Ok(out)
    }

    async fn replay_events_for_swarm(
        &self,
        swarm_id: &str,
        after_seq: EventSeq,
        limit: usize,
    ) -> Result<Vec<SwarmEvent>> {
        let out = self
            .events
            .lock()
            .iter()
            .filter(|event| event.seq > after_seq && event.swarm_id.as_deref() == Some(swarm_id))
            .take(limit)
            .cloned()
            .collect();
        Ok(out)
    }

    async fn next_event_seq(&self) -> Result<EventSeq> {
        Ok(self.event_seq.load(Ordering::SeqCst))
    }

    async fn append_note(&self, n: &BlackboardNote) -> Result<()> {
        self.notes.lock().push(n.clone());
        Ok(())
    }

    async fn notes(&self, swarm_id: &str, scope: &str) -> Result<Vec<BlackboardNote>> {
        let out: Vec<BlackboardNote> = self
            .notes
            .lock()
            .iter()
            .filter(|n| {
                n.swarm_id == swarm_id && (scope == "*" || n.tags.iter().any(|t| t == scope))
            })
            .cloned()
            .collect();
        Ok(out)
    }

    async fn note_conflicts(&self, swarm_id: &str) -> Result<Vec<(NoteId, Vec<NoteId>)>> {
        let notes = self.notes.lock();
        let mut conflicts = Vec::new();
        for n in notes.iter().filter(|n| n.swarm_id == swarm_id) {
            if !n.supersedes.is_empty() {
                conflicts.push((n.id.clone(), n.supersedes.clone()));
            }
        }
        Ok(conflicts)
    }

    async fn put_proposal(&self, p: &PlanProposal) -> Result<()> {
        self.proposals.lock().insert(p.id.clone(), p.clone());
        Ok(())
    }

    async fn get_proposal(&self, id: &str) -> Result<Option<PlanProposal>> {
        Ok(self.proposals.lock().get(id).cloned())
    }

    async fn proposals_for_swarm(&self, swarm_id: &str) -> Result<Vec<PlanProposal>> {
        Ok(self
            .proposals
            .lock()
            .values()
            .filter(|p| p.swarm_id == swarm_id)
            .cloned()
            .collect())
    }

    async fn all_leases(&self) -> Result<Vec<TaskLease>> {
        Ok(self.leases.lock().values().cloned().collect())
    }

    async fn active_leases(&self, swarm_id: &str) -> Result<Vec<TaskLease>> {
        Ok(self
            .leases
            .lock()
            .values()
            .filter(|l| l.swarm_id == swarm_id)
            .cloned()
            .collect())
    }
}

fn add_secs_rfc3339(now: &str, secs: u64) -> String {
    add_secs_rfc3339_pub(now, secs)
}

pub(crate) fn add_secs_rfc3339_pub(now: &str, secs: u64) -> String {
    match chrono::DateTime::parse_from_rfc3339(now) {
        Ok(dt) => (dt + chrono::Duration::seconds(secs as i64))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        Err(_) => now.to_string(),
    }
}

pub async fn open_surrealdb(
    endpoint: Option<&str>,
    namespace: &str,
) -> Result<surrealdb::SurrealSwarmStore> {
    let store = surrealdb::SurrealSwarmStore::connect(endpoint, namespace).await?;
    store.migrate().await?;
    Ok(store)
}

#[cfg(test)]
mod event_scope_tests {
    use super::{MemorySwarmStore, SwarmStore};
    use crate::types::{SwarmEvent, SwarmEventKind};

    #[tokio::test]
    async fn scoped_replay_filters_before_limit_and_keeps_global_cursor() {
        let store = MemorySwarmStore::default();
        for (id, swarm) in [
            ("a1", Some("alpha")),
            ("b1", Some("beta")),
            ("a2", Some("alpha")),
        ] {
            store
                .append_event(&SwarmEvent::new(
                    id,
                    swarm.map(str::to_owned),
                    None,
                    None,
                    SwarmEventKind::MessageSent,
                    serde_json::json!({}),
                    "2026-01-01T00:00:00Z",
                ))
                .await
                .unwrap();
        }

        let page = store.replay_events_for_swarm("alpha", 0, 2).await.unwrap();
        assert_eq!(
            page.iter().map(|event| event.seq).collect::<Vec<_>>(),
            vec![1, 3]
        );
        let resumed = store.replay_events_for_swarm("alpha", 1, 2).await.unwrap();
        assert_eq!(
            resumed.iter().map(|event| event.seq).collect::<Vec<_>>(),
            vec![3]
        );
    }
}
