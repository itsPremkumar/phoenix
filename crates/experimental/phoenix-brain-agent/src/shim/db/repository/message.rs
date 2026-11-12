//! Message repository over `brain_message`.

use surrealdb::types::SurrealValue;
use uuid::Uuid;

use crate::shim::db::models::Message;
use crate::shim::db::repository::{encode_time, parse_time};
use crate::shim::db::store::{optional, value, BrainStore};

/// The engine row for one transcript message (string timestamps).
#[derive(SurrealValue)]
struct MessageRow {
    record_id: String,
    session_id: String,
    role: String,
    content: String,
    sequence: i64,
    token_count: Option<i64>,
    cost: Option<f64>,
    input_tokens: Option<i64>,
    cache_creation_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    thinking: Option<String>,
    duration_secs: Option<f64>,
    created_at: String,
}

impl MessageRow {
    fn into_model(self) -> Message {
        Message {
            id: Uuid::parse_str(&self.record_id).unwrap_or_else(|_| Uuid::new_v4()),
            session_id: Uuid::parse_str(&self.session_id).unwrap_or_else(|_| Uuid::new_v4()),
            role: self.role,
            content: self.content,
            sequence: self.sequence,
            created_at: parse_time(&self.created_at),
            token_count: self.token_count,
            cost: self.cost,
            input_tokens: self.input_tokens,
            cache_creation_tokens: self.cache_creation_tokens,
            cache_read_tokens: self.cache_read_tokens,
            thinking: self.thinking,
            duration_secs: self.duration_secs,
        }
    }
}

/// Reads and writes for `brain_message`.
pub struct MessageRepository {
    pool: BrainStore,
}

