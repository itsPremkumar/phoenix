//! SurrealDB persistence for cross-session presence and messaging.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{
    CrossSessionRepository, MessageStatus, PeerResolution, SessionMessageRow, SessionPeerRow,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

use crate::{engine::value, SurrealCoreStore};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct PeerRecord {
    id: RecordId,
    record_id: String,
    session_id: String,
    name: String,
    working_directory: Option<String>,
    machine_id: String,
    mode: String,
    status: String,
    inbox_bound: bool,
    last_seen_at: String,
    created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct MessageRecord {
    id: RecordId,
    record_id: String,
    from_session_id: String,
    to_session_id: String,
    from_name: String,
    to_name: String,
    body: String,
    status: String,
    reason: Option<String>,
    sender_machine: String,
    created_at: String,
    expires_at: Option<String>,
    read_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CountRecord {
    count: i64,
}

#[derive(Clone)]
pub struct SurrealCrossSessionRepository {
    core: SurrealCoreStore,
}

impl SurrealCrossSessionRepository {
    pub fn new(core: SurrealCoreStore) -> Self {
        Self { core }
    }

    fn err(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    async fn peers(
        &self,
        sql: &str,
        params: Vec<(&'static str, surrealdb::types::Value)>,
    ) -> Result<Vec<SessionPeerRow>> {
        self.core
            .engine()
            .query_with::<PeerRecord>(sql, params)
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(|r| SessionPeerRow {
                        id: r.record_id,
                        session_id: r.session_id,
                        name: r.name,
                        working_directory: r.working_directory,
                        machine_id: r.machine_id,
                        mode: r.mode,
                        status: r.status,
                        inbox_bound: r.inbox_bound,
                        last_seen_at: r.last_seen_at,
                        created_at: r.created_at,
                    })
                    .collect()
            })
            .map_err(Self::err)
    }

    async fn messages(
        &self,
        sql: &str,
        params: Vec<(&'static str, surrealdb::types::Value)>,
    ) -> Result<Vec<SessionMessageRow>> {
        self.core
            .engine()
            .query_with::<MessageRecord>(sql, params)
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(|r| SessionMessageRow {
                        id: r.record_id,
                        from_session_id: r.from_session_id,
                        to_session_id: r.to_session_id,
                        from_name: r.from_name,
                        to_name: r.to_name,
                        body: r.body,
                        status: r.status,
                        reason: r.reason,
                        sender_machine: r.sender_machine,
                        created_at: r.created_at,
                        expires_at: r.expires_at,
                        read_at: r.read_at,
                    })
                    .collect()
            })
            .map_err(Self::err)
    }
}

#[async_trait]
impl CrossSessionRepository for SurrealCrossSessionRepository {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn CrossSessionRepository> {
        Arc::new(self.clone())
    }

    async fn register_session_peer(&self, peer: &SessionPeerRow) -> Result<()> {
        let id = peer.id.clone();
        let now = chrono::Utc::now().to_rfc3339();
        let rows = self.core.engine().query_with::<PeerRecord>(
            "UPSERT type::record('session_peer', $id) SET record_id = $id, session_id = $session_key, name = $name, working_directory = $directory, machine_id = $machine, mode = $mode, status = $status, inbox_bound = $bound, last_seen_at = $now, created_at = created_at ?? $now RETURN AFTER;",
            vec![("id", value(id)), ("session_key", value(peer.session_id.clone())), ("name", value(peer.name.clone())), ("directory", crate::engine::optional(peer.working_directory.clone())), ("machine", value(peer.machine_id.clone())), ("mode", value(peer.mode.clone())), ("status", value(peer.status.clone())), ("bound", value(peer.inbox_bound)), ("now", value(now))],
        ).await.map_err(Self::err)?;
        if rows.is_empty() {
            return Err(PhoenixError::Storage(
                "SurrealDB did not persist the session peer".into(),
            ));
        }
        Ok(())
    }

    async fn list_session_peers(&self, only_bound: bool) -> Result<Vec<SessionPeerRow>> {
        let sql = if only_bound {
            "SELECT * FROM session_peer WHERE inbox_bound = true ORDER BY name ASC;"
        } else {
            "SELECT * FROM session_peer ORDER BY name ASC;"
        };
        self.peers(sql, vec![]).await
    }

    async fn resolve_session_peer(&self, name: &str) -> Result<PeerResolution> {
        let wanted = name.trim();
        if wanted.is_empty() {
            return Ok(PeerResolution::NotFound);
        }
        let peers = self.list_session_peers(false).await?;
        if let Some(peer) = peers.iter().find(|p| p.name == wanted) {
            return Ok(PeerResolution::Found(Box::new(peer.clone())));
        }
        let matching = peers
            .iter()
            .filter(|p| p.name.starts_with(wanted))
            .map(|p| p.name.clone())
            .collect::<Vec<_>>();
        Ok(match matching.as_slice() {
            [] => PeerResolution::NotFound,
            [only] => PeerResolution::Found(Box::new(
                peers
                    .into_iter()
                    .find(|p| &p.name == only)
                    .expect("matched peer"),
            )),
            _ => PeerResolution::Ambiguous(matching),
        })
    }

    async fn touch_session_peer(&self, name: &str, status: &str) -> Result<bool> {
        let rows = self.core.engine().query_with::<PeerRecord>("UPDATE session_peer SET status = $status, last_seen_at = $now WHERE name = $name RETURN AFTER;", vec![("name", value(name.to_string())), ("status", value(status.to_string())), ("now", value(chrono::Utc::now().to_rfc3339()))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn unregister_session_peer(&self, name: &str) -> Result<bool> {
        let rows = self
            .core
            .engine()
            .query_with::<PeerRecord>(
                "DELETE session_peer WHERE name = $name RETURN BEFORE;",
                vec![("name", value(name.to_string()))],
            )
            .await
            .map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn reap_stale_session_peers(&self, older_than: &str) -> Result<usize> {
        let rows = self
            .core
            .engine()
            .query_with::<PeerRecord>(
                "DELETE session_peer WHERE last_seen_at < $older RETURN BEFORE;",
                vec![("older", value(older_than.to_string()))],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.len())
    }
    async fn insert_session_message(&self, m: &SessionMessageRow) -> Result<()> {
        let id = m.id.clone();
        let rows = self.core.engine().query_with::<MessageRecord>("CREATE type::record('session_message', $id) CONTENT { record_id: $id, from_session_id: $from_session, to_session_id: $to_session, from_name: $from_name, to_name: $to_name, body: $body, status: $status, reason: $reason, sender_machine: $machine, created_at: $created, expires_at: $expires, read_at: $read } RETURN AFTER;", vec![("id", value(id)), ("from_session", value(m.from_session_id.clone())), ("to_session", value(m.to_session_id.clone())), ("from_name", value(m.from_name.clone())), ("to_name", value(m.to_name.clone())), ("body", value(m.body.clone())), ("status", value(m.status.clone())), ("reason", crate::engine::optional(m.reason.clone())), ("machine", value(m.sender_machine.clone())), ("created", value(chrono::Utc::now().to_rfc3339())), ("expires", crate::engine::optional(m.expires_at.clone())), ("read", crate::engine::optional(m.read_at.clone()))]).await.map_err(Self::err)?;
        if rows.is_empty() {
            return Err(PhoenixError::Storage(
                "SurrealDB did not persist the session message".into(),
            ));
        }
        Ok(())
    }
    async fn list_session_messages(
        &self,
        session: &str,
        limit: usize,
    ) -> Result<Vec<SessionMessageRow>> {
        self.messages("SELECT * FROM session_message WHERE to_session_id = $session_key ORDER BY created_at DESC LIMIT $limit;", vec![("session_key", value(session.to_string())), ("limit", value(limit.min(500) as i64))]).await
    }
    async fn list_unread_session_messages(&self, session: &str) -> Result<Vec<SessionMessageRow>> {
        self.messages("SELECT * FROM session_message WHERE to_session_id = $session_key AND status = 'delivered' ORDER BY created_at ASC;", vec![("session_key", value(session.to_string()))]).await
    }
    async fn set_session_message_status(
        &self,
        id: &str,
        status: MessageStatus,
        reason: Option<&str>,
    ) -> Result<bool> {
        let rows = self.core.engine().query_with::<MessageRecord>("UPDATE session_message SET status = $status, reason = IF $reason = NONE THEN reason ELSE $reason END WHERE record_id = $id RETURN AFTER;", vec![("id", value(id.to_string())), ("status", value(status.as_str().to_string())), ("reason", crate::engine::optional(reason.map(str::to_string)))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn mark_session_message_read(&self, id: &str) -> Result<bool> {
        let rows = self.core.engine().query_with::<MessageRecord>("UPDATE session_message SET status = 'read', read_at = $now WHERE record_id = $id AND status = 'delivered' RETURN AFTER;", vec![("id", value(id.to_string())), ("now", value(chrono::Utc::now().to_rfc3339()))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn expire_held_session_messages(&self, now: &str) -> Result<usize> {
        let rows = self.core.engine().query_with::<MessageRecord>("UPDATE session_message SET status = 'expired', reason = reason ?? 'the approval deadline passed' WHERE status = 'held' AND expires_at != NONE AND expires_at <= $now RETURN AFTER;", vec![("now", value(now.to_string()))]).await.map_err(Self::err)?;
        Ok(rows.len())
    }
    async fn count_held_session_messages(&self, session: &str) -> Result<i64> {
        let rows = self.core.engine().query_with::<CountRecord>("SELECT count() AS count FROM session_message WHERE to_session_id = $session_key AND status = 'held' GROUP ALL;", vec![("session_key", value(session.to_string()))]).await.map_err(Self::err)?;
        Ok(rows.first().map(|r| r.count).unwrap_or(0))
    }
}
