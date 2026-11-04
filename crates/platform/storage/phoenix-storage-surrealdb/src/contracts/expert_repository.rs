//! Ordered installation expert catalog and one-time initialization contract.

use async_trait::async_trait;
use phoenix_core::Result;

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct ExpertCatalogRow {
    pub id: String,
    pub name: String,
    pub domain: String,
    pub strengths: Vec<String>,
    pub priority: u8,
    pub enabled: bool,
    pub ordinal: u32,
}

#[async_trait]
pub trait ExpertRepository: Send + Sync {
    async fn initialize_experts(&self, defaults: &[ExpertCatalogRow]) -> Result<()>;
    async fn list_experts(&self) -> Result<Vec<ExpertCatalogRow>>;
    async fn upsert_expert(&self, expert: &ExpertCatalogRow) -> Result<()>;
    async fn remove_expert(&self, id: &str) -> Result<bool>;
}
