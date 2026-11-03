//! Long-term memory + RAG retrieval (the `long_term_memory` / vector-DB side of
//! the swarms Agent).
//!
//! [`SwarmsMemory`] is the retrieval contract the agent queries before (and
//! optionally during) its loop. [`StoreMemory`] implements it on any
//! [`SwarmsStore`], persisting rows in the `memory` table with keyword-scored
//! retrieval (the same semantics both shipped backends share).

use crate::swarms::error::Result;
use crate::swarms::store::{now_string, MemoryRecord, SwarmsStore};
use crate::swarms::types::generate_id;
use async_trait::async_trait;
use std::sync::Arc;

/// One retrieved memory hit.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MemoryHit {
    pub memory_id: String,
    pub text: String,
    pub score: f64,
}

/// Retrieval + persistence contract for an agent's long-term memory.
#[async_trait]
pub trait SwarmsMemory: Send + Sync + std::fmt::Debug {
    async fn add(&self, text: &str, metadata: Option<serde_json::Value>) -> Result<String>;
    /// Retrieve the top-`k` relevant rows for `query`.
    async fn search(&self, query: &str, k: usize) -> Result<Vec<MemoryHit>>;
    async fn delete(&self, memory_id: &str) -> Result<()>;
}

/// Store-backed long-term memory scoped to one agent name.
#[derive(Debug, Clone)]
pub struct StoreMemory {
    store: Arc<dyn SwarmsStore>,
    agent_name: String,
}

impl StoreMemory {
    pub fn new(store: Arc<dyn SwarmsStore>, agent_name: impl Into<String>) -> Self {
        Self {
            store,
            agent_name: agent_name.into(),
        }
    }
}

#[async_trait]
impl SwarmsMemory for StoreMemory {
    async fn add(&self, text: &str, metadata: Option<serde_json::Value>) -> Result<String> {
        let memory_id = generate_id("memory");
        self.store
            .put_memory(&MemoryRecord {
                memory_id: memory_id.clone(),
                agent_name: self.agent_name.clone(),
                text: text.to_owned(),
                score: 0.0,
                metadata,
                created_at: now_string(),
            })
            .await?;
        Ok(memory_id)
    }

    async fn search(&self, query: &str, k: usize) -> Result<Vec<MemoryHit>> {
        let hits = self
            .store
            .search_memory(Some(&self.agent_name), query, k)
            .await?;
        Ok(hits
            .into_iter()
            .map(|m| MemoryHit {
                memory_id: m.memory_id,
                text: m.text,
                score: m.score,
            })
            .collect())
    }

    async fn delete(&self, memory_id: &str) -> Result<()> {
        self.store.delete_memory(memory_id).await
    }
}

/// Render hits as the RAG context block prepended to the agent's system prompt.
pub fn render_memory_context(hits: &[MemoryHit]) -> Option<String> {
    if hits.is_empty() {
        return None;
    }
    let lines: Vec<String> = hits
        .iter()
        .map(|h| format!("- {}", h.text))
        .collect();
    Some(format!(
        "Relevant long-term memory (highest confidence first):\n{}",
        lines.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::store::MemorySwarmsStore;
    use std::sync::Arc;

    #[tokio::test]
    async fn store_memory_round_trip() {
        let memory = StoreMemory::new(Arc::new(MemorySwarmsStore::new()), "alpha");
        memory
            .add("the swarm uses surrealdb for persistence", None)
            .await
            .unwrap();
        memory
            .add("fallback models retry on rate limits", None)
            .await
            .unwrap();
        let hits = memory.search("surrealdb persistence", 2).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].text.contains("surrealdb"));
        let ctx = render_memory_context(&hits).unwrap();
        assert!(ctx.starts_with("Relevant long-term memory"));
    }
}
