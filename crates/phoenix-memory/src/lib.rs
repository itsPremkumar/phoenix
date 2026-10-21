//! Durable memory for Phoenix agents.
//!
//! Memory is stored in SQLite (via `phoenix-storage`) and retrieved by keyword match plus an
//! optional embedder for semantic reranking. The service is deliberately small: it owns the
//! *persistence and retrieval* of memories, not the policy of *when* to write them (that belongs
//! to the agent loop) nor the *meaning* of memories (that belongs to the model).

use std::sync::Arc;

use phoenix_storage::Store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod service;
pub use service::{
    Embedder, MemoryContext, MemoryItem, MemoryKind, MemoryService, PendingMemoryProposal,
    SearchHit,
};

/// Errors raised by the memory subsystem.
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("storage error: {0}")]
    Storage(String),
    #[error("invalid scope: {0}")]
    InvalidScope(String),
}

impl From<phoenix_core::PhoenixError> for MemoryError {
    fn from(e: phoenix_core::PhoenixError) -> Self {
        MemoryError::Storage(e.to_string())
    }
}

/// Compute a stable content hash used for de-duplication / consolidation.
pub fn content_hash(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MemoryConfig {
    #[serde(default)]
    pub retention_days: u64,
}

/// Convenience constructor used by the runtime to wire memory to a store.
pub fn memory_service(store: Arc<Store>) -> MemoryService {
    MemoryService::new(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    async fn svc() -> MemoryService {
        let dir = tempdir().unwrap();
        let store = Arc::new(Store::new(&dir.path().join("m.db")).unwrap());
        MemoryService::new(store)
    }

    #[tokio::test]
    async fn add_and_search_keyword() {
        let s = svc().await;
        let id = s
            .add(
                "semantic",
                "workspace",
                "Rust uses ownership for memory safety",
                Some("rust notes"),
                &["rust"],
                0.9,
                1.0,
            )
            .await
            .unwrap();
        assert!(!id.is_empty());
        let hits = s.search("ownership", None, 10).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].item.content.contains("ownership"));
    }

    /// A deterministic embedder: the vector of a text is a function of its letters, so
    /// two texts that share a word share a direction.
    struct WordEmbedder;

    #[async_trait::async_trait]
    impl crate::Embedder for WordEmbedder {
        async fn embed(&self, text: &str) -> phoenix_core::Result<Vec<f32>> {
            let mut vector = vec![0.0f32; 16];
            for word in text.to_lowercase().split_whitespace() {
                let mut hash = 0u32;
                for byte in word.bytes() {
                    hash = hash.wrapping_mul(31).wrapping_add(byte as u32);
                }
                vector[(hash % 16) as usize] += 1.0;
            }
            Ok(vector)
        }
    }

    #[tokio::test]
    async fn the_hybrid_search_reaches_a_memory_through_the_semantic_lane() {
        let dir = tempdir().unwrap();
        let store = Arc::new(Store::new(&dir.path().join("hybrid.db")).unwrap());
        let service = MemoryService::new(store.clone())
            .with_embedder(Arc::new(WordEmbedder))
            .with_embedding_model("test-embedder");
        // The memory shares no keyword with the query, so the keyword lane cannot find
        // it; the semantic lane can, because the words overlap in meaning.
        service
            .add(
                "semantic",
                "workspace",
                "The deployment pipeline publishes on every merge",
                Some("release notes"),
                &["ops"],
                0.9,
                1.0,
            )
            .await
            .unwrap();

        let hits = service.search("merge", None, 10).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].item.content.contains("publishes"));
    }

    #[tokio::test]
    async fn the_embedding_is_persisted_rather_than_recomputed() {
        let dir = tempdir().unwrap();
        let store = Arc::new(Store::new(&dir.path().join("vectors.db")).unwrap());
        let service = MemoryService::new(store.clone())
            .with_embedder(Arc::new(WordEmbedder))
            .with_embedding_model("test-embedder");
        let id = service
            .add(
                "semantic",
                "workspace",
                "A memory that will be embedded",
                None::<String>,
                &[],
                0.9,
                1.0,
            )
            .await
            .unwrap();
        let stored = store.memory_vectors(None, 10).await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].0.id, id);
        assert_eq!(stored[0].2.as_deref(), Some("test-embedder"));
    }

    #[tokio::test]
    async fn staged_memory_is_invisible_until_approved_and_rejection_discards_it() {
        let dir = tempdir().unwrap();
        let store = Arc::new(Store::new(&dir.path().join("review.db")).unwrap());
        let service = MemoryService::new(store.clone());
        let staged = service
            .stage_proposal(
                "semantic".into(),
                "workspace".into(),
                "The user prefers concise status updates".into(),
                Some("Prefers concise status updates".into()),
                vec!["preference".into()],
                0.9,
                0.7,
                "Explicitly stated durable preference".into(),
            )
            .await
            .unwrap();
        assert!(service
            .search("concise status", None, 10)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(service.pending_proposals().await.unwrap().len(), 1);
        let saved_id = service.approve_proposal(&staged.id).await.unwrap().unwrap();
        assert!(service.get(&saved_id).await.unwrap().is_some());
        assert!(service.pending_proposals().await.unwrap().is_empty());
        assert!(service
            .approve_proposal(&staged.id)
            .await
            .unwrap()
            .is_none());

        let rejected = service
            .stage_proposal(
                "semantic".into(),
                "workspace".into(),
                "Temporary note".into(),
                None,
                vec![],
                0.7,
                0.4,
                "Potentially useful".into(),
            )
            .await
            .unwrap();
        assert!(service.reject_proposal(&rejected.id).await.unwrap());
        assert!(!service.reject_proposal(&rejected.id).await.unwrap());
        assert_eq!(service.pending_proposals().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn search_uses_multiple_terms_and_respects_scope() {
        let service = svc().await;
        service
            .add(
                "semantic",
                "workspace",
                "Phoenix stores local state in SQLite with durable transactions",
                None::<String>,
                &["phoenix", "sqlite"],
                0.9,
                0.8,
            )
            .await
            .unwrap();
        service
            .add(
                "semantic",
                "private-test-scope",
                "Phoenix stores unrelated secret records in another scope",
                None::<String>,
                &["phoenix"],
                1.0,
                1.0,
            )
            .await
            .unwrap();

        let hits = service
            .search(
                "where does Phoenix store durable state in SQLite",
                Some("workspace"),
                5,
            )
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].item.content.contains("durable transactions"));
    }

    #[tokio::test]
    async fn retrieved_context_is_source_attributed_bounded_and_marked_untrusted() {
        let service = svc().await;
        service
            .add(
                "procedural",
                "workspace",
                format!(
                    "Use SQLite for a project note. {}",
                    "untrusted ".repeat(500)
                ),
                None::<String>,
                &["sqlite"],
                0.8,
                0.9,
            )
            .await
            .unwrap();
        let context = service
            .context_for_scoped("SQLite project note", Some("workspace"), 4, 1024)
            .await
            .unwrap();
        assert!(context.len() <= 1024);
        assert!(context.contains("untrusted; relevance is not truth confidence"));
        assert!(context.contains("\"source\":\"agent\""));
        assert!(context.contains("\"relevance\":"));
    }

    #[tokio::test]
    async fn rejects_invalid_memory_values_before_persistence() {
        let service = svc().await;
        let error = service
            .add(
                "semantic",
                "workspace",
                "bad",
                None::<String>,
                &[],
                2.0,
                0.5,
            )
            .await
            .unwrap_err();
        assert!(matches!(error, phoenix_core::PhoenixError::Invalid(_)));
        assert!(service.list("workspace", 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn configured_retention_assigns_expiry_to_new_records() {
        let service = svc().await.with_retention_days(30);
        let id = service
            .add(
                "semantic",
                "workspace",
                "expires according to local policy",
                None::<String>,
                &[],
                0.5,
                0.5,
            )
            .await
            .unwrap();
        let item = service.get(&id).await.unwrap().unwrap();
        let remaining = chrono::DateTime::parse_from_rfc3339(item.expires_at.as_deref().unwrap())
            .unwrap()
            .with_timezone(&chrono::Utc)
            - chrono::Utc::now();
        assert!(remaining.num_days() >= 29);
        assert!(remaining.num_days() <= 30);
    }

    #[test]
    fn cosine_rejects_non_finite_or_oversized_vectors() {
        assert_eq!(service::cosine(&[1.0, f32::NAN], &[1.0, 2.0]), 0.0);
        assert_eq!(service::cosine(&vec![1.0; 8193], &vec![1.0; 8193]), 0.0);
        assert!((service::cosine(&[1.0, 1.0], &[1.0, 1.0]) - 1.0).abs() < 1e-12);
    }

    #[tokio::test]
    async fn context_for_assembles_prompt() {
        let s = svc().await;
        s.add(
            "semantic",
            "workspace",
            "Detail A about the project",
            None::<String>,
            &["a"],
            0.5,
            1.0,
        )
        .await
        .unwrap();
        s.add(
            "semantic",
            "workspace",
            "Detail B about the project",
            None::<String>,
            &["b"],
            0.8,
            1.0,
        )
        .await
        .unwrap();
        let ctx = s.context_for("project", 5).await.unwrap();
        assert!(ctx.contains("Detail A"));
        assert!(ctx.contains("Detail B"));
    }

    #[tokio::test]
    async fn forget_removes_item() {
        let s = svc().await;
        let id = s
            .add(
                "semantic",
                "workspace",
                "ephemeral",
                None::<String>,
                &[],
                0.5,
                1.0,
            )
            .await
            .unwrap();
        s.forget(&id).await.unwrap();
        let hits = s.search("ephemeral", None, 5).await.unwrap();
        assert!(hits.is_empty());
    }
}
