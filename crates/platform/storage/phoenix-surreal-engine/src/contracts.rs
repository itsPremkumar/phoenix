//! Small shared contracts that the engine itself implements/uses.
//! They live here so `connection/mod.rs` has no dependency on domain crates.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait StorageHealthRepository: Send + Sync {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn StorageHealthRepository>;
    async fn health_check(&self) -> Result<()>;
}

pub const LOCAL_OWNER_SCOPE: &str = "local-user";
