//! Primary datastore readiness contract used by application services.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait StorageHealthRepository: Send + Sync {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn StorageHealthRepository>;
    async fn health_check(&self) -> Result<()>;
}
