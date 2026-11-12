//! Notify queue repository over `brain_notify_queue` — parked outbound
//! notifications a restart must deliver or park (#111).
//!
//! Rows carry the caller's own types: `origin` is the `PushOrigin` enum
//! (stored as its variant name) and `bg_meta` the `BgTaskMeta` receipt
//! (stored as its JSON), so the echo rendering survives the round trip.

use surrealdb::types::SurrealValue;
use uuid::Uuid;

use crate::agent::service::types::{BgTaskMeta, PushOrigin, QueuedUserMessage};
use crate::shim::db::store::{optional, value, BrainStore};

/// One queued notification row.
#[derive(Debug, Clone)]
pub struct NotifyRow {
    pub id: Uuid,
    pub session_id: Uuid,
    pub context_text: String,
    pub display_text: String,
    pub origin: PushOrigin,
    pub bg_meta: Option<BgTaskMeta>,
    /// Unix seconds, the shape `now_unix()` compares against.
    pub created_at: i64,
}

/// The engine row (strings for the enum/meta, as persisted).
#[derive(surrealdb::types::SurrealValue)]
struct NotifyEngineRow {
    record_id: String,
    session_id: String,
    context_text: String,
    display_text: String,
    origin: String,
    bg_meta: Option<String>,
    created_at: i64,
}

fn origin_to_str(origin: PushOrigin) -> String {
    match origin {
        PushOrigin::BackgroundTask => "background_task".to_string(),
        PushOrigin::SessionNotify => "session_notify".to_string(),
        PushOrigin::SubAgent => "sub_agent".to_string(),
        PushOrigin::Recovery => "recovery".to_string(),
        PushOrigin::Ingress => "ingress".to_string(),
        PushOrigin::Other => "other".to_string(),
    }
}

fn origin_from_str(raw: &str) -> PushOrigin {
    match raw {
        "background_task" => PushOrigin::BackgroundTask,
        "session_notify" => PushOrigin::SessionNotify,
        "sub_agent" => PushOrigin::SubAgent,
        "recovery" => PushOrigin::Recovery,
        "ingress" => PushOrigin::Ingress,
        _ => PushOrigin::Other,
    }
}

fn row_from_engine(row: NotifyEngineRow) -> Option<NotifyRow> {
    Some(NotifyRow {
        id: Uuid::parse_str(&row.record_id).ok()?,
        session_id: Uuid::parse_str(&row.session_id).ok()?,
        context_text: row.context_text,
        display_text: row.display_text,
        origin: origin_from_str(&row.origin),
        bg_meta: row
            .bg_meta
            .and_then(|meta| serde_json::from_str(&meta).ok()),
        created_at: row.created_at,
    })
}

/// Notify queue reads and writes.
pub struct NotifyQueueRepository {
    pool: BrainStore,
}

impl NotifyQueueRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Enqueue one parked message.
    pub async fn insert(
        &self,
        session_id: Uuid,
        message: &QueuedUserMessage,
    ) -> Result<(), String> {
        let bg_meta = message
            .bg_meta
            .as_ref()
            .map(|meta| serde_json::to_string(meta).unwrap_or_default());
        self.pool
            .db()
            .query(
                "CREATE brain_notify_queue CONTENT \
                 { record_id: $record_id, session_id: $session_id, \
                 context_text: $context_text, display_text: $display_text, \
                 origin: $origin, bg_meta: $bg_meta, claimed_at: NONE, \
                 created_at: $now };",
            )
            .bind(("record_id", value(Uuid::new_v4().to_string())))
            .bind(("session_id", value(session_id.to_string())))
            .bind(("context_text", value(message.context_text.clone())))
            .bind(("display_text", value(message.display_text.clone())))
            .bind(("origin", value(origin_to_str(message.origin))))
            .bind(("bg_meta", optional(bg_meta)))
            .bind(("now", value(now_unix())))
            .await
            .map_err(|e| format!("notify enqueue failed: {e}"))?
            .check()
            .map_err(|e| format!("notify enqueue failed: {e}"))?;
        Ok(())
    }

    /// Every queued notification, oldest first.
    pub async fn all(&self) -> Result<Vec<NotifyRow>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT record_id, session_id, context_text, display_text, origin, \
                 bg_meta, created_at FROM brain_notify_queue ORDER BY created_at ASC;",
            )
            .await
            .map_err(|e| format!("notify queue query failed: {e}"))?
            .check()
            .map_err(|e| format!("notify queue query failed: {e}"))?;
        let rows: Vec<NotifyEngineRow> = response
            .take(0)
            .map_err(|e| format!("notify queue decode failed: {e}"))?;
        Ok(rows.into_iter().filter_map(row_from_engine).collect())
    }

    /// Remove one delivered notification.
    pub async fn clear(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_notify_queue WHERE record_id = $id;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("notify clear failed: {e}"))?
            .check()
            .map_err(|e| format!("notify clear failed: {e}"))?;
        Ok(())
    }

    /// Drop rows whose session no longer exists; returns the dropped rows
    /// so the caller can log exactly what was reaped and why.
    pub async fn clear_dead_sessions(&self) -> Result<Vec<NotifyRow>, String> {
        let all = self.all().await?;
        if all.is_empty() {
            return Ok(Vec::new());
        }
        #[derive(surrealdb::types::SurrealValue)]
        struct Probe {
            record_id: String,
        }
        let mut reaped = Vec::new();
        for row in &all {
            let mut response = self
                .pool
                .db()
                .query("SELECT record_id FROM brain_session WHERE record_id = $id LIMIT 1;")
                .bind(("id", value(row.session_id.to_string())))
                .await
                .map_err(|e| format!("notify session check failed: {e}"))?
                .check()
                .map_err(|e| format!("notify session check failed: {e}"))?;
            let probes: Vec<Probe> = response
                .take(0)
                .map_err(|e| format!("notify session check failed: {e}"))?;
            if probes.is_empty() {
                reaped.push(row.clone());
            }
        }
        for row in &reaped {
            self.clear(row.id).await?;
        }
        Ok(reaped)
    }

    /// Drop unclaimed rows older than `cutoff` (unix seconds); returns the
    /// dropped rows for the caller's log.
    pub async fn reap_stale_unclaimed(&self, cutoff: i64) -> Result<Vec<NotifyRow>, String> {
        let all = self.all().await?;
        let stale: Vec<NotifyRow> = all
            .into_iter()
            .filter(|row| row.created_at < cutoff)
            .collect();
        for row in &stale {
            self.clear(row.id).await?;
        }
        Ok(stale)
    }
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}
