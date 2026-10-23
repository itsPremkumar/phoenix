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
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn SessionSearchRepository> {
        Arc::new(self.clone())
    }

    async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults> {
        Store::search_sessions(self, request).await
    }
}
