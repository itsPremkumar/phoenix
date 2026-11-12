//! Channel message repository over `brain_channel_message` — the durable
//! per-channel message trail `channel_search` queries.

use surrealdb::types::SurrealValue;
use chrono::Utc;
use crate::shim::db::store::{optional, value, BrainStore};
/// One channel message row.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct ChannelMessageRow {
    pub channel: String,
    pub chat_id: String,
    pub role: String,
    pub content: String,
    pub topic_id: Option<i64>,
    pub created_at: String,
}
/// Channel message trail over `brain_channel_message`.
pub struct ChannelMessageRepository {
    pool: BrainStore,
}
impl ChannelMessageRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }
    /// Record one channel message.
    pub async fn record(
        &self,
        channel: &str,
        chat_id: i64,
        role: &str,
        content: &str,
        topic_id: Option<i64>,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_channel_message CONTENT \
                 { channel: $channel, chat_id: $chat_id, role: $role, \
                 content: $content, topic_id: $topic_id, created_at: $now };",
            )
            .bind(("channel", value(channel.to_string())))
            .bind(("chat_id", value(chat_id.to_string())))
            .bind(("role", value(role.to_string())))
            .bind(("content", value(content.to_string())))
            .bind(("topic_id", optional(topic_id)))
            .bind(("now", value(Utc::now().to_rfc3339())))
            .await
            .map_err(|e| format!("channel message record failed: {e}"))?
            .check()
            .map_err(|e| format!("channel message record failed: {e}"))?;
        Ok(())
    }
    /// The newest messages of a chat, optionally filtered to a topic.
    pub async fn recent(
        &self,
        channel: &str,
        chat_id: i64,
        limit: usize,
        before: Option<&str>,
        topic_id: Option<i64>,
    ) -> Result<Vec<ChannelMessageRow>, String> {
        let mut conditions =
            vec!["channel = $channel".to_string(), "chat_id = $chat_id".to_string()];
        if topic_id.is_some() {
            conditions.push("topic_id = $topic".to_string());
        }
        if before.is_some() {
            conditions.push("created_at < $before".to_string());
        }
        let mut builder = self
            .pool
            .db()
            .query(&format!(
                "SELECT channel, chat_id, role, content, topic_id, created_at \
                 FROM brain_channel_message WHERE {} \
                 ORDER BY created_at DESC LIMIT $limit;",
                conditions.join(" AND ")
            ))
            .bind(("channel", value(channel.to_string())))
            .bind(("chat_id", value(chat_id.to_string())))
            .bind(("limit", value(limit as u32)));
        if let Some(topic) = topic_id {
            builder = builder.bind(("topic", value(topic)));
        }
        if let Some(before) = before {
            builder = builder.bind(("before", value(before.to_string())));
        }
        let mut response = builder
            .await
            .map_err(|e| format!("channel message query failed: {e}"))?
            .check()
            .map_err(|e| format!("channel message query failed: {e}"))?;
        let rows: Vec<ChannelMessageRow> = response
            .take(0)
            .map_err(|e| format!("channel message decode failed: {e}"))?;
        Ok(rows)
    }
    /// The newest messages of a chat matching a content substring.
    pub async fn search(
        &self,
        channel: &str,
        chat_id: i64,
        query: &str,
        limit: usize,
        topic_id: Option<i64>,
    ) -> Result<Vec<ChannelMessageRow>, String> {
        let mut conditions = vec![
            "channel = $channel".to_string(),
            "chat_id = $chat_id".to_string(),
            "string::lowercase(content) CONTAINS string::lowercase($query)".to_string(),
        ];
        if topic_id.is_some() {
            conditions.push("topic_id = $topic".to_string());
        }
        let mut builder = self
            .pool
            .db()
            .query(&format!(
                "SELECT channel, chat_id, role, content, topic_id, created_at \
                 FROM brain_channel_message WHERE {} \
                 ORDER BY created_at DESC LIMIT $limit;",
                conditions.join(" AND ")
            ))
            .bind(("channel", value(channel.to_string())))
            .bind(("chat_id", value(chat_id.to_string())))
            .bind(("query", value(query.to_string())))
            .bind(("limit", value(limit as u32)));
        if let Some(topic) = topic_id {
            builder = builder.bind(("topic", value(topic)));
        }
        let mut response = builder
            .await
            .map_err(|e| format!("channel message query failed: {e}"))?
            .check()
            .map_err(|e| format!("channel message query failed: {e}"))?;
        let rows: Vec<ChannelMessageRow> = response
            .take(0)
            .map_err(|e| format!("channel message decode failed: {e}"))?;
        Ok(rows)
    }
}
