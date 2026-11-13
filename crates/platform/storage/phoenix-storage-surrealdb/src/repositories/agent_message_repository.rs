//! Workforce direct messages and swarm blackboard posts on SurrealDB.

use crate::{AgentMessageRepository, AgentMessageRow};
use async_trait::async_trait;
use phoenix_core::{AgentMessageId, AgentMessageKind, PhoenixError, Result};
use serde_json::Value as JsonValue;
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{engine::value, SurrealCoreStore};

#[derive(Debug, Clone, SurrealValue)]
struct MessageRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    swarm_id: Option<RecordId>,
    topic: Option<String>,
    from_bot: RecordId,
    to_bot: Option<RecordId>,
    kind: String,
    content: String,
    payload: String,
    correlation_id: Option<String>,
    group_id: Option<String>,
    reply_to: Option<String>,
    pinned: bool,
    status: String,
    read_at: Option<Datetime>,
    acked_at: Option<Datetime>,
    created_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct ExistsRecord {
    record_id: String,
}

#[derive(Clone)]
pub struct SurrealAgentMessageRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealAgentMessageRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, RecordIdKey::String(key.to_owned()))
    }
    fn key(id: &RecordId) -> String {
        match &id.key {
            RecordIdKey::String(value) => value.clone(),
            RecordIdKey::Uuid(value) => value.to_string(),
            RecordIdKey::Number(value) => value.to_string(),
            other => serde_json::to_string(other).unwrap_or_default(),
        }
    }
    fn row(record: MessageRecord) -> AgentMessageRow {
        AgentMessageRow {
            id: record.record_id,
            swarm_id: record.swarm_id.as_ref().map(Self::key),
            topic: record.topic,
            from_bot: Self::key(&record.from_bot),
            to_bot: record.to_bot.as_ref().map(Self::key),
            kind: record.kind,
            content: record.content,
            payload: record.payload,
            correlation_id: record.correlation_id,
            group_id: record.group_id,
            reply_to: record.reply_to,
            pinned: record.pinned,
            status: record.status,
            read_at: record.read_at.map(|value| value.to_string()),
            acked_at: record.acked_at.map(|value| value.to_string()),
            created_at: record.created_at.to_string(),
        }
    }
    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
}

