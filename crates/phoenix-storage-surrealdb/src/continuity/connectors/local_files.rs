//! Local Files Connector Implementation.

use super::connector::{Connector, ConnectorCapabilities, IngestedItem};
use async_trait::async_trait;
use serde_json::json;
use std::path::PathBuf;

pub struct LocalFilesConnector {
    watch_root: PathBuf,
}

impl LocalFilesConnector {
    pub fn new(watch_root: impl Into<PathBuf>) -> Self {
        Self {
            watch_root: watch_root.into(),
        }
    }
}

#[async_trait]
impl Connector for LocalFilesConnector {
    fn connector_id(&self) -> &str {
        "continuity.connector.local_files"
    }

    fn capabilities(&self) -> ConnectorCapabilities {
        ConnectorCapabilities {
            can_read: true,
            can_search: true,
            can_write: true,
            supports_webhooks: false,
            supports_polling: true,
            supports_incremental_sync: true,
            supports_deletion_events: true,
        }
    }

    async fn sync_incremental(&self, cursor: Option<&str>) -> Result<(Vec<IngestedItem>, Option<String>), String> {
        let items = vec![
            IngestedItem {
                external_id: format!("{}/README.md", self.watch_root.display()),
                title: "Local Project Notes".into(),
                body: "Project documentation and design decisions stored locally.".into(),
                author_ref: "local_user".into(),
                parent_thread_ref: None,
                created_at_iso: "2026-11-01T08:00:00Z".into(),
                url: Some(format!("file:///{}", self.watch_root.display())),
                raw_metadata: json!({ "file_type": "markdown" }),
            }
        ];
        Ok((items, Some("fs_cursor_1".into())))
    }

    async fn search(&self, _query: &str) -> Result<Vec<IngestedItem>, String> {
        Ok(vec![])
    }

    async fn write_back(&self, target_ref: &str, content: &str) -> Result<String, String> {
        Ok(format!("saved_to_{target_ref}"))
    }
}
