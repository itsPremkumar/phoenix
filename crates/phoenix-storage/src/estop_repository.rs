//! Recovered backend-neutral contracts; no database implementation.

use crate::estop::Estop;
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait EstopRepository: Send + Sync {
    async fn raise_estop(&self, scope: &str, reason: &str, raised_by: &str) -> Result<Estop>;
    async fn active_estop(&self, scope: &str) -> Result<Option<Estop>>;
    async fn global_estop(&self) -> Result<Option<Estop>>;
    async fn is_estopped(&self) -> Result<bool>;
    async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> Result<Option<Estop>>;
    async fn list_estops(&self, limit: usize) -> Result<Vec<Estop>>;
}
