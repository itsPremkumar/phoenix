//! The cross-session messaging plane.
//!
//! Two sessions that both run Phoenix can talk to each other. One discovers the other
//! with a listing call, and delivers a short note with a messaging call. Nothing here
//! decides *whether* a message may travel — that is the [`phoenix_trust::messaging`]
//! policy. This module is the durable record: which sessions are reachable, and what
//! has been said between them.
//!
//! A session appears in the registry only when it binds its inbox. The registry is
//! therefore a list of sessions that can be reached *now*, not a list of sessions that
//! once existed. A session that has not been seen for a while is stale, and a stale
//! session is a session a message would vanish into.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use rusqlite::params;
use std::sync::Arc;

use crate::store::Store;

/// The state of a message on the plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStatus {
    /// The message reached the receiving session's inbox.
    Delivered,
    /// The message is waiting for a human decision.
    Held,
    /// The message was dropped without being delivered.
    Refused,
    /// The message waited for a human and nobody decided, so it was dropped.
    Expired,
    /// The receiving session read the message.
    Read,
}

impl MessageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MessageStatus::Delivered => "delivered",
            MessageStatus::Held => "held",
            MessageStatus::Refused => "refused",
            MessageStatus::Expired => "expired",
            MessageStatus::Read => "read",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "delivered" => MessageStatus::Delivered,
            "held" => MessageStatus::Held,
            "refused" => MessageStatus::Refused,
            "expired" => MessageStatus::Expired,
            "read" => MessageStatus::Read,
            _ => return None,
        })
    }
}

/// A session this runtime can reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPeerRow {
    /// The peer's id.
    pub id: String,
    /// The thread id of the peer's session.
    pub session_id: String,
    /// The name peers address it by.
    pub name: String,
    /// The working directory the session runs in.
    pub working_directory: Option<String>,
    /// The machine the session runs on. The isolation boundary.
    pub machine_id: String,
    /// The permission mode the session runs under.
    pub mode: String,
    /// `idle`, `busy` or `exited`.
    pub status: String,
    /// Whether the session has bound its inbox and can therefore be reached.
    pub inbox_bound: bool,
    pub last_seen_at: String,
    pub created_at: String,
}

/// A message that travelled between two sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMessageRow {
    pub id: String,
    pub from_session_id: String,
    pub to_session_id: String,
    pub from_name: String,
    pub to_name: String,
    pub body: String,
    pub status: String,
    /// Why a held message is held, or why a message was refused.
    pub reason: Option<String>,
    /// The machine the sender is on.
    pub sender_machine: String,
    pub created_at: String,
    /// When a held message stops waiting for a human.
    pub expires_at: Option<String>,
    pub read_at: Option<String>,
}

/// The outcome of resolving a name to a peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerResolution {
    /// Exactly one session answers to the name.
    Found(Box<SessionPeerRow>),
    /// No session answers to the name.
    NotFound,
    /// More than one session answers to the name, so the name is ambiguous.
    Ambiguous(Vec<String>),
}

/// Durable storage for the cross-session peer registry and message plane.
///
/// Implementations must keep registration, address resolution, and message state in
/// one selected database. This contract lets the API and agent runtime use SurrealDB
/// without silently falling back to the SQLite `Store`.
#[async_trait]
pub trait CrossSessionRepository: Send + Sync {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn CrossSessionRepository>;
    async fn register_session_peer(&self, peer: &SessionPeerRow) -> Result<()>;
    async fn list_session_peers(&self, only_bound: bool) -> Result<Vec<SessionPeerRow>>;
    async fn resolve_session_peer(&self, name: &str) -> Result<PeerResolution>;
    async fn touch_session_peer(&self, name: &str, status: &str) -> Result<bool>;
    async fn unregister_session_peer(&self, name: &str) -> Result<bool>;
    async fn reap_stale_session_peers(&self, older_than: &str) -> Result<usize>;
    async fn insert_session_message(&self, message: &SessionMessageRow) -> Result<()>;
    async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> Result<Vec<SessionMessageRow>>;
    async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> Result<Vec<SessionMessageRow>>;
    async fn set_session_message_status(
        &self,
        id: &str,
        status: MessageStatus,
        reason: Option<&str>,
    ) -> Result<bool>;
    async fn mark_session_message_read(&self, id: &str) -> Result<bool>;
    async fn expire_held_session_messages(&self, now: &str) -> Result<usize>;
    async fn count_held_session_messages(&self, to_session_id: &str) -> Result<i64>;
}

