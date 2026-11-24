use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorCapabilities {
    pub can_read: bool,
    pub can_search: bool,
    pub can_write: bool,
    pub supports_webhooks: bool,
    pub supports_polling: bool,
    pub supports_incremental_sync: bool,
    pub supports_deletion_events: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestedItem {
    pub external_id: String,
    pub title: String,
    pub body: String,
    pub author_ref: String,
    pub parent_thread_ref: Option<String>,
    pub created_at_iso: String,
    pub url: Option<String>,
    pub raw_metadata: Value,
}

#[async_trait]
pub trait Connector: Send + Sync {
    fn connector_id(&self) -> &str;

    fn capabilities(&self) -> ConnectorCapabilities;

    async fn sync_incremental(
        &self,
        cursor: Option<&str>,
    ) -> Result<(Vec<IngestedItem>, Option<String>), String>;

    async fn search(&self, query: &str) -> Result<Vec<IngestedItem>, String>;

    async fn write_back(&self, target_ref: &str, content: &str) -> Result<String, String>;
}
