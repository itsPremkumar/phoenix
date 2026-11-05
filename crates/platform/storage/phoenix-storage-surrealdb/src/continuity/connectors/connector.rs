//! Abstract Connector Trait.
//!
//! Connectors provide bi-directional sync, webhooks, search, and cursor-based
//! incremental event replay for external productivity systems.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Declared capabilities of a platform connector.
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

/// Ingested content item from a third-party source.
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
    /// Unique identifier of this connector instance (e.g. "continuity.connector.github")
    fn connector_id(&self) -> &str;

    /// Declared capabilities
    fn capabilities(&self) -> ConnectorCapabilities;

    /// Sync cursor: fetches items newer than the cursor
    async fn sync_incremental(
        &self,
        cursor: Option<&str>,
    ) -> Result<(Vec<IngestedItem>, Option<String>), String>;

    /// Searches items in the external system
    async fn search(&self, query: &str) -> Result<Vec<IngestedItem>, String>;

    /// Writes an item or comment back to the external system (if can_write is true)
    async fn write_back(&self, target_ref: &str, content: &str) -> Result<String, String>;
}