impl Store {
    // ---- the peer registry -------------------------------------------------

    /// Register a session, or refresh the registration of one that is already known.
    ///
    /// The name is the address, and an address must not be ambiguous, so registering a
    /// name that is already taken replaces the registration rather than adding a second
    /// session under the same name.
    pub async fn register_session_peer(&self, peer: &SessionPeerRow) -> Result<()> {
        let pool = self.pool.clone();
        let peer = peer.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO session_peers(id, session_id, name, working_directory, machine_id,
                                             mode, status, inbox_bound, last_seen_at, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, datetime('now'), datetime('now'))
                     ON CONFLICT(name) DO UPDATE SET
                        session_id = excluded.session_id,
                        working_directory = excluded.working_directory,
                        machine_id = excluded.machine_id,
                        mode = excluded.mode,
                        status = excluded.status,
                        inbox_bound = excluded.inbox_bound,
                        last_seen_at = datetime('now')",
                    params![
                        peer.id,
                        peer.session_id,
                        peer.name,
                        peer.working_directory,
                        peer.machine_id,
                        peer.mode,
                        peer.status,
                        i64::from(peer.inbox_bound),
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the sessions this runtime can reach.
    pub async fn list_session_peers(&self, only_bound: bool) -> Result<Vec<SessionPeerRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, session_id, name, working_directory, machine_id, mode, status,
                                inbox_bound, last_seen_at, created_at
                         FROM session_peers
                         WHERE ?1 = 0 OR inbox_bound = 1
                         ORDER BY name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![i64::from(only_bound)], |row| {
                        Ok(SessionPeerRow {
                            id: row.get(0)?,
                            session_id: row.get(1)?,
                            name: row.get(2)?,
                            working_directory: row.get(3)?,
                            machine_id: row.get(4)?,
                            mode: row.get(5)?,
                            status: row.get(6)?,
                            inbox_bound: row.get::<_, i64>(7)? != 0,
                            last_seen_at: row.get(8)?,
                            created_at: row.get(9)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Resolve a name to the session it addresses.
    ///
    /// An exact name wins outright. A prefix is accepted when it addresses exactly one
    /// session, because an operator who typed three letters of a name meant one
    /// session. A prefix that addresses several sessions is ambiguous, and an ambiguous
    /// address is refused rather than guessed at.
    pub async fn resolve_session_peer(&self, name: &str) -> Result<PeerResolution> {
        let wanted = name.trim().to_string();
        if wanted.is_empty() {
            return Ok(PeerResolution::NotFound);
        }
        let peers = self.list_session_peers(false).await?;
        if let Some(peer) = peers.iter().find(|peer| peer.name == wanted) {
            return Ok(PeerResolution::Found(Box::new(peer.clone())));
        }
        let matching: Vec<&SessionPeerRow> = peers
            .iter()
            .filter(|peer| peer.name.starts_with(&wanted))
            .collect();
        match matching.as_slice() {
            [] => Ok(PeerResolution::NotFound),
            [peer] => Ok(PeerResolution::Found(Box::new((*peer).clone()))),
            _ => Ok(PeerResolution::Ambiguous(
                matching
                    .iter()
                    .map(|peer| peer.name.clone())
                    .collect::<Vec<_>>(),
            )),
        }
    }

    /// Record that a session is still alive, and what it is doing.
    pub async fn touch_session_peer(&self, name: &str, status: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        let status = status.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE session_peers SET status = ?2, last_seen_at = datetime('now')
                         WHERE name = ?1",
                        params![name, status],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove a session from the registry, so it can no longer be reached by name.
    pub async fn unregister_session_peer(&self, name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM session_peers WHERE name = ?1", params![name])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove the sessions that have not been seen for a while.
    ///
    /// A session that is gone but still registered is worse than a session that was
    /// never registered: a message sent to it is accepted and never read.
    pub async fn reap_stale_session_peers(&self, older_than: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let older_than = older_than.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let removed = conn
                    .execute(
                        "DELETE FROM session_peers WHERE last_seen_at < ?1",
                        params![older_than],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- the message plane -------------------------------------------------

    /// Record a message on the plane.
    pub async fn insert_session_message(&self, message: &SessionMessageRow) -> Result<()> {
        let pool = self.pool.clone();
        let message = message.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO session_messages(id, from_session_id, to_session_id, from_name,
                                                  to_name, body, status, reason, sender_machine,
                                                  created_at, expires_at, read_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, datetime('now'), ?10, ?11)",
                    params![
                        message.id,
                        message.from_session_id,
                        message.to_session_id,
                        message.from_name,
                        message.to_name,
                        message.body,
                        message.status,
                        message.reason,
                        message.sender_machine,
                        message.expires_at,
                        message.read_at,
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the messages addressed to a session, newest first.
    pub async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> Result<Vec<SessionMessageRow>> {
        let pool = self.pool.clone();
        let to_session_id = to_session_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, from_session_id, to_session_id, from_name, to_name, body,
                                status, reason, sender_machine, created_at, expires_at, read_at
                         FROM session_messages
                         WHERE to_session_id = ?1
                         ORDER BY created_at DESC
                         LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![to_session_id, limit as i64], |row| {
                        Ok(SessionMessageRow {
                            id: row.get(0)?,
                            from_session_id: row.get(1)?,
                            to_session_id: row.get(2)?,
                            from_name: row.get(3)?,
                            to_name: row.get(4)?,
                            body: row.get(5)?,
                            status: row.get(6)?,
                            reason: row.get(7)?,
                            sender_machine: row.get(8)?,
                            created_at: row.get(9)?,
                            expires_at: row.get(10)?,
                            read_at: row.get(11)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the delivered messages a session has not read yet.
    pub async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> Result<Vec<SessionMessageRow>> {
        let pool = self.pool.clone();
        let to_session_id = to_session_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, from_session_id, to_session_id, from_name, to_name, body,
                                status, reason, sender_machine, created_at, expires_at, read_at
                         FROM session_messages
                         WHERE to_session_id = ?1 AND status = 'delivered'
                         ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![to_session_id], |row| {
                        Ok(SessionMessageRow {
                            id: row.get(0)?,
                            from_session_id: row.get(1)?,
                            to_session_id: row.get(2)?,
                            from_name: row.get(3)?,
                            to_name: row.get(4)?,
                            body: row.get(5)?,
                            status: row.get(6)?,
                            reason: row.get(7)?,
                            sender_machine: row.get(8)?,
                            created_at: row.get(9)?,
                            expires_at: row.get(10)?,
                            read_at: row.get(11)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Move a message to a new state.
    pub async fn set_session_message_status(
        &self,
        id: &str,
        status: MessageStatus,
        reason: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let status = status.as_str().to_string();
        let reason = reason.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE session_messages SET status = ?2, reason = COALESCE(?3, reason)
                         WHERE id = ?1",
                        params![id, status, reason],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark a message as read by the receiving session.
    pub async fn mark_session_message_read(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE session_messages
                         SET status = 'read', read_at = datetime('now')
                         WHERE id = ?1 AND status = 'delivered'",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Drop the held messages whose deadline has passed.
    ///
    /// A held message nobody decided about is dropped rather than delivered late: the
    /// context it carried may no longer be true, and a message that arrives after the
    /// conversation moved on is worse than no message.
    pub async fn expire_held_session_messages(&self, now: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let now = now.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let expired = conn
                    .execute(
                        "UPDATE session_messages
                         SET status = 'expired',
                             reason = COALESCE(reason, 'the approval deadline passed')
                         WHERE status = 'held' AND expires_at IS NOT NULL AND expires_at <= ?1",
                        params![now],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(expired)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count the messages waiting for a human decision.
    pub async fn count_held_session_messages(&self, to_session_id: &str) -> Result<i64> {
        let pool = self.pool.clone();
        let to_session_id = to_session_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT COUNT(*) FROM session_messages
                     WHERE to_session_id = ?1 AND status = 'held'",
                    params![to_session_id],
                    |row| row.get(0),
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[async_trait]
impl CrossSessionRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn CrossSessionRepository> {
        Arc::new(self.clone())
    }

    async fn register_session_peer(&self, peer: &SessionPeerRow) -> Result<()> {
        Store::register_session_peer(self, peer).await
    }
    async fn list_session_peers(&self, only_bound: bool) -> Result<Vec<SessionPeerRow>> {
        Store::list_session_peers(self, only_bound).await
    }
    async fn resolve_session_peer(&self, name: &str) -> Result<PeerResolution> {
        Store::resolve_session_peer(self, name).await
    }
    async fn touch_session_peer(&self, name: &str, status: &str) -> Result<bool> {
        Store::touch_session_peer(self, name, status).await
    }
    async fn unregister_session_peer(&self, name: &str) -> Result<bool> {
        Store::unregister_session_peer(self, name).await
    }
    async fn reap_stale_session_peers(&self, older_than: &str) -> Result<usize> {
        Store::reap_stale_session_peers(self, older_than).await
    }
    async fn insert_session_message(&self, message: &SessionMessageRow) -> Result<()> {
        Store::insert_session_message(self, message).await
    }
    async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> Result<Vec<SessionMessageRow>> {
        Store::list_session_messages(self, to_session_id, limit).await
    }
    async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> Result<Vec<SessionMessageRow>> {
        Store::list_unread_session_messages(self, to_session_id).await
    }
    async fn set_session_message_status(
        &self,
        id: &str,
        status: MessageStatus,
        reason: Option<&str>,
    ) -> Result<bool> {
        Store::set_session_message_status(self, id, status, reason).await
    }
    async fn mark_session_message_read(&self, id: &str) -> Result<bool> {
        Store::mark_session_message_read(self, id).await
    }
    async fn expire_held_session_messages(&self, now: &str) -> Result<usize> {
        Store::expire_held_session_messages(self, now).await
    }
    async fn count_held_session_messages(&self, to_session_id: &str) -> Result<i64> {
        Store::count_held_session_messages(self, to_session_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use tempfile::TempDir;

    async fn store() -> (TempDir, Store) {
        let dir = TempDir::new().expect("a temp dir");
        let path = dir.path().join("phoenix.db");
        let store = Store::new(&path).expect("a store");
        (dir, store)
    }

    fn peer(name: &str, session_id: &str) -> SessionPeerRow {
        SessionPeerRow {
            id: format!("peer-{name}"),
            session_id: session_id.to_string(),
            name: name.to_string(),
            working_directory: None,
            machine_id: "machine-a".to_string(),
            mode: "default".to_string(),
            status: "idle".to_string(),
            inbox_bound: true,
            last_seen_at: String::new(),
            created_at: String::new(),
        }
    }

    #[tokio::test]
    async fn a_registered_session_is_reachable_by_its_exact_name() {
        let (_dir, store) = store().await;
        store
            .register_session_peer(&peer("backend", "thread-1"))
            .await
            .expect("the peer registers");
        let peers = store
            .list_session_peers(false)
            .await
            .expect("the peers list");
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].name, "backend");
        assert!(peers[0].inbox_bound);
    }

    #[tokio::test]
    async fn a_prefix_that_addresses_one_session_resolves_to_it() {
        let (_dir, store) = store().await;
        store
            .register_session_peer(&peer("backend", "thread-1"))
            .await
            .expect("the peer registers");
        let resolved = store
            .resolve_session_peer("back")
            .await
            .expect("a resolution");
        match resolved {
            PeerResolution::Found(peer) => assert_eq!(peer.name, "backend"),
            other => panic!("expected the peer, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_ambiguous_prefix_is_refused_rather_than_guessed() {
        let (_dir, store) = store().await;
        store
            .register_session_peer(&peer("backend", "thread-1"))
            .await
            .expect("the peer registers");
        store
            .register_session_peer(&peer("backend-worker", "thread-2"))
            .await
            .expect("the peer registers");
        let resolved = store
            .resolve_session_peer("back")
            .await
            .expect("a resolution");
        match resolved {
            PeerResolution::Ambiguous(names) => {
                assert_eq!(names.len(), 2);
                assert!(names.contains(&"backend".to_string()));
            }
            other => panic!("expected an ambiguity, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_unknown_name_is_not_found() {
        let (_dir, store) = store().await;
        let resolved = store
            .resolve_session_peer("nobody")
            .await
            .expect("a resolution");
        assert_eq!(resolved, PeerResolution::NotFound);
    }

    #[tokio::test]
    async fn registering_a_taken_name_replaces_the_registration() {
        let (_dir, store) = store().await;
        store
            .register_session_peer(&peer("backend", "thread-1"))
            .await
            .expect("the peer registers");
        let mut second = peer("backend", "thread-2");
        second.machine_id = "machine-b".to_string();
        store
            .register_session_peer(&second)
            .await
            .expect("the peer registers");
        let peers = store
            .list_session_peers(false)
            .await
            .expect("the peers list");
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].session_id, "thread-2");
        assert_eq!(peers[0].machine_id, "machine-b");
    }

    #[tokio::test]
    async fn a_delivered_message_lands_in_the_receiving_inbox() {
        let (_dir, store) = store().await;
        let message = SessionMessageRow {
            id: "message-1".to_string(),
            from_session_id: "thread-1".to_string(),
            to_session_id: "thread-2".to_string(),
            from_name: "frontend".to_string(),
            to_name: "backend".to_string(),
            body: "the schema migration is done".to_string(),
            status: MessageStatus::Delivered.as_str().to_string(),
            reason: None,
            sender_machine: "machine-a".to_string(),
            created_at: String::new(),
            expires_at: None,
            read_at: None,
        };
        store
            .insert_session_message(&message)
            .await
            .expect("the message is recorded");
        let unread = store
            .list_unread_session_messages("thread-2")
            .await
            .expect("the inbox");
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].body, "the schema migration is done");
    }

    #[tokio::test]
    async fn a_read_message_leaves_the_unread_inbox() {
        let (_dir, store) = store().await;
        let message = SessionMessageRow {
            id: "message-1".to_string(),
            from_session_id: "thread-1".to_string(),
            to_session_id: "thread-2".to_string(),
            from_name: "frontend".to_string(),
            to_name: "backend".to_string(),
            body: "hello".to_string(),
            status: MessageStatus::Delivered.as_str().to_string(),
            reason: None,
            sender_machine: "machine-a".to_string(),
            created_at: String::new(),
            expires_at: None,
            read_at: None,
        };
        store
            .insert_session_message(&message)
            .await
            .expect("the message is recorded");
        assert!(
            store
                .mark_session_message_read("message-1")
                .await
                .expect("the message is marked")
        );
        let unread = store
            .list_unread_session_messages("thread-2")
            .await
            .expect("the inbox");
        assert!(unread.is_empty());
    }

    #[tokio::test]
    async fn a_held_message_expires_when_its_deadline_passes() {
        let (_dir, store) = store().await;
        let message = SessionMessageRow {
            id: "message-1".to_string(),
            from_session_id: "thread-1".to_string(),
            to_session_id: "thread-2".to_string(),
            from_name: "frontend".to_string(),
            to_name: "backend".to_string(),
            body: "hello".to_string(),
            status: MessageStatus::Held.as_str().to_string(),
            reason: Some("held for approval".to_string()),
            sender_machine: "machine-a".to_string(),
            created_at: String::new(),
            expires_at: Some("2026-01-01T00:00:00Z".to_string()),
            read_at: None,
        };
        store
            .insert_session_message(&message)
            .await
            .expect("the message is recorded");
        let expired = store
            .expire_held_session_messages("2026-01-02T00:00:00Z")
            .await
            .expect("the messages expire");
        assert_eq!(expired, 1);
        let held = store
            .count_held_session_messages("thread-2")
            .await
            .expect("the count");
        assert_eq!(held, 0);
    }
}
