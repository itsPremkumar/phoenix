//! Small shared contracts that the engine itself implements/uses.
//! They live here so `connection/mod.rs` has no dependency on domain crates.

use async_trait::async_trait;
use phoenix_core::Result;
use std::{sync::Arc, time::Duration};

#[async_trait]
pub trait StorageHealthRepository: Send + Sync {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn StorageHealthRepository>;
    async fn health_check(&self) -> Result<()>;
    async fn health_check_with_timeout(&self, _timeout: Duration) -> Result<()> {
        self.health_check().await
    }
}

pub const LOCAL_OWNER_SCOPE: &str = "local-user";