#[async_trait]
impl AgentMessageRepository for SurrealAgentMessageRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AgentMessageRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }
    async fn send_agent_message(
        &self,
        swarm_id: Option<&str>,
        topic: Option<&str>,
        from_bot: &str,
        to_bot: Option<&str>,
        kind: Option<&str>,
        content: &str,
        payload: Option<&JsonValue>,
        correlation_id: Option<&str>,
    ) -> Result<AgentMessageRow> {
        if content.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "message content must not be empty".into(),
            ));
        }
        if content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "message content must be at most 65536 bytes".into(),
            ));
        }
        if topic.is_some() && swarm_id.is_none() {
            return Err(PhoenixError::Invalid("a topic requires a swarm_id".into()));
        }
        if to_bot.is_some() && topic.is_some() {
            return Err(PhoenixError::Invalid(
                "a direct message cannot carry a topic".into(),
            ));
        }
        if to_bot.is_none() && swarm_id.is_none() {
            return Err(PhoenixError::Invalid(
                "a message needs either a recipient or a swarm".into(),
            ));
        }
        if correlation_id.is_some_and(|value| value.len() > 128) {
            return Err(PhoenixError::Invalid(
                "correlation_id must be at most 128 bytes".into(),
            ));
        }
        let kind = match kind {
            Some(kind) => AgentMessageKind::parse(kind)
                .ok_or_else(|| PhoenixError::Invalid(format!("unknown message kind `{kind}`")))?,
            None if to_bot.is_none() => AgentMessageKind::blackboard_default(),
            None => AgentMessageKind::Note,
        };
        let payload = payload
            .map(|value| serde_json::to_string(value).unwrap_or_default())
            .unwrap_or_else(|| "{}".into());
        if payload.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "payload must be at most 65536 bytes".into(),
            ));
        }
        let id = AgentMessageId::new().to_string();
        let mut params = vec![
            ("id", value(Self::id("agent_message", &id))),
            ("record_id", value(id.clone())),
            ("owner", value(self.owner_id.clone())),
            ("from", value(Self::id("bot", from_bot))),
            ("to", value(to_bot.map(|id| Self::id("bot", id)))),
            ("swarm", value(swarm_id.map(|id| Self::id("swarm", id)))),
            ("topic", value(topic.map(str::to_owned))),
            ("kind", value(kind.as_str().to_owned())),
            ("content", value(content.to_owned())),
            ("payload", value(payload)),
            ("correlation", value(correlation_id.map(str::to_owned))),
        ];
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $sender = SELECT * FROM bot WHERE id = $from AND owner_id = $owner AND state != 'archived'; IF array::len($sender) = 0 { THROW 'sender bot unavailable'; }; IF $to != NONE { LET $recipient = SELECT * FROM bot WHERE id = $to AND owner_id = $owner AND state IN ['active', 'sleeping']; IF array::len($recipient) = 0 { THROW 'recipient bot unavailable'; }; }; IF $swarm != NONE { LET $sw = SELECT * FROM swarm WHERE id = $swarm AND owner_id = $owner; IF array::len($sw) = 0 { THROW 'swarm not found'; }; LET $member = SELECT * FROM swarm_member WHERE in = $swarm AND out = $from AND in.owner_id = $owner; IF array::len($member) = 0 { THROW 'sender is not a swarm member'; }; }; CREATE $id CONTENT { record_id: $record_id, owner_id: $owner, from_bot: $from, to_bot: $to, swarm_id: $swarm, topic: $topic, kind: $kind, content: $content, payload: $payload, correlation_id: $correlation, group_id: NONE, reply_to: NONE, pinned: false, status: 'unread', read_at: NONE, acked_at: NONE, created_at: time::now() } RETURN AFTER; COMMIT TRANSACTION;",
            params.drain(..).collect(),
        ).await.map_err(Self::storage_error)?;
        let inserted: Vec<MessageRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM agent_message WHERE id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(Self::id("agent_message", &id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        inserted
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("message insert returned no row".into()))
    }

    async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>> {
        let rows: Vec<MessageRecord> = self.core.engine().query_with(
            "SELECT * FROM agent_message WHERE owner_id = $owner AND ($swarm = NONE OR swarm_id = $swarm) AND ($to = NONE OR to_bot = $to) ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("swarm", value(swarm_id.map(|id| Self::id("swarm", id)))), ("to", value(to_bot.map(|id| Self::id("bot", id)))), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>> {
        let bot = Self::id("bot", bot_id);
        let exists: Vec<ExistsRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT record_id FROM bot WHERE id = $bot AND owner_id = $owner LIMIT 1;",
                vec![
                    ("bot", value(bot.clone())),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        if exists.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot_id.to_owned(),
            });
        }
        let rows: Vec<MessageRecord> = self.core.engine().query_with(
            "SELECT * FROM agent_message WHERE owner_id = $owner AND from_bot != $bot AND (to_bot = $bot OR (to_bot = NONE AND swarm_id IN (SELECT VALUE in FROM swarm_member WHERE out = $bot AND in.owner_id = $owner))) AND ($unread = false OR status = 'unread') ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("bot", value(bot)), ("unread", value(unread_only)), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> Result<AgentMessageRow> {
        self.update_status(message_id, bot_id, false).await
    }
    async fn ack_agent_message(&self, message_id: &str, bot_id: &str) -> Result<AgentMessageRow> {
        self.update_status(message_id, bot_id, true).await
    }

    async fn insert_owner_message(&self, message: &AgentMessageRow) -> Result<AgentMessageRow> {
        if message.content.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "message content must not be empty".into(),
            ));
        }
        if message.content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "message content must be at most 65536 bytes".into(),
            ));
        }
        let created_at = message
            .created_at
            .parse::<Datetime>()
            .unwrap_or_else(|_| Datetime::now());
        let read_at = message
            .read_at
            .as_deref()
            .and_then(|raw| raw.parse::<Datetime>().ok());
        let acked_at = message
            .acked_at
            .as_deref()
            .and_then(|raw| raw.parse::<Datetime>().ok());
        let status = if message.status.trim().is_empty() {
            "unread".to_string()
        } else {
            message.status.clone()
        };
        let rows: Vec<MessageRecord> = self
            .core
            .engine()
            .query_with(
                "UPSERT $id CONTENT { record_id: $record_id, owner_id: $owner, swarm_id: $swarm, group_id: $group, topic: $topic, from_bot: $from, to_bot: $to, kind: $kind, content: $content, payload: $payload, correlation_id: $correlation, status: $status, read_at: $read_at, acked_at: $acked_at, pinned: $pinned, reply_to: $reply_to, created_at: $created } RETURN AFTER;",
                vec![
                    ("id", value(Self::id("agent_message", &message.id))),
                    ("record_id", value(message.id.clone())),
                    ("owner", value(self.owner_id.clone())),
                    (
                        "swarm",
                        value(message.swarm_id.as_deref().map(|id| Self::id("swarm", id))),
                    ),
                    ("group", value(message.group_id.clone())),
                    ("topic", value(message.topic.clone())),
                    ("from", value(Self::id("bot", &message.from_bot))),
                    (
                        "to",
                        value(message.to_bot.as_deref().map(|id| Self::id("bot", id))),
                    ),
                    ("kind", value(message.kind.clone())),
                    ("content", value(message.content.clone())),
                    ("payload", value(message.payload.clone())),
                    ("correlation", value(message.correlation_id.clone())),
                    ("status", value(status)),
                    ("read_at", value(read_at)),
                    ("acked_at", value(acked_at)),
                    ("pinned", value(message.pinned)),
                    ("reply_to", value(message.reply_to.clone())),
                    ("created", value(created_at)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        rows.into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("message insert returned no row".into()))
    }

    async fn list_owner_messages(
        &self,
        group_id: Option<&str>,
        participant: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>> {
        let limit = limit.clamp(1, 5_000) as i64;
        let engine = self.core.engine();
        let rows: Vec<MessageRecord> = if let Some(group) = group_id {
            engine
                .query_with(
                    "SELECT * FROM agent_message WHERE owner_id = $owner AND group_id = $group ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
                    vec![
                        ("owner", value(self.owner_id.clone())),
                        ("group", value(group.to_owned())),
                        ("limit", value(limit)),
                    ],
                )
                .await
        } else if let Some(bot) = participant {
            engine
                .query_with(
                    "SELECT * FROM agent_message WHERE owner_id = $owner AND group_id = NONE AND (from_bot = $bot OR to_bot = $bot) ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
                    vec![
                        ("owner", value(self.owner_id.clone())),
                        ("bot", value(Self::id("bot", bot))),
                        ("limit", value(limit)),
                    ],
                )
                .await
        } else {
            engine
                .query_with(
                    "SELECT * FROM agent_message WHERE owner_id = $owner ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                    vec![
                        ("owner", value(self.owner_id.clone())),
                        ("limit", value(limit)),
                    ],
                )
                .await
        }
        .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn get_owner_message(&self, message_id: &str) -> Result<Option<AgentMessageRow>> {
        let rows: Vec<MessageRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM agent_message WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(message_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn replace_owner_message(&self, message: &AgentMessageRow) -> Result<bool> {
        let rows: Vec<MessageRecord> = self
            .core
            .engine()
            .query_with(
                "UPDATE $id SET content = $content, payload = $payload, status = $status, pinned = $pinned, reply_to = $reply_to, group_id = $group WHERE owner_id = $owner RETURN AFTER;",
                vec![
                    ("id", value(Self::id("agent_message", &message.id))),
                    ("owner", value(self.owner_id.clone())),
                    ("content", value(message.content.clone())),
                    ("payload", value(message.payload.clone())),
                    ("status", value(if message.status.trim().is_empty() {
                        "unread".to_string()
                    } else {
                        message.status.clone()
                    })),
                    ("pinned", value(message.pinned)),
                    ("reply_to", value(message.reply_to.clone())),
                    ("group", value(message.group_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn delete_owner_message(&self, message_id: &str) -> Result<bool> {
        let rows: Vec<MessageRecord> = self
            .core
            .engine()
            .query_with(
                "DELETE $id WHERE owner_id = $owner RETURN BEFORE;",
                vec![
                    ("id", value(Self::id("agent_message", message_id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }
}

impl SurrealAgentMessageRepository {
    async fn update_status(
        &self,
        message_id: &str,
        bot_id: &str,
        ack: bool,
    ) -> Result<AgentMessageRow> {
        let mutation = if ack {
            "UPDATE $id SET status = 'acked', read_at = read_at ?? time::now(), acked_at = acked_at ?? time::now() WHERE owner_id = $owner AND (to_bot = $bot OR (to_bot = NONE AND swarm_id IN (SELECT VALUE in FROM swarm_member WHERE out = $bot AND in.owner_id = $owner))) RETURN AFTER;"
        } else {
            "UPDATE $id SET status = IF status = 'unread' { 'read' } ELSE { status }, read_at = read_at ?? time::now() WHERE owner_id = $owner AND (to_bot = $bot OR (to_bot = NONE AND swarm_id IN (SELECT VALUE in FROM swarm_member WHERE out = $bot AND in.owner_id = $owner))) RETURN AFTER;"
        };
        let rows: Vec<MessageRecord> = self
            .core
            .engine()
            .query_with(
                mutation,
                vec![
                    ("id", value(Self::id("agent_message", message_id))),
                    ("bot", value(Self::id("bot", bot_id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        if let Some(row) = rows.into_iter().next() {
            return Ok(Self::row(row));
        }
        Err(PhoenixError::NotFound {
            entity: "agent message",
            id: message_id.to_owned(),
        })
    }
}
