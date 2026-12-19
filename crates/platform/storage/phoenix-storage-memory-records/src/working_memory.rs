use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, SurrealValue};

use crate::error::SurrealResult;
use crate::memory_substrate::{MemorySubstrate, RememberRequest};

type WorkingMemoryKey = (String, String, String, String);
type WorkingMemoryEntries = Arc<RwLock<HashMap<WorkingMemoryKey, ScratchpadEntry>>>;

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

/// Process-local scratchpad for short-lived agent working state.
///
/// This store is intentionally ephemeral. Durable memories are written through
/// `MemorySubstrate`; this type must never open its own datastore.
#[derive(Clone, Default)]
pub struct WorkingMemoryStore {
    entries: WorkingMemoryEntries,
}

impl WorkingMemoryStore {
    pub async fn open() -> SurrealResult<Self> {
        Ok(Self::default())
    }

    pub async fn put(
        &self,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
        key: &str,
        content: &str,
        step: u32,
    ) -> SurrealResult<()> {
        let map_key = (
            owner_id.to_string(),
            scope.to_string(),
            agent_id.to_string(),
            key.to_string(),
        );
        let entry = ScratchpadEntry {
            key: key.to_string(),
            owner_id: owner_id.to_string(),
            agent_id: agent_id.to_string(),
            scope: scope.to_string(),
            content: content.to_string(),
            step,
            updated_at: Datetime::now(),
        };
        self.entries.write().insert(map_key, entry);
        Ok(())
    }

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
            .filter(|entry| {
                entry.owner_id == owner_id && entry.scope == scope && entry.agent_id == agent_id
            })
            .cloned()
            .collect();
        rows.sort_by_key(|entry| entry.step);
        Ok(rows)
    }

    pub async fn clear_agent(
        &self,
        owner_id: &str,
        scope: &str,
        agent_id: &str,
    ) -> SurrealResult<()> {
        self.entries.write().retain(|_, entry| {
            !(entry.owner_id == owner_id && entry.scope == scope && entry.agent_id == agent_id)
        });
        Ok(())
    }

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
        let Some(entry) = entries.into_iter().find(|entry| entry.key == key) else {
            return Ok(None);
        };
        let mut request = RememberRequest::new(owner_id, &entry.content);
        request.scope = Some(scope.to_string());
        request.pillar = "experiential".to_string();
        request.category = "episodic".to_string();
        request.confidence = confidence as f64;
        request.trust = confidence as f64;
        request.salience = 0.7;
        request.about = Some(key.to_string());
        request.source_ref = Some(agent_id.to_string());
        request.source_kind = Some("working_memory_promotion".to_string());
        let id = substrate.remember(&request).await?;
        Ok(Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scratchpad_is_scoped_sorted_and_cleared_without_a_datastore() {
        let store = WorkingMemoryStore::open().await.unwrap();
        store
            .put("alice", "project:p1", "agent-a", "later", "second", 2)
            .await
            .unwrap();
        store
            .put("alice", "project:p1", "agent-a", "first", "first", 1)
            .await
            .unwrap();
        store
            .put("alice", "project:p2", "agent-a", "other-scope", "kept", 1)
            .await
            .unwrap();
        store
            .put("bob", "project:p1", "agent-a", "other-owner", "kept", 1)
            .await
            .unwrap();
        store
            .put("alice::project", "p1", "agent-a", "same-key", "first", 1)
            .await
            .unwrap();
        store
            .put("alice", "project::p1", "agent-a", "same-key", "second", 1)
            .await
            .unwrap();

        let entries = store
            .list_for_agent("alice", "project:p1", "agent-a")
            .await
            .unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.key.as_str())
                .collect::<Vec<_>>(),
            ["first", "later"]
        );
        assert_ne!(entries[0].updated_at, Datetime::default());

        store
            .clear_agent("alice", "project:p1", "agent-a")
            .await
            .unwrap();
        assert!(store
            .list_for_agent("alice", "project:p1", "agent-a")
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            store
                .list_for_agent("alice", "project:p2", "agent-a")
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list_for_agent("bob", "project:p1", "agent-a")
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list_for_agent("alice::project", "p1", "agent-a")
                .await
                .unwrap()[0]
                .content,
            "first"
        );
        assert_eq!(
            store
                .list_for_agent("alice", "project::p1", "agent-a")
                .await
                .unwrap()[0]
                .content,
            "second"
        );
    }
}
