//! Backend-neutral access to conversation discovery, scroll, read and browse.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::{SearchQuery, SearchResults, Store};

#[async_trait]
pub trait SessionSearchRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSearchRepository>;

    async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults>;
}

#[async_trait]
impl SessionSearchRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSearchRepository> {
        Arc::new(ScopedSessionSearchRepository {
            store: self.clone(),
            owner_id: owner_id.to_owned(),
        })
    }

    async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults> {
        Store::search_sessions(self, request).await
    }
}

struct ScopedSessionSearchRepository {
    store: Store,
    owner_id: String,
}

#[async_trait]
impl SessionSearchRepository for ScopedSessionSearchRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSearchRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_owned(),
        })
    }

    async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults> {
        self.store
            .search_sessions_for_owner(request, &self.owner_id)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConversationRepository, MessageRow};
    use serde_json::json;

    #[tokio::test]
    async fn scoped_sqlite_search_only_returns_the_owners_threads() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let owner_a = ConversationRepository::scoped_to(&store, "owner-a");
        let owner_b = ConversationRepository::scoped_to(&store, "owner-b");
        let thread_a = phoenix_core::ThreadId::new();
        let thread_b = phoenix_core::ThreadId::new();

        owner_a
            .create_thread(thread_a, Some("owner a"), None)
            .await
            .unwrap();
        owner_b
            .create_thread(thread_b, Some("owner b"), None)
            .await
            .unwrap();
        for (thread, id) in [(thread_a, "a"), (thread_b, "b")] {
            store
                .insert_message(&MessageRow {
                    id: id.into(),
                    thread_id: thread.to_string(),
                    role: "user".into(),
                    parts: json!([{"type":"text","text":"shared query"}]).to_string(),
                    tool_calls: None,
                    tool_call_id: None,
                    name: None,
                    created_at: "2026-01-01T00:00:00Z".into(),
                    run_id: None,
                })
                .await
                .unwrap();
        }

        let search_a = SessionSearchRepository::scoped_to(&store, "owner-a");
        let results = search_a
            .search_sessions(&SearchQuery {
                query: Some("shared".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(results.hits.len(), 1);
        assert_eq!(results.hits[0].thread_id, thread_a.to_string());
        assert_eq!(results.sessions.len(), 1);
        assert_eq!(results.sessions[0].thread_id, thread_a.to_string());

        let foreign_read = search_a
            .search_sessions(&SearchQuery {
                session_id: Some(thread_b.to_string()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(foreign_read.hits.is_empty());
        assert!(foreign_read.sessions.is_empty());
        let foreign_scroll = search_a
            .search_sessions(&SearchQuery {
                session_id: Some(thread_b.to_string()),
                around_message_id: Some("b".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(foreign_scroll.hits.is_empty());
        assert!(foreign_scroll.sessions.is_empty());

        let search_b = SessionSearchRepository::scoped_to(&store, "owner-b");
        let browse = search_b
            .search_sessions(&SearchQuery::default())
            .await
            .unwrap();
        assert_eq!(browse.sessions.len(), 1);
        assert_eq!(browse.sessions[0].thread_id, thread_b.to_string());
    }
}
