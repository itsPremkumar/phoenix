//! Ephemeral in-memory MVCC working memory (`kv-mem`) for hot agent loops.
//!
//! Keeps high-frequency scratchpads, active tool-loop state, and transient
//! `project_presence` heartbeats off `SurrealKV` disk storage to eliminate write
//! amplification on local consumer hardware, while allowing selective promotion
//! of finalized insights into the durable [`MemorySubstrate`].

#[cfg(not(feature = "embedded-db"))]
use std::collections::HashMap;
#[cfg(not(feature = "embedded-db"))]
use std::sync::Arc;

#[cfg(not(feature = "embedded-db"))]
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
#[cfg(feature = "embedded-db")]
use surrealdb::engine::any::Any;
use surrealdb::types::{Datetime, SurrealValue};
#[cfg(feature = "embedded-db")]
use surrealdb::Surreal;

#[cfg(feature = "embedded-db")]
use crate::engine::{record_id, value};
use crate::error::SurrealResult;
#[cfg(feature = "embedded-db")]
use crate::error::SurrealError;
use crate::memory_substrate::{MemorySubstrate, RememberRequest};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ScratchpadEntry {
    pub key: String,
    pub owner_id: String,
    pub agent_id: String,
    pub scope: String,
    pub content: String,
    pub step: u32,
    pub updated_at: Datetime,
}

/// Pure in-memory working-memory store (zero disk I/O).
#[derive(Clone)]
pub struct WorkingMemoryStore {
    #[cfg(feature = "embedded-db")]
    db: Surreal<Any>,
    #[cfg(not(feature = "embedded-db"))]
    entries: Arc<RwLock<HashMap<String, ScratchpadEntry>>>,
}

#[cfg(feature = "embedded-db")]
impl WorkingMemoryStore {
    /// Open an isolated in-memory SurrealDB working-memory instance.
    pub async fn open() -> SurrealResult<Self> {
        let db = surrealdb::engine::any::connect("mem://")
            .await
            .map_err(|e| SurrealError::Query(format!("cannot open working memory: {e}")))?;
        db.use_ns("phoenix_hot")
            .use_db("working_memory")
            .await
            .map_err(|e| SurrealError::Query(format!("cannot select working memory ns/db: {e}")))?;

        db.query(
            "DEFINE TABLE IF NOT EXISTS scratchpad SCHEMAFULL; \
             DEFINE FIELD IF NOT EXISTS key ON TABLE scratchpad TYPE string; \
             DEFINE FIELD IF NOT EXISTS owner_id ON TABLE scratchpad TYPE string; \
             DEFINE FIELD IF NOT EXISTS agent_id ON TABLE scratchpad TYPE string; \
             DEFINE FIELD IF NOT EXISTS scope ON TABLE scratchpad TYPE string; \
             DEFINE FIELD IF NOT EXISTS content ON TABLE scratchpad TYPE string; \
             DEFINE FIELD IF NOT EXISTS step ON TABLE scratchpad TYPE int; \
             DEFINE FIELD IF NOT EXISTS updated_at ON TABLE scratchpad TYPE datetime; \
             DEFINE INDEX IF NOT EXISTS scratchpad_lookup ON TABLE scratchpad FIELDS owner_id, scope, agent_id;",
        )
        .await
        .map_err(|e| SurrealError::Query(format!("working memory schema failed: {e}")))?
        .check()
        .map_err(|e| SurrealError::Query(format!("working memory schema check failed: {e}")))?;

        Ok(Self { db })
    }

    /// Write or update a hot working-memory scratchpad entry.
    pub async fn put(
        &self,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
        key: &str,
        content: &str,
        step: u32,
    ) -> SurrealResult<()> {
        let id = record_id("scratchpad", format!("{owner_id}::{scope}::{agent_id}::{key}"));
        let mut res = self
            .db
            .query(
                "UPSERT $id CONTENT { \
                    key: $key, \
                    owner_id: $owner, \
                    agent_id: $agent, \
                    scope: $scope, \
                    content: $content, \
                    step: $step, \
                    updated_at: time::now() \
                 };",
            )
            .bind(("id", value(id)))
            .bind(("key", value(key.to_string())))
            .bind(("owner", value(owner_id.to_string())))
            .bind(("agent", value(agent_id.to_string())))
            .bind(("scope", value(scope.to_string())))
            .bind(("content", value(content.to_string())))
            .bind(("step", value(step as i64)))
            .await
            .map_err(|e| SurrealError::Query(format!("working memory put failed: {e}")))?;
        res.check()
            .map_err(|e| SurrealError::Query(format!("working memory put check failed: {e}")))?;
        Ok(())
    }

    /// Read all hot scratchpad entries for an agent in a scope.
    pub async fn list_for_agent(
        &self,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
    ) -> SurrealResult<Vec<ScratchpadEntry>> {
        let mut res = self
            .db
            .query(
                "SELECT key, owner_id, agent_id, scope, content, step, updated_at \
                 FROM scratchpad \
                 WHERE owner_id = $owner AND scope = $scope AND agent_id = $agent \
                 ORDER BY step ASC;",
            )
            .bind(("owner", value(owner_id.to_string())))
            .bind(("scope", value(scope.to_string())))
            .bind(("agent", value(agent_id.to_string())))
            .await
            .map_err(|e| SurrealError::Query(format!("working memory list failed: {e}")))?;
        let mut res = res
            .check()
            .map_err(|e| SurrealError::Query(format!("working memory list check failed: {e}")))?;
        let rows: Vec<ScratchpadEntry> = res
            .take(0)
            .map_err(|e| SurrealError::Query(format!("working memory decode failed: {e}")))?;
        Ok(rows)
    }

