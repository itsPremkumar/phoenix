//! Session binding repository over `brain_session_binding` — keyed
//! session bindings (e.g. a subagent's channel key to its session), so a
//! notification that arrives out-of-band can find its session.

use surrealdb::types::SurrealValue;

use uuid::Uuid;

use crate::shim::db::store::{optional, value, BrainStore};

/// Session binding reads and writes.
pub struct SessionBindingRepository {
    pool: BrainStore,
}

impl SessionBindingRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Bind a key to a session.
    pub async fn bind(&self, key: &str, session_id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_session_binding', $key) SET \
                 key: $key, session_id: $session_id, updated_at: $now;",
            )
            .bind(("key", value(key.to_string())))
            .bind(("session_id", value(session_id.to_string())))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("session binding failed: {e}"))?
            .check()
            .map_err(|e| format!("session binding failed: {e}"))?;
        Ok(())
    }

    /// The session bound to a key, if any.
    pub async fn session_for(&self, key: &str) -> Result<Option<Uuid>, String> {
        #[derive(surrealdb::types::SurrealValue)]
        struct Row {
            session_id: String,
        }
        let mut response = self
            .pool
            .db()
            .query("SELECT session_id FROM brain_session_binding WHERE key = $key LIMIT 1;")
            .bind(("key", value(key.to_string())))
            .await
            .map_err(|e| format!("session binding query failed: {e}"))?
            .check()
            .map_err(|e| format!("session binding query failed: {e}"))?;
        let rows: Vec<Row> = response
            .take(0)
            .map_err(|e| format!("session binding decode failed: {e}"))?;
        Ok(rows
            .into_iter()
            .next()
            .and_then(|r| Uuid::parse_str(&r.session_id).ok()))
    }

    /// Drop a binding.
    pub async fn unbind(&self, key: &str) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_session_binding WHERE key = $key;")
            .bind(("key", value(key.to_string())))
            .await
            .map_err(|e| format!("session binding delete failed: {e}"))?
            .check()
            .map_err(|e| format!("session binding delete failed: {e}"))?;
        Ok(())
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
