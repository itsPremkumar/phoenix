//! SurrealDB persistence for cross-session presence and messaging.

use crate::{
    CrossSessionRepository, MessageStatus, PeerResolution, SessionInputReceipt, SessionMessageRow,
    SessionPeerRow,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
    owner_id: String,
}

impl SurrealCrossSessionRepository {
    pub fn new(core: SurrealCoreStore) -> Self {
        Self {
            core,
            owner_id: crate::LOCAL_OWNER_SCOPE.into(),
        }
    }

    fn id(&self, table: &str, logical: &str) -> RecordId {
        // The local operator's records keep their readable key; every other owner
        // gets a hashed one, so two owners cannot collide on the same logical name.
        let key = if self.owner_id == crate::LOCAL_OWNER_SCOPE {
            logical.to_string()
        } else {
            format!(
                "{:x}",
                Sha256::digest(format!("{table}\0{}\0{logical}", self.owner_id).as_bytes())
            )
        };
        RecordId::new(table, key)
    }

    fn err(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    async fn peers(
        &self,
        sql: &str,
        mut params: Vec<(&'static str, surrealdb::types::Value)>,
    ) -> Result<Vec<SessionPeerRow>> {
        params.push(("owner", value(self.owner_id.clone())));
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
        mut params: Vec<(&'static str, surrealdb::types::Value)>,
    ) -> Result<Vec<SessionMessageRow>> {
        params.push(("owner", value(self.owner_id.clone())));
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
    fn supports_transcript_receipts(&self) -> bool {
        true
    }

    async fn consume_session_message_into_history(
        &self,
        input_id: &str,
        message: &crate::MessageRow,
    ) -> Result<bool> {
        if message.role != "user"
            || message.name.as_deref() != Some("session_input")
            || message.parts.len() > 64 * 1024
            || message.run_id.is_none()
        {
            return Err(PhoenixError::Invalid(
                "inbox consumption requires a bounded canonical input transcript".into(),
            ));
        }
        let thread = message
            .thread_id
            .parse::<phoenix_core::ThreadId>()
            .map_err(|e| PhoenixError::Invalid(e.to_string()))?;
        let run = message
            .run_id
            .as_deref()
            .unwrap_or_default()
            .parse::<phoenix_core::RunId>()
            .map_err(|e| PhoenixError::Invalid(e.to_string()))?;
        let record = crate::MessageRecord {
            id: RecordId::new("message", message.id.as_str()),
            record_id: message.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread.to_string()),
            run_id: Some(RecordId::new("run", run.to_string())),
            role: message.role.clone(),
            parts: message.parts.clone(),
            name: message.name.clone(),
            tool_call_id: None,
            tool_calls: None,
            created_at: message
                .created_at
                .parse::<surrealdb::types::Datetime>()
                .map_err(|e| PhoenixError::Invalid(e.to_string()))?,
        };
        let key = self.id("session_message", input_id);
        let owner = self.owner_id.clone();
        let run_id = run.to_string();
        let thread_id = thread.to_string();
        let transcript_id = message.id.clone();
        self.core.engine().transaction(move |tx| Box::pin(async move {
            let mut response = tx.query("SELECT * FROM $id WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND to_session_id = $thread AND status = 'delivered' LIMIT 1;")
                .bind(("id", value(key.clone()))).bind(("owner", value(owner.clone()))).bind(("thread", value(thread_id.clone())))
                .await.map_err(|e| crate::SurrealError::Query(e.to_string()))?.check().map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            let pending: Vec<surrealdb::types::Value> = response.take(0).map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            if pending.is_empty() { return Ok(false); }
            let mut response = tx.query("SELECT * FROM $id WHERE owner_id = $owner AND thread_id = $thread LIMIT 1;")
                .bind(("id", value(RecordId::new("run", run_id.as_str())))).bind(("owner", value(owner.clone())))
                .bind(("thread", value(RecordId::new("thread", thread_id.as_str()))))
                .await.map_err(|e| crate::SurrealError::Query(e.to_string()))?.check().map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            let runs: Vec<surrealdb::types::Value> = response.take(0).map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            if runs.is_empty() { return Err(crate::SurrealError::Record("inbox receipt is not bound to this owner's run and thread".into())); }
            tx.query("CREATE $id CONTENT $message;")
                .bind(("id", value(record.id.clone()))).bind(("message", value(record)))
                .await.map_err(|e| crate::SurrealError::Query(e.to_string()))?.check().map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            tx.query("UPDATE $id SET status = 'read', read_at = $now, transcript_message_id = $message, transcript_run_id = $run;")
                .bind(("id", value(key))).bind(("now", value(chrono::Utc::now().to_rfc3339())))
                .bind(("message", value(transcript_id))).bind(("run", value(run_id)))
                .await.map_err(|e| crate::SurrealError::Query(e.to_string()))?.check().map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            tx.query("UPDATE $id SET updated_at = time::now() WHERE owner_id = $owner;")
                .bind(("id", value(RecordId::new("thread", thread_id)))).bind(("owner", value(owner)))
                .await.map_err(|e| crate::SurrealError::Query(e.to_string()))?.check().map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            Ok(true)
        })).await.map_err(Self::err)
    }

    async fn session_input_receipt(&self, input_id: &str) -> Result<Option<SessionInputReceipt>> {
        #[derive(Deserialize, SurrealValue)]
        struct Receipt {
            #[serde(default)]
            to_session_id: String,
            #[serde(default)]
            transcript_message_id: Option<String>,
            #[serde(default)]
            transcript_run_id: Option<String>,
            #[serde(default)]
            read_at: Option<String>,
        }
        let rows = self.core.engine().query_with::<Receipt>(
            "SELECT to_session_id, transcript_message_id, transcript_run_id, read_at FROM $id WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND status = 'read' LIMIT 1;",
            vec![("id", value(self.id("session_message", input_id))), ("owner", value(self.owner_id.clone()))]
        ).await.map_err(Self::err)?;
        let Some(receipt) = rows.into_iter().next() else {
            return Ok(None);
        };
        let (Some(message_id), Some(run_id), Some(taken_at)) = (
            receipt.transcript_message_id,
            receipt.transcript_run_id,
            receipt.read_at,
        ) else {
            return Ok(None);
        };
        Ok(Some(SessionInputReceipt {
            input_id: input_id.into(),
            message_id,
            thread_id: receipt.to_session_id,
            run_id,
            taken_at,
        }))
    }

    fn scoped_to(&self, owner_id: &str) -> Arc<dyn CrossSessionRepository> {
        Arc::new(Self {
            core: self.core.clone(),
            owner_id: owner_id.into(),
        })
    }

    async fn register_session_peer(&self, peer: &SessionPeerRow) -> Result<()> {
        #[derive(Deserialize, SurrealValue)]
        struct Owner {
            #[serde(default)]
            owner_id: Option<String>,
        }
        let peer = peer.clone();
        let key = self.id("session_peer", &peer.id);
        let owner = self.owner_id.clone();
        self.core.engine().transaction(move |tx| Box::pin(async move {
            let mut response = tx.query("SELECT owner_id FROM $id LIMIT 1;").bind(("id", value(key.clone())))
                .await.map_err(|e| crate::SurrealError::Query(e.to_string()))?.check().map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            let existing: Vec<Owner> = response.take(0).map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            if existing.first().is_some_and(|existing| existing.owner_id.as_deref().unwrap_or("local") != owner) {
                return Err(crate::SurrealError::Record("session peer id is owned by another principal".into()));
            }
            tx.query("UPSERT $key SET owner_id = $owner, record_id = $id, session_id = $session_key, name = $name, working_directory = $directory, machine_id = $machine, mode = $mode, status = $status, inbox_bound = $bound, last_seen_at = $now, created_at = created_at ?? $now;")
                .bind(("key", value(key))).bind(("owner", value(owner))).bind(("id", value(peer.id)))
                .bind(("session_key", value(peer.session_id))).bind(("name", value(peer.name)))
                .bind(("directory", crate::engine::optional(peer.working_directory))).bind(("machine", value(peer.machine_id)))
                .bind(("mode", value(peer.mode))).bind(("status", value(peer.status))).bind(("bound", value(peer.inbox_bound)))
                .bind(("now", value(chrono::Utc::now().to_rfc3339())))
                .await.map_err(|e| crate::SurrealError::Query(e.to_string()))?.check().map_err(|e| crate::SurrealError::Query(e.to_string()))?;
            Ok(())
        })).await.map_err(Self::err)
    }

    async fn list_session_peers(&self, only_bound: bool) -> Result<Vec<SessionPeerRow>> {
        let sql = if only_bound {
            "SELECT * FROM session_peer WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND inbox_bound = true ORDER BY name ASC;"
        } else {
            "SELECT * FROM session_peer WHERE owner_id = $owner OR (owner_id IS NONE AND $owner = 'local') ORDER BY name ASC;"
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
        let rows = self.core.engine().query_with::<PeerRecord>("UPDATE session_peer SET status = $status, last_seen_at = $now WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND name = $name RETURN AFTER;", vec![("owner", value(self.owner_id.clone())), ("name", value(name.to_string())), ("status", value(status.to_string())), ("now", value(chrono::Utc::now().to_rfc3339()))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn unregister_session_peer(&self, name: &str) -> Result<bool> {
        let rows = self
            .core
            .engine()
            .query_with::<PeerRecord>(
                "DELETE session_peer WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND name = $name RETURN BEFORE;",
                vec![("owner", value(self.owner_id.clone())), ("name", value(name.to_string()))],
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
                "DELETE session_peer WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND last_seen_at < $older RETURN BEFORE;",
                vec![("owner", value(self.owner_id.clone())), ("older", value(older_than.to_string()))],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.len())
    }
    async fn insert_session_message(&self, m: &SessionMessageRow) -> Result<()> {
        let id = m.id.clone();
        let rows = self.core.engine().query_with::<MessageRecord>("CREATE $key CONTENT { owner_id: $owner, record_id: $id, from_session_id: $from_session, to_session_id: $to_session, from_name: $from_name, to_name: $to_name, body: $body, status: $status, reason: $reason, sender_machine: $machine, created_at: $created, expires_at: $expires, read_at: $read } RETURN AFTER;", vec![("key", value(self.id("session_message", &id))), ("owner", value(self.owner_id.clone())), ("id", value(id)), ("from_session", value(m.from_session_id.clone())), ("to_session", value(m.to_session_id.clone())), ("from_name", value(m.from_name.clone())), ("to_name", value(m.to_name.clone())), ("body", value(m.body.clone())), ("status", value(m.status.clone())), ("reason", crate::engine::optional(m.reason.clone())), ("machine", value(m.sender_machine.clone())), ("created", value(chrono::Utc::now().to_rfc3339())), ("expires", crate::engine::optional(m.expires_at.clone())), ("read", crate::engine::optional(m.read_at.clone()))]).await.map_err(Self::err)?;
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
        self.messages("SELECT * FROM session_message WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND to_session_id = $session_key ORDER BY created_at DESC LIMIT $limit;", vec![("session_key", value(session.to_string())), ("limit", value(limit.clamp(1, 500) as i64))]).await
    }
    async fn list_unread_session_messages(&self, session: &str) -> Result<Vec<SessionMessageRow>> {
        self.messages("SELECT * FROM session_message WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND to_session_id = $session_key AND status = 'delivered' ORDER BY created_at ASC LIMIT 50;", vec![("session_key", value(session.to_string()))]).await
    }
    async fn set_session_message_status(
        &self,
        id: &str,
        status: MessageStatus,
        reason: Option<&str>,
    ) -> Result<bool> {
        let rows = self.core.engine().query_with::<MessageRecord>("UPDATE session_message SET status = $status, reason = IF $reason = NONE THEN reason ELSE $reason END WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND record_id = $id RETURN AFTER;", vec![("owner", value(self.owner_id.clone())), ("id", value(id.to_string())), ("status", value(status.as_str().to_string())), ("reason", crate::engine::optional(reason.map(str::to_string)))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn mark_session_message_read(&self, id: &str) -> Result<bool> {
        let rows = self.core.engine().query_with::<MessageRecord>("UPDATE session_message SET status = 'read', read_at = $now WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND record_id = $id AND status = 'delivered' RETURN AFTER;", vec![("owner", value(self.owner_id.clone())), ("id", value(id.to_string())), ("now", value(chrono::Utc::now().to_rfc3339()))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn expire_held_session_messages(&self, now: &str) -> Result<usize> {
        let rows = self.core.engine().query_with::<MessageRecord>("UPDATE session_message SET status = 'expired', reason = reason ?? 'the approval deadline passed' WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND status = 'held' AND expires_at != NONE AND expires_at <= $now RETURN AFTER;", vec![("owner", value(self.owner_id.clone())), ("now", value(now.to_string()))]).await.map_err(Self::err)?;
        Ok(rows.len())
    }
    async fn count_held_session_messages(&self, session: &str) -> Result<i64> {
        let rows = self.core.engine().query_with::<CountRecord>("SELECT count() AS count FROM session_message WHERE (owner_id = $owner OR (owner_id IS NONE AND $owner = 'local')) AND to_session_id = $session_key AND status = 'held' GROUP ALL;", vec![("owner", value(self.owner_id.clone())), ("session_key", value(session.to_string()))]).await.map_err(Self::err)?;
        Ok(rows.first().map(|r| r.count).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{MessageId, RunId, ThreadId};

    fn peer() -> SessionPeerRow {
        SessionPeerRow {
            id: "peer-worker".into(),
            session_id: "session-worker".into(),
            name: "worker".into(),
            working_directory: None,
            machine_id: "local".into(),
            mode: "default".into(),
            status: "idle".into(),
            inbox_bound: true,
            last_seen_at: String::new(),
            created_at: String::new(),
        }
    }

    fn input(thread: &str, body: &str) -> SessionMessageRow {
        SessionMessageRow {
            id: "input-one".into(),
            from_session_id: "source".into(),
            to_session_id: thread.into(),
            from_name: "source".into(),
            to_name: "worker".into(),
            body: body.into(),
            status: "delivered".into(),
            reason: None,
            sender_machine: "local".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: None,
            read_at: None,
        }
    }

    fn transcript(thread: ThreadId, run: RunId) -> crate::MessageRow {
        crate::MessageRow {
            id: MessageId::new().to_string(),
            thread_id: thread.to_string(),
            run_id: Some(run.to_string()),
            role: "user".into(),
            parts: serde_json::json!([{"type":"text","text":"quoted input"}]).to_string(),
            name: Some("session_input".into()),
            tool_calls: None,
            tool_call_id: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    async fn session(repositories: &crate::SurrealRepositories) -> (ThreadId, RunId) {
        let thread = ThreadId::new();
        let run = RunId::new();
        repositories
            .conversations
            .create_thread(thread, None, None)
            .await
            .unwrap();
        repositories
            .runs
            .create_run_with_parent(run, thread, "request", None)
            .await
            .unwrap();
        (thread, run)
    }

    #[tokio::test]
    async fn peer_and_inbox_names_are_isolated_between_owners() {
        let repositories = crate::SurrealRepositories::open_in_memory("alice")
            .await
            .unwrap();
        let alice = repositories.cross_session.clone();
        let bob = alice.scoped_to("bob");
        alice.register_session_peer(&peer()).await.unwrap();
        bob.register_session_peer(&peer()).await.unwrap();
        assert_eq!(alice.list_session_peers(false).await.unwrap().len(), 1);
        assert_eq!(bob.list_session_peers(false).await.unwrap().len(), 1);
        alice
            .insert_session_message(&input("same-session", "alice-only"))
            .await
            .unwrap();
        bob.insert_session_message(&input("same-session", "bob-only"))
            .await
            .unwrap();
        assert_eq!(
            alice
                .list_unread_session_messages("same-session")
                .await
                .unwrap()[0]
                .body,
            "alice-only"
        );
        assert_eq!(
            bob.list_unread_session_messages("same-session")
                .await
                .unwrap()[0]
                .body,
            "bob-only"
        );
        alice.unregister_session_peer("worker").await.unwrap();
        assert!(alice.list_session_peers(false).await.unwrap().is_empty());
        assert_eq!(bob.list_session_peers(false).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_transport_read_flag_is_not_a_transcript_receipt() {
        let repositories = crate::SurrealRepositories::open_in_memory(crate::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
        let inbox = repositories.cross_session;
        inbox
            .insert_session_message(&input("worker", "context"))
            .await
            .unwrap();
        assert!(inbox.mark_session_message_read("input-one").await.unwrap());
        assert!(inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn transcript_and_consumption_commit_once_as_one_transaction() {
        let repositories = crate::SurrealRepositories::open_in_memory(crate::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
        let (thread, run) = session(&repositories).await;
        let row = transcript(thread, run);
        let inbox = repositories.cross_session.clone();
        inbox
            .insert_session_message(&input(&thread.to_string(), "context"))
            .await
            .unwrap();
        assert!(inbox
            .consume_session_message_into_history("input-one", &row)
            .await
            .unwrap());
        let receipt = inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(receipt.message_id, row.id);
        assert_eq!(receipt.run_id, run.to_string());
        assert!(inbox
            .list_unread_session_messages(&thread.to_string())
            .await
            .unwrap()
            .is_empty());
        assert!(!inbox
            .consume_session_message_into_history("input-one", &transcript(thread, run))
            .await
            .unwrap());
        assert_eq!(
            repositories
                .conversations
                .list_messages(thread, 10)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_failed_transcript_insert_never_marks_an_input_taken() {
        let repositories = crate::SurrealRepositories::open_in_memory(crate::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
        let (thread, run) = session(&repositories).await;
        let row = transcript(thread, run);
        repositories
            .conversations
            .insert_message(&row)
            .await
            .unwrap();
        let inbox = repositories.cross_session.clone();
        inbox
            .insert_session_message(&input(&thread.to_string(), "context"))
            .await
            .unwrap();
        assert!(inbox
            .consume_session_message_into_history("input-one", &row)
            .await
            .is_err());
        assert_eq!(
            inbox
                .list_unread_session_messages(&thread.to_string())
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .is_none());
        assert!(inbox
            .consume_session_message_into_history("input-one", &transcript(thread, run))
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn foreign_run_or_invalid_transcript_cannot_consume_an_input() {
        let repositories = crate::SurrealRepositories::open_in_memory("alice")
            .await
            .unwrap();
        let (alice_thread, _) = session(&repositories).await;
        let bob_repositories = repositories.scoped_to("bob");
        let (_, bob_run) = session(&bob_repositories).await;
        let inbox = repositories.cross_session.clone();
        inbox
            .insert_session_message(&input(&alice_thread.to_string(), "context"))
            .await
            .unwrap();
        assert!(inbox
            .consume_session_message_into_history("input-one", &transcript(alice_thread, bob_run))
            .await
            .is_err());
        assert_eq!(
            inbox
                .list_unread_session_messages(&alice_thread.to_string())
                .await
                .unwrap()
                .len(),
            1
        );
        let (_, own_run) = session(&repositories).await;
        let mut malformed = transcript(alice_thread, own_run);
        malformed.name = None;
        assert!(inbox
            .consume_session_message_into_history("input-one", &malformed)
            .await
            .is_err());
        assert!(inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .is_none());
    }
}