    /// Clear ephemeral working memory for an agent once a task/turn finishes.
    pub async fn clear_agent(&self, owner_id: &str, scope: &str, agent_id: &str) -> SurrealResult<()> {
        let mut res = self
            .db
            .query(
                "DELETE scratchpad WHERE owner_id = $owner AND scope = $scope AND agent_id = $agent;",
            )
            .bind(("owner", value(owner_id.to_string())))
            .bind(("scope", value(scope.to_string())))
            .bind(("agent", value(agent_id.to_string())))
            .await
            .map_err(|e| SurrealError::Query(format!("working memory clear failed: {e}")))?;
        res.check()
            .map_err(|e| SurrealError::Query(format!("working memory clear check failed: {e}")))?;
        Ok(())
    }

    /// Promote a specific hot working-memory entry into durable [`MemorySubstrate`].
    pub async fn promote_to_durable(
        &self,
        substrate: &MemorySubstrate,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
        key: &str,
        confidence: f32,
    ) -> SurrealResult<Option<String>> {
        let entries = self.list_for_agent(owner_id, scope, agent_id).await?;
        let Some(entry) = entries.into_iter().find(|e| e.key == key) else {
            return Ok(None);
        };
        let mut req = RememberRequest::new(owner_id, &entry.content);
        req.scope = Some(scope.to_string());
        req.pillar = "experiential".to_string();
        req.category = "episodic".to_string();
        req.confidence = confidence as f64;
        req.trust = confidence as f64;
        req.salience = 0.7;
        req.about = Some(key.to_string());
        req.source_ref = Some(agent_id.to_string());
        req.source_kind = Some("working_memory_promotion".to_string());
        let id = substrate.remember(&req).await?;
        Ok(Some(id))
    }
}

#[cfg(not(feature = "embedded-db"))]
impl WorkingMemoryStore {
    /// Open an isolated in-memory working-memory instance.
    pub async fn open() -> SurrealResult<Self> {
        Ok(Self {
            entries: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    /// Write or update a hot working-memory scratchpad entry.
    pub async fn put(
        &self,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
        key: &str,
        content: &str,
        step: u32,
    ) -> SurrealResult<()> {
        let map_key = format!("{owner_id}::{scope}::{agent_id}::{key}");
        let entry = ScratchpadEntry {
            key: key.to_string(),
            owner_id: owner_id.to_string(),
            agent_id: agent_id.to_string(),
            scope: scope.to_string(),
            content: content.to_string(),
            step,
            updated_at: Datetime::default(),
        };
        self.entries.write().insert(map_key, entry);
        Ok(())
    }

    /// Read all hot scratchpad entries for an agent in a scope.
    pub async fn list_for_agent(
        &self,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
    ) -> SurrealResult<Vec<ScratchpadEntry>> {
        let mut rows: Vec<ScratchpadEntry> = self
            .entries
            .read()
            .values()
            .filter(|e| e.owner_id == owner_id && e.scope == scope && e.agent_id == agent_id)
            .cloned()
            .collect();
        rows.sort_by_key(|e| e.step);
        Ok(rows)
    }

    /// Clear ephemeral working memory for an agent once a task/turn finishes.
    pub async fn clear_agent(&self, owner_id: &str, scope: &str, agent_id: &str) -> SurrealResult<()> {
        self.entries
            .write()
            .retain(|_, e| !(e.owner_id == owner_id && e.scope == scope && e.agent_id == agent_id));
        Ok(())
    }

    /// Promote a specific hot working-memory entry into durable [`MemorySubstrate`].
    pub async fn promote_to_durable(
        &self,
        substrate: &MemorySubstrate,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
        key: &str,
        confidence: f32,
    ) -> SurrealResult<Option<String>> {
        let entries = self.list_for_agent(owner_id, scope, agent_id).await?;
        let Some(entry) = entries.into_iter().find(|e| e.key == key) else {
            return Ok(None);
        };
        let mut req = RememberRequest::new(owner_id, &entry.content);
        req.scope = Some(scope.to_string());
        req.pillar = "experiential".to_string();
        req.category = "episodic".to_string();
        req.confidence = confidence as f64;
        req.trust = confidence as f64;
        req.salience = 0.7;
        req.about = Some(key.to_string());
        req.source_ref = Some(agent_id.to_string());
        req.source_kind = Some("working_memory_promotion".to_string());
        let id = substrate.remember(&req).await?;
        Ok(Some(id))
    }
}

#[cfg(all(test, feature = "embedded-db"))]
mod tests {
    use super::*;
    use crate::config::SurrealConfig;
    use crate::engine::SurrealEngine;

    #[tokio::test]
    async fn working_memory_isolates_hot_scratchpad_and_promotes_to_durable() {
        let hot = WorkingMemoryStore::open().await.unwrap();
        let durable_engine = SurrealEngine::open(SurrealConfig::memory()).await.unwrap();
        let substrate = MemorySubstrate::new(durable_engine);

        hot.put("alice", "project:p1", "bot_1", "plan", "Use DISKANN for cold docs", 1)
            .await
            .unwrap();
        let entries = hot.list_for_agent("alice", "project:p1", "bot_1").await.unwrap();
        assert_eq!(entries.len(), 1);

        let promoted_id = hot
            .promote_to_durable(&substrate, "alice", "project:p1", "bot_1", "plan", 0.85)
            .await
            .unwrap();
        assert!(promoted_id.is_some());

        hot.clear_agent("alice", "project:p1", "bot_1").await.unwrap();
        assert!(hot.list_for_agent("alice", "project:p1", "bot_1").await.unwrap().is_empty());
    }
}
