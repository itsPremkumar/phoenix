//! Plan card repository over `brain_plan_card` — the Telegram-rendered
//! plan card per session, tracked so incident reports can find the card
//! even when the plan work ran in another session.

use surrealdb::types::SurrealValue;
use crate::shim::db::store::{optional, value, BrainStore};
/// One stored plan card.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct PlanCardRow {
    pub thread_id: Option<i64>,
    pub signature: String,
    pub updated_at: String,
}
/// Plan card reads and writes over `brain_plan_card`.
pub struct PlanCardRepository {
    pool: BrainStore,
}
impl PlanCardRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }
    /// The card stored for a session key (chat-scoped keys allowed).
    pub async fn get(&self, session_key: &str) -> Result<Option<PlanCardRow>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT thread_id, signature, updated_at FROM brain_plan_card WHERE record_id = $id LIMIT 1;")
            .bind(("id", value(session_key.to_string())))
            .await
            .map_err(|e| format!("plan card query failed: {e}"))?
            .check()
            .map_err(|e| format!("plan card query failed: {e}"))?;
        let rows: Vec<PlanCardRow> = response
            .take(0)
            .map_err(|e| format!("plan card decode failed: {e}"))?;
        Ok(rows.into_iter().next())
    }
    /// Store (or replace) the card for a session key.
    pub async fn put(
        &self,
        session_key: &str,
        thread_id: Option<i64>,
        signature: &str,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_plan_card', $id) SET \
                 thread_id: $thread_id, signature: $signature, updated_at: $now;",
            )
            .bind(("id", value(session_key.to_string())))
            .bind(("thread_id", optional(thread_id)))
            .bind(("signature", value(signature.to_string())))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("plan card put failed: {e}"))?
            .check()
            .map_err(|e| format!("plan card put failed: {e}"))?;
        Ok(())
    }
}
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
