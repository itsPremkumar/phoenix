//! Session skills repository over `brain_session_skill` — which skills a
//! session has already seen, and at which prompt-structure epoch, so the
//! seen-skills registry survives restarts.

use surrealdb::types::SurrealValue;
use uuid::Uuid;
use crate::shim::db::store::{value, BrainStore};
/// One seen-skill row, as hydration returns it.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct SkillRow {
    pub session_id: String,
    pub slug: String,
    pub epoch: i64,
}
/// Seen-skill rows over `brain_session_skill`.
pub struct SessionSkillsRepository {
    pool: BrainStore,
}
impl SessionSkillsRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }
    /// Record that a session saw a skill at a given prompt epoch.
    pub async fn record(
        &self,
        session_id: Uuid,
        slug: &str,
        epoch: u64,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_session_skill CONTENT \
                 { session_id: $session_id, slug: $slug, epoch: $epoch, \
                 recorded_at: $now };",
            )
            .bind(("session_id", value(session_id.to_string())))
            .bind(("slug", value(slug.to_string())))
            .bind(("epoch", value(epoch as i64)))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("session skill record failed: {e}"))?
            .check()
            .map_err(|e| format!("session skill record failed: {e}"))?;
        Ok(())
    }
    /// Every seen-skill row, oldest first.
    pub async fn all(&self) -> Result<Vec<SkillRow>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT session_id, slug, epoch FROM brain_session_skill;")
            .await
            .map_err(|e| format!("session skill query failed: {e}"))?
            .check()
            .map_err(|e| format!("session skill query failed: {e}"))?;
        let rows: Vec<SkillRow> = response
            .take(0)
            .map_err(|e| format!("session skill decode failed: {e}"))?;
        Ok(rows)
    }
}
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
