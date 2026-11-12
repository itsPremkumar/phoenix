//! Session repository over `brain_session`.

// The derive and the trait share this name (edition-2024 derives need the
// bare-name form; see shim::db::models).
use surrealdb::types::SurrealValue;
use uuid::Uuid;

use crate::shim::db::models::Session;
use crate::shim::db::repository::{encode_time, parse_time};
use crate::shim::db::store::{optional, value, BrainStore};

/// Filters for [`SessionRepository::list`].
#[derive(Debug, Clone, Default)]
pub struct SessionListOptions {
    /// Include archived sessions in the results.
    pub include_archived: bool,
    /// Maximum rows to return; `None` means no cap.
    pub limit: Option<u32>,
    /// Rows to skip before the first result.
    pub offset: u32,
    /// Substring filter over session titles, case-insensitive.
    pub query: Option<String>,
    /// Include subagent sessions. They are excluded by default so a caller
    /// listing "the user's chats" does not drown in worker sessions.
    pub include_subagents: bool,
}

/// The engine row for one session (string timestamps). Shared with the
/// project repository, which returns sessions alongside projects.
#[derive(SurrealValue)]
pub(crate) struct SessionRow {
    record_id: String,
    title: Option<String>,
    model: Option<String>,
    provider_name: Option<String>,
    token_count: i64,
    total_cost: f64,
    archived_at: Option<String>,
    working_directory: Option<String>,
    auto_title_attempted: bool,
    project_id: Option<String>,
    channel_chat_key: Option<String>,
    is_subagent: bool,
    created_at: String,
    updated_at: String,
}

impl SessionRow {
    pub(crate) fn into_model(self) -> Session {
        Session {
            id: Uuid::parse_str(&self.record_id).unwrap_or_else(|_| Uuid::new_v4()),
            title: self.title,
            created_at: parse_time(&self.created_at),
            updated_at: parse_time(&self.updated_at),
            archived_at: self.archived_at.as_deref().map(parse_time),
            model: self.model,
            provider_name: self.provider_name,
            token_count: self.token_count,
            total_cost: self.total_cost,
            working_directory: self.working_directory,
            auto_title_attempted: self.auto_title_attempted,
            project_id: self.project_id,
            channel_chat_key: self.channel_chat_key,
        }
    }
}

/// Reads and writes for `brain_session`.
pub struct SessionRepository {
    pool: BrainStore,
}