impl MessageRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Insert a transcript message.
    pub async fn create(&self, message: &Message) -> Result<Message, String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_message', $record_id) CONTENT \
                 { record_id: $record_id, session_id: $session_id, role: $role, \
                 content: $content, sequence: $sequence, token_count: $token_count, \
                 cost: $cost, input_tokens: $input_tokens, \
                 cache_creation_tokens: $cache_creation_tokens, \
                 cache_read_tokens: $cache_read_tokens, thinking: $thinking, \
                 duration_secs: $duration_secs, created_at: $created_at };",
            )
            .bind(("record_id", value(message.id.to_string())))
            .bind(("session_id", value(message.session_id.to_string())))
            .bind(("role", value(message.role.clone())))
            .bind(("content", value(message.content.clone())))
            .bind(("sequence", value(message.sequence)))
            .bind(("token_count", optional(message.token_count)))
            .bind(("cost", optional(message.cost)))
            .bind(("input_tokens", optional(message.input_tokens)))
            .bind(("cache_creation_tokens", optional(message.cache_creation_tokens)))
            .bind(("cache_read_tokens", optional(message.cache_read_tokens)))
            .bind(("thinking", optional(message.thinking.clone())))
            .bind(("duration_secs", optional(message.duration_secs)))
            .bind(("created_at", value(encode_time(message.created_at))))
            .await
            .map_err(|e| format!("message create failed: {e}"))?
            .check()
            .map_err(|e| format!("message create failed: {e}"))?;
        Ok(message.clone())
    }

    /// One message by id, if present.
    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Message>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_message WHERE record_id = $id LIMIT 1;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("message query failed: {e}"))?
            .check()
            .map_err(|e| format!("message query failed: {e}"))?;
        let rows: Vec<MessageRow> = response
            .take(0)
            .map_err(|e| format!("message decode failed: {e}"))?;
        Ok(rows.into_iter().map(MessageRow::into_model).next())
    }

    /// A session's transcript in sequence order.
    pub async fn find_by_session(&self, session_id: Uuid) -> Result<Vec<Message>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT * FROM brain_message WHERE session_id = $id \
                 ORDER BY sequence ASC, created_at ASC;",
            )
            .bind(("id", value(session_id.to_string())))
            .await
            .map_err(|e| format!("message query failed: {e}"))?
            .check()
            .map_err(|e| format!("message query failed: {e}"))?;
        let rows: Vec<MessageRow> = response
            .take(0)
            .map_err(|e| format!("message decode failed: {e}"))?;
        Ok(rows.into_iter().map(MessageRow::into_model).collect())
    }

    /// Persist every field of the given message.
    pub async fn update(&self, message: &Message) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE type::record('brain_message', $record_id) SET \
                 role: $role, content: $content, sequence: $sequence, \
                 token_count: $token_count, cost: $cost, input_tokens: $input_tokens, \
                 cache_creation_tokens: $cache_creation_tokens, \
                 cache_read_tokens: $cache_read_tokens, thinking: $thinking, \
                 duration_secs: $duration_secs;",
            )
            .bind(("record_id", value(message.id.to_string())))
            .bind(("role", value(message.role.clone())))
            .bind(("content", value(message.content.clone())))
            .bind(("sequence", value(message.sequence)))
            .bind(("token_count", optional(message.token_count)))
            .bind(("cost", optional(message.cost)))
            .bind(("input_tokens", optional(message.input_tokens)))
            .bind(("cache_creation_tokens", optional(message.cache_creation_tokens)))
            .bind(("cache_read_tokens", optional(message.cache_read_tokens)))
            .bind(("thinking", optional(message.thinking.clone())))
            .bind(("duration_secs", optional(message.duration_secs)))
            .await
            .map_err(|e| format!("message update failed: {e}"))?
            .check()
            .map_err(|e| format!("message update failed: {e}"))?;
        Ok(())
    }

    /// The most recent assistant-reported input-token count for a session.
    pub async fn last_assistant_input_tokens(
        &self,
        session_id: Uuid,
    ) -> Result<Option<i64>, String> {
        #[derive(SurrealValue)]
        struct Row {
            input_tokens: Option<i64>,
        }
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT input_tokens FROM brain_message \
                 WHERE session_id = $id AND role = 'assistant' \
                 AND input_tokens != NONE ORDER BY sequence DESC LIMIT 1;",
            )
            .bind(("id", value(session_id.to_string())))
            .await
            .map_err(|e| format!("message query failed: {e}"))?
            .check()
            .map_err(|e| format!("message query failed: {e}"))?;
        let rows: Vec<Row> = response
            .take(0)
            .map_err(|e| format!("message decode failed: {e}"))?;
        Ok(rows.into_iter().next().and_then(|r| r.input_tokens))
    }

    /// Append text to a message's content.
    pub async fn append_content(&self, id: Uuid, content: &str) -> Result<(), String> {
        self.pool
            .db()
            .query("UPDATE brain_message SET content += $content WHERE record_id = $id;")
            .bind(("id", value(id.to_string())))
            .bind(("content", value(content.to_string())))
            .await
            .map_err(|e| format!("message update failed: {e}"))?
            .check()
            .map_err(|e| format!("message update failed: {e}"))?;
        Ok(())
    }

    /// Replace a message's thinking text.
    pub async fn set_thinking(&self, id: Uuid, thinking: &str) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_message SET thinking = $thinking WHERE record_id = $id;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("thinking", value(thinking.to_string())))
            .await
            .map_err(|e| format!("message update failed: {e}"))?
            .check()
            .map_err(|e| format!("message update failed: {e}"))?;
        Ok(())
    }

    /// Append text to a message's thinking block.
    pub async fn append_thinking(&self, id: Uuid, thinking: &str) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_message SET thinking += $thinking WHERE record_id = $id;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("thinking", value(thinking.to_string())))
            .await
            .map_err(|e| format!("message update failed: {e}"))?
            .check()
            .map_err(|e| format!("message update failed: {e}"))?;
        Ok(())
    }

    /// Delete one message.
    pub async fn delete(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_message WHERE record_id = $id;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("message delete failed: {e}"))?
            .check()
            .map_err(|e| format!("message delete failed: {e}"))?;
        Ok(())
    }

    /// Delete a session's whole transcript.
    pub async fn delete_by_session(&self, session_id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_message WHERE session_id = $id;")
            .bind(("id", value(session_id.to_string())))
            .await
            .map_err(|e| format!("message delete failed: {e}"))?
            .check()
            .map_err(|e| format!("message delete failed: {e}"))?;
        Ok(())
    }

    /// How many messages a session's transcript holds.
    pub async fn count_by_session(&self, session_id: Uuid) -> Result<i64, String> {
        #[derive(SurrealValue)]
        struct Count {
            total: i64,
        }
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT count() AS total FROM brain_message WHERE session_id = $id \
                 GROUP ALL;",
            )
            .bind(("id", value(session_id.to_string())))
            .await
            .map_err(|e| format!("message count failed: {e}"))?
            .check()
            .map_err(|e| format!("message count failed: {e}"))?;
        let rows: Vec<Count> = response
            .take(0)
            .map_err(|e| format!("message decode failed: {e}"))?;
        Ok(rows.first().map(|c| c.total).unwrap_or(0))
    }
}
