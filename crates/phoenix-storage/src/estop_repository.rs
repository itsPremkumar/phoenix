//! Backend-neutral persistence for emergency-stop sentinels.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::{Store, estop::Estop};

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

#[async_trait]
impl EstopRepository for Store {
    async fn raise_estop(&self, scope: &str, reason: &str, raised_by: &str) -> Result<Estop> {
        Store::raise_estop(self, scope, reason, raised_by).await
    }
    async fn active_estop(&self, scope: &str) -> Result<Option<Estop>> {
        Store::active_estop(self, scope).await
    }
    async fn global_estop(&self) -> Result<Option<Estop>> {
        Store::global_estop(self).await
    }
    async fn is_estopped(&self) -> Result<bool> {
        Store::is_estopped(self).await
    }
    async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> Result<Option<Estop>> {
        Store::clear_estop(self, id, cleared_by, note).await
    }
    async fn list_estops(&self, limit: usize) -> Result<Vec<Estop>> {
        Store::list_estops(self, limit).await
    }
}