impl SessionRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Insert a session row.
    pub async fn create(&self, session: &Session) -> Result<Session, String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_session', $record_id) CONTENT \
                 { record_id: $record_id, title: $title, model: $model, \
                 provider_name: $provider_name, token_count: $token_count, \
                 total_cost: $total_cost, archived_at: $archived_at, \
                 working_directory: $working_directory, \
                 auto_title_attempted: $auto_title_attempted, project_id: $project_id, \
                 channel_chat_key: $channel_chat_key, is_subagent: false, \
                 created_at: $created_at, updated_at: $updated_at };",
            )
            .bind(("record_id", value(session.id.to_string())))
            .bind(("title", optional(session.title.clone())))
            .bind(("model", optional(session.model.clone())))
            .bind(("provider_name", optional(session.provider_name.clone())))
            .bind(("token_count", value(session.token_count)))
            .bind(("total_cost", value(session.total_cost)))
            .bind(("archived_at", optional(session.archived_at.map(encode_time))))
            .bind(("working_directory", optional(session.working_directory.clone())))
            .bind(("auto_title_attempted", value(session.auto_title_attempted)))
            .bind(("project_id", optional(session.project_id.clone())))
            .bind(("channel_chat_key", optional(session.channel_chat_key.clone())))
            .bind(("created_at", value(encode_time(session.created_at))))
            .bind(("updated_at", value(encode_time(session.updated_at))))
            .await
            .map_err(|e| format!("session create failed: {e}"))?
            .check()
            .map_err(|e| format!("session create failed: {e}"))?;
        Ok(session.clone())
    }

    /// One session by id, if present.
    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Session>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_session WHERE record_id = $id LIMIT 1;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("session query failed: {e}"))?
            .check()
            .map_err(|e| format!("session query failed: {e}"))?;
        let rows: Vec<SessionRow> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.into_iter().map(SessionRow::into_model).next())
    }

    /// Sessions matching the list options, newest first.
    pub async fn list(&self, options: SessionListOptions) -> Result<Vec<Session>, String> {
        let mut conditions = Vec::new();
        if !options.include_archived {
            conditions.push("archived_at IS NONE".to_string());
        }
        if !options.include_subagents {
            conditions.push("is_subagent = false".to_string());
        }
        if let Some(query) = options.query.as_deref().filter(|q| !q.is_empty()) {
            conditions
                .push("string::lowercase(title) CONTAINS string::lowercase($query)".to_string());
        }
        let limit_clause = if options.limit.is_some() {
            " LIMIT $limit"
        } else {
            ""
        };
        let sql = format!(
            "SELECT * FROM brain_session WHERE {} ORDER BY created_at DESC{limit_clause} \
             START $offset;",
            if conditions.is_empty() {
                "true".to_string()
            } else {
                conditions.join(" AND ")
            }
        );
        let mut builder = self
            .pool
            .db()
            .query(&sql)
            .bind(("offset", value(options.offset)));
        if let Some(limit) = options.limit {
            builder = builder.bind(("limit", value(limit)));
        }
        if let Some(query_text) = options.query {
            builder = builder.bind(("query", value(query_text)));
        }
        let mut response = builder
            .await
            .map_err(|e| format!("session list failed: {e}"))?
            .check()
            .map_err(|e| format!("session list failed: {e}"))?;
        let rows: Vec<SessionRow> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.into_iter().map(SessionRow::into_model).collect())
    }

    /// Persist every field of the given session.
    pub async fn update(&self, session: &Session) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE type::record('brain_session', $record_id) SET \
                 title: $title, model: $model, provider_name: $provider_name, \
                 token_count: $token_count, total_cost: $total_cost, \
                 archived_at: $archived_at, working_directory: $working_directory, \
                 auto_title_attempted: $auto_title_attempted, project_id: $project_id, \
                 channel_chat_key: $channel_chat_key, updated_at: $updated_at;",
            )
            .bind(("record_id", value(session.id.to_string())))
            .bind(("title", optional(session.title.clone())))
            .bind(("model", optional(session.model.clone())))
            .bind(("provider_name", optional(session.provider_name.clone())))
            .bind(("token_count", value(session.token_count)))
            .bind(("total_cost", value(session.total_cost)))
            .bind(("archived_at", optional(session.archived_at.map(encode_time))))
            .bind(("working_directory", optional(session.working_directory.clone())))
            .bind(("auto_title_attempted", value(session.auto_title_attempted)))
            .bind(("project_id", optional(session.project_id.clone())))
            .bind(("channel_chat_key", optional(session.channel_chat_key.clone())))
            .bind(("updated_at", value(encode_time(session.updated_at))))
            .await
            .map_err(|e| format!("session update failed: {e}"))?
            .check()
            .map_err(|e| format!("session update failed: {e}"))?;
        Ok(())
    }

    /// Add to the session's cumulative token and cost totals.
    pub async fn update_stats(
        &self,
        id: Uuid,
        token_count: i64,
        cost: f64,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_session SET token_count += $tokens, total_cost += $cost, \
                 updated_at = $now WHERE record_id = $id;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("tokens", value(token_count)))
            .bind(("cost", value(cost)))
            .bind(("now", value(encode_time(chrono::Utc::now()))))
            .await
            .map_err(|e| format!("session stats update failed: {e}"))?
            .check()
            .map_err(|e| format!("session stats update failed: {e}"))?;
        Ok(())
    }

    /// Stamp the archived timestamp.
    pub async fn archive(&self, id: Uuid) -> Result<(), String> {
        self.set_archived(id, true).await
    }

    /// Clear the archived timestamp.
    pub async fn unarchive(&self, id: Uuid) -> Result<(), String> {
        self.set_archived(id, false).await
    }

    async fn set_archived(&self, id: Uuid, archived: bool) -> Result<(), String> {
        let archived_at = if archived {
            value(encode_time(chrono::Utc::now()))
        } else {
            surrealdb::types::Value::None
        };
        self.pool
            .db()
            .query(
                "UPDATE brain_session SET archived_at = $archived_at, updated_at = $now \
                 WHERE record_id = $id;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("archived_at", archived_at))
            .bind(("now", value(encode_time(chrono::Utc::now()))))
            .await
            .map_err(|e| format!("session archive failed: {e}"))?
            .check()
            .map_err(|e| format!("session archive failed: {e}"))?;
        Ok(())
    }

    /// Hard-delete a session and its messages and files. The usage ledger is
    /// append-only and deliberately survives.
    pub async fn delete(&self, id: Uuid) -> Result<(), String> {
        self.purge(id).await
    }

    /// Hard-delete a session with everything attached to it.
    pub async fn purge(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "DELETE FROM brain_session WHERE record_id = $id; \
                 DELETE FROM brain_message WHERE session_id = $id; \
                 DELETE FROM brain_file WHERE session_id = $id;",
            )
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("session delete failed: {e}"))?
            .check()
            .map_err(|e| format!("session delete failed: {e}"))?;
        Ok(())
    }

    /// The session with exactly this title, if any.
    pub async fn find_by_title(&self, title: &str) -> Result<Option<Session>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_session WHERE title = $title LIMIT 1;")
            .bind(("title", value(title.to_string())))
            .await
            .map_err(|e| format!("session query failed: {e}"))?
            .check()
            .map_err(|e| format!("session query failed: {e}"))?;
        let rows: Vec<SessionRow> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.into_iter().map(SessionRow::into_model).next())
    }

    /// The session currently holding this channel chat key, if any.
    pub async fn find_by_channel_chat_key(
        &self,
        key: &str,
    ) -> Result<Option<Session>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_session WHERE channel_chat_key = $key LIMIT 1;")
            .bind(("key", value(key.to_string())))
            .await
            .map_err(|e| format!("session query failed: {e}"))?
            .check()
            .map_err(|e| format!("session query failed: {e}"))?;
        let rows: Vec<SessionRow> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.into_iter().map(SessionRow::into_model).next())
    }

    /// Sessions whose titles end with the given suffix (newest first).
    pub async fn find_by_title_suffix(&self, suffix: &str) -> Result<Vec<Session>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT * FROM brain_session \
                 WHERE string::ends_with(title, $suffix) ORDER BY created_at DESC;",
            )
            .bind(("suffix", value(suffix.to_string())))
            .await
            .map_err(|e| format!("session query failed: {e}"))?
            .check()
            .map_err(|e| format!("session query failed: {e}"))?;
        let rows: Vec<SessionRow> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.into_iter().map(SessionRow::into_model).collect())
    }

    /// Detach the channel chat key from this session.
    pub async fn release_channel_chat_key(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_session SET channel_chat_key = NONE, updated_at = $now \
                 WHERE record_id = $id;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("now", value(encode_time(chrono::Utc::now()))))
            .await
            .map_err(|e| format!("session update failed: {e}"))?
            .check()
            .map_err(|e| format!("session update failed: {e}"))?;
        Ok(())
    }

    /// Number of sessions; archived-only when `archived` is set.
    pub async fn count(&self, archived: bool) -> Result<i64, String> {
        #[derive(SurrealValue)]
        struct Count {
            total: i64,
        }
        let mut response = self
            .pool
            .db()
            .query(&format!(
                "SELECT count() AS total FROM brain_session \
                 WHERE archived_at {} GROUP ALL;",
                if archived { "IS NOT NONE" } else { "IS NONE" }
            ))
            .await
            .map_err(|e| format!("session count failed: {e}"))?
            .check()
            .map_err(|e| format!("session count failed: {e}"))?;
        let rows: Vec<Count> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.first().map(|c| c.total).unwrap_or(0))
    }
}
