//! Worker session lifecycle: registration, heartbeats, reconnect, staleness sweep, and
//! operator-initiated draining.
//!
//! A session is the liveness counterpart to a [`Credential`]. Where a credential proves
//! *who* a worker is for a bounded window, a session tracks *that it is still alive* and
//! carries the [`FencingToken`] the worker must stamp on every write. Reconnecting mints a
//! fresh, higher fence so any late write from the previous connection is rejected.

use std::sync::Arc;

use uuid::Uuid;

use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

use super::add_secs_rfc3339;

impl IdentityService {
    /// Register a new worker session for `swarm_id`.
    ///
    /// Enforces `config.worker_capacity`: if the swarm already has that many active
    /// sessions, returns [`SwarmError::PolicyDenied`]. The session starts in `Registered`
    /// with fence `FencingToken(0)` and a freshly minted `reconnect_token`. Persisted and
    /// announced with a `WorkerRegistered` event.
    pub async fn register_session(
        &self,
        owner_id: &str,
        worker_id: &str,
        swarm_id: &str,
        credential_id: &str,
        now: &str,
    ) -> Result<WorkerSession> {
        let active = self.store.active_sessions(swarm_id).await?;
        if active.len() >= self.config.worker_capacity {
            return Err(SwarmError::PolicyDenied(format!(
                "swarm {swarm_id} at worker capacity {}",
                self.config.worker_capacity
            )));
        }

        let session = WorkerSession {
            session_id: format!("sess:{}", Uuid::new_v4()),
            worker_id: worker_id.to_string(),
            owner_id: owner_id.to_string(),
            swarm_id: swarm_id.to_string(),
            credential_id: credential_id.to_string(),
            fence: FencingToken(0),
            status: SessionStatus::Registered,
            registered_at: now.to_string(),
            last_heartbeat: now.to_string(),
            label: None,
            reconnect_token: Some(format!("rct:{}", Uuid::new_v4())),
        };

        self.store.put_session(&session).await?;
        self.store
            .append_event(&SwarmEvent::new(
                &session.session_id,
                Some(swarm_id.to_string()),
                None,
                Some(worker_id.to_string()),
                SwarmEventKind::WorkerRegistered,
                serde_json::json!({ "session_id": session.session_id, "credential_id": credential_id }),
                now,
            ))
            .await?;
        Ok(session)
    }

    /// Record a heartbeat for `session_id`, advancing `last_heartbeat` and marking the
    /// session `Active` (or `Idle` if it has been quiet beyond three heartbeat intervals).
    /// Persisted with a `Heartbeat` event.
    pub async fn heartbeat(&self, session_id: &str, now: &str) -> Result<WorkerSession> {
        let mut session = self
            .store
            .get_session(session_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(session_id.to_string()))?;

        let idle_threshold = add_secs_rfc3339(
            &session.last_heartbeat,
            self.config.session_heartbeat_secs.saturating_mul(3),
        );
        session.last_heartbeat = now.to_string();
        session.status = if now >= idle_threshold.as_str() {
            SessionStatus::Idle
        } else {
            SessionStatus::Active
        };

        self.store.put_session(&session).await?;
        self.store
            .append_event(&SwarmEvent::new(
                &format!("evt:hb:{}:{}", session_id, now),
                Some(session.swarm_id.clone()),
                None,
                Some(session.worker_id.clone()),
                SwarmEventKind::Heartbeat,
                serde_json::json!({ "session_id": session_id }),
                now,
            ))
            .await?;
        Ok(session)
    }

    /// Reconnect a worker using a previously issued `reconnect_token`.
    ///
    /// The old session is revoked (status `Revoked`) and a *new* session is created for the
    /// same worker with its fence bumped by one. Any write the old connection still tries
    /// to make will carry the now-stale, lower fence and be rejected. Returns the new
    /// session.
    pub async fn reconnect(&self, reconnect_token: &str, now: &str) -> Result<WorkerSession> {
        let old = self
            .store
            .session_by_reconnect_token(reconnect_token)
            .await?
            .ok_or_else(|| SwarmError::Unauthenticated("invalid reconnect token".into()))?;

        let mut revoked = old.clone();
        revoked.status = SessionStatus::Revoked;
        self.store.put_session(&revoked).await?;

        let new_fence = old.fence.next();
        let new_session = WorkerSession {
            session_id: format!("sess:{}", Uuid::new_v4()),
            worker_id: old.worker_id.clone(),
            owner_id: old.owner_id.clone(),
            swarm_id: old.swarm_id.clone(),
            credential_id: old.credential_id.clone(),
            fence: new_fence,
            status: SessionStatus::Active,
            registered_at: old.registered_at.clone(),
            last_heartbeat: now.to_string(),
            label: old.label.clone(),
            reconnect_token: Some(format!("rct:{}", Uuid::new_v4())),
        };
        self.store.put_session(&new_session).await?;
        Ok(new_session)
    }

    /// Sweep `swarm_id` for sessions whose last heartbeat is older than
    /// `config.session_timeout_secs` and mark them `Disconnected`. Emits a
    /// `WorkerDisconnected` event per transition. Returns the affected sessions.
    pub async fn disconnect_stale(&self, swarm_id: &str, now: &str) -> Result<Vec<WorkerSession>> {
        let mut changed = Vec::new();
        let sessions = self.store.active_sessions(swarm_id).await?;
        for mut s in sessions {
            let timeout = add_secs_rfc3339(&s.last_heartbeat, self.config.session_timeout_secs);
            if now >= timeout.as_str() {
                s.status = SessionStatus::Disconnected;
                self.store.put_session(&s).await?;
                self.store
                    .append_event(&SwarmEvent::new(
                        &format!("evt:disc:{}", s.session_id),
                        Some(swarm_id.to_string()),
                        None,
                        Some(s.worker_id.clone()),
                        SwarmEventKind::WorkerDisconnected,
                        serde_json::json!({ "session_id": s.session_id }),
                        now,
                    ))
                    .await?;
                changed.push(s);
            }
        }
        Ok(changed)
    }

    /// Operator control: set a session to `Draining` so it receives no new leases. Audited
    /// via a `RecoveryAction` event carrying `reason`.
    pub async fn drain_session(
        &self,
        session_id: &str,
        reason: Option<&str>,
        now: &str,
    ) -> Result<WorkerSession> {
        let mut session = self
            .store
            .get_session(session_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(session_id.to_string()))?;
        session.status = SessionStatus::Draining;
        self.store.put_session(&session).await?;
        self.store
            .append_event(&SwarmEvent::new(
                &format!("evt:drain:{}", session_id),
                Some(session.swarm_id.clone()),
                None,
                Some(session.worker_id.clone()),
                SwarmEventKind::RecoveryAction,
                serde_json::json!({ "action": "drain_session", "reason": reason }),
                now,
            ))
            .await?;
        Ok(session)
    }
}
