//! Backend-neutral database health checks used by API probes and startup validation.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::Store;

#[async_trait]
pub trait StorageHealthRepository: Send + Sync {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn StorageHealthRepository>;

    async fn health_check(&self) -> Result<()>;
}

#[async_trait]
impl StorageHealthRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn StorageHealthRepository> {
        Arc::new(self.clone())
    }

    async fn health_check(&self) -> Result<()> {
        Store::health_check(self).await
    }
}
