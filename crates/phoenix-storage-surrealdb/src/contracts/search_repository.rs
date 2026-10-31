//! Owner-scoped transcript search and session discovery repository contract.

use crate::{SearchQuery, SearchResults};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait SessionSearchRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSearchRepository>;
    async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults>;
}
