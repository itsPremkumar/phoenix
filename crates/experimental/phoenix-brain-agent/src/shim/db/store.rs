use std::path::Path;

use surrealdb::engine::any::Any;
use surrealdb::types::{SurrealValue, Value};

use super::models::GoalState;
use super::schema::SCHEMA;

pub type Db = surrealdb::Surreal<Any>;

pub(crate) fn value<T: SurrealValue>(item: T) -> Value {
    Value::from_t(item)
}

pub(crate) fn optional<T: SurrealValue>(item: Option<T>) -> Value {
    match item {
        Some(item) => value(item),
        None => Value::None,
    }
}

#[derive(Clone)]
pub struct BrainStore {
    db: Db,
}

impl BrainStore {
    pub async fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create brain datastore directory: {e}"))?;
        }
        Self::connect(&format!("surrealkv://{}", path.display())).await
    }

    pub async fn open_in_memory() -> Result<Self, String> {
        Self::connect("memory").await
    }

    async fn connect(endpoint: &str) -> Result<Self, String> {
        let db = surrealdb::engine::any::connect(endpoint)
            .await
            .map_err(|e| format!("Failed to open the brain datastore: {e}"))?;
        db.use_ns("brain")
            .use_db("agent")
            .await
            .map_err(|e| format!("Failed to select the brain namespace: {e}"))?;
        db.query(SCHEMA)
            .await
            .map_err(|e| format!("Failed to apply the brain schema: {e}"))?
            .check()
            .map_err(|e| format!("The brain schema failed to apply: {e}"))?;
        Ok(Self { db })
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    pub async fn insert_goal_state(&self, goal: &GoalState) -> Result<(), String> {
        self.db
            .query(
                "CREATE type::record('brain_goal_state', $record_id) CONTENT \
                 { record_id: $record_id, session_id: $session_id, goal_text: $goal_text, \
                 state: $state, turns_used: $turns_used, max_turns: $max_turns, \
                 consecutive_parse_failures: $failures, judge_verdict: $verdict, \
                 judge_reason: $reason, channel: $channel, channel_chat_id: $chat_id, \
                 created_at: $created_at, updated_at: $updated_at };",
            )
            .bind(("record_id", value(goal.record_id.clone())))
            .bind(("session_id", value(goal.session_id.clone())))
            .bind(("goal_text", value(goal.goal_text.clone())))
            .bind(("state", value(goal.state.clone())))
            .bind(("turns_used", value(goal.turns_used)))
            .bind(("max_turns", value(goal.max_turns)))
            .bind(("failures", value(goal.consecutive_parse_failures)))
            .bind(("verdict", optional(goal.judge_verdict.clone())))
            .bind(("reason", optional(goal.judge_reason.clone())))
            .bind(("channel", optional(goal.channel.clone())))
            .bind(("chat_id", optional(goal.channel_chat_id.clone())))
            .bind(("created_at", value(goal.created_at.clone())))
            .bind(("updated_at", value(goal.updated_at.clone())))
            .await
            .map_err(|e| format!("DB insert failed: {e}"))?
            .check()
            .map_err(|e| format!("DB insert failed: {e}"))?;
        Ok(())
    }

    pub async fn delete_goal_state_by_session(&self, session_id: &str) -> Result<(), String> {
        self.db
            .query("DELETE FROM brain_goal_state WHERE session_id = $sid;")
            .bind(("sid", value(session_id.to_string())))
            .await
            .map_err(|e| format!("DB delete failed: {e}"))?
            .check()
            .map_err(|e| format!("DB delete failed: {e}"))?;
        Ok(())
    }

    pub async fn get_goal_state_by_session(
        &self,
        session_id: &str,
    ) -> Result<Option<GoalState>, String> {
        let mut response = self
            .db
            .query("SELECT * FROM brain_goal_state WHERE session_id = $sid LIMIT 1;")
            .bind(("sid", value(session_id.to_string())))
            .await
            .map_err(|e| format!("DB query failed: {e}"))?
            .check()
            .map_err(|e| format!("DB query failed: {e}"))?;
        let rows: Vec<GoalState> = response
            .take(0)
            .map_err(|e| format!("DB decode failed: {e}"))?;
        Ok(rows.into_iter().next())
    }

    pub async fn set_goal_state(&self, session_id: &str, state: &str) -> Result<(), String> {
        self.db
            .query(
                "UPDATE brain_goal_state SET state = $state, updated_at = $now \
                 WHERE session_id = $sid;",
            )
            .bind(("state", value(state.to_string())))
            .bind(("now", value(now_rfc3339())))
            .bind(("sid", value(session_id.to_string())))
            .await
            .map_err(|e| format!("DB update failed: {e}"))?
            .check()
            .map_err(|e| format!("DB update failed: {e}"))?;
        Ok(())
    }

    pub async fn record_goal_verdict(
        &self,
        session_id: &str,
        verdict: &str,
        reason: &str,
    ) -> Result<(), String> {
        self.db
            .query(
                "UPDATE brain_goal_state SET judge_verdict = $verdict, judge_reason = $reason, \
                 updated_at = $now WHERE session_id = $sid;",
            )
            .bind(("verdict", value(verdict.to_string())))
            .bind(("reason", value(reason.to_string())))
            .bind(("now", value(now_rfc3339())))
            .bind(("sid", value(session_id.to_string())))
            .await
            .map_err(|e| format!("DB update failed: {e}"))?
            .check()
            .map_err(|e| format!("DB update failed: {e}"))?;
        Ok(())
    }

    pub async fn increment_goal_turns(
        &self,
        session_id: &str,
        parse_failed: bool,
    ) -> Result<(), String> {
        let failures = if parse_failed {
            "consecutive_parse_failures += 1, ".to_string()
        } else {
            "consecutive_parse_failures = 0, ".to_string()
        };
        self.db
            .query(&format!(
                "UPDATE brain_goal_state SET turns_used += 1, {failures}updated_at = $now \
                 WHERE session_id = $sid;"
            ))
            .bind(("now", value(now_rfc3339())))
            .bind(("sid", value(session_id.to_string())))
            .await
            .map_err(|e| format!("DB update failed: {e}"))?
            .check()
            .map_err(|e| format!("DB update failed: {e}"))?;
        Ok(())
    }

    pub async fn update_session_working_directory(
        &self,
        session_id: &str,
        dir: Option<String>,
    ) -> Result<(), String> {
        self.db
            .query(
                "UPSERT type::record('brain_session', $id) SET \
                 working_directory = $dir, updated_at = $now;",
            )
            .bind(("id", value(session_id.to_string())))
            .bind(("dir", optional(dir)))
            .bind(("now", value(now_rfc3339())))
            .await
            .map_err(|e| format!("DB update failed: {e}"))?
            .check()
            .map_err(|e| format!("DB update failed: {e}"))?;
        Ok(())
    }

    pub async fn set_auto_title_attempted(
        &self,
        session_id: &str,
        attempted: bool,
    ) -> Result<(), String> {
        self.db
            .query(
                "UPSERT type::record('brain_session', $id) SET \
                 auto_title_attempted = $flag, updated_at = $now;",
            )
            .bind(("id", value(session_id.to_string())))
            .bind(("flag", value(attempted)))
            .bind(("now", value(now_rfc3339())))
            .await
            .map_err(|e| format!("DB update failed: {e}"))?
            .check()
            .map_err(|e| format!("DB update failed: {e}"))?;
        Ok(())
    }
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shim::db::models::GoalState;
    use uuid::Uuid;

    #[tokio::test]
    async fn goal_state_round_trip() {
        let store = BrainStore::open_in_memory().await.expect("open");
        let session = Uuid::new_v4();
        let goal = GoalState::new(session, "ship the port".into(), None, None, Some(7));

        store.insert_goal_state(&goal).await.expect("insert");
        let loaded = store
            .get_goal_state_by_session(&session.to_string())
            .await
            .expect("get")
            .expect("row exists");
        assert_eq!(loaded.record_id, goal.record_id);
        assert_eq!(loaded.goal_text, "ship the port");
        assert_eq!(loaded.state, "active");
        assert_eq!(loaded.max_turns, 7);

        store
            .increment_goal_turns(&session.to_string(), true)
            .await
            .expect("increment");
        store
            .set_goal_state(&session.to_string(), "paused")
            .await
            .expect("set state");
        let updated = store
            .get_goal_state_by_session(&session.to_string())
            .await
            .expect("get")
            .expect("row exists");
        assert_eq!(updated.turns_used, 1);
        assert_eq!(updated.consecutive_parse_failures, 1);
        assert_eq!(updated.state, "paused");

        store
            .delete_goal_state_by_session(&session.to_string())
            .await
            .expect("delete");
        let gone = store
            .get_goal_state_by_session(&session.to_string())
            .await
            .expect("get");
        assert!(gone.is_none());
    }
}
