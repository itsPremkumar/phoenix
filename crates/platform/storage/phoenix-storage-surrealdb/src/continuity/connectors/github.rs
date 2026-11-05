//! GitHub Connector Implementation.

use super::connector::{Connector, ConnectorCapabilities, IngestedItem};
use async_trait::async_trait;
use serde_json::json;

pub struct GitHubConnector {
    repo_owner: String,
    repo_name: String,
    token: Option<String>,
}

impl GitHubConnector {
    pub fn new(
        repo_owner: impl Into<String>,
        repo_name: impl Into<String>,
        token: Option<String>,
    ) -> Self {
        Self {
            repo_owner: repo_owner.into(),
            repo_name: repo_name.into(),
            token,
        }
    }
}

#[async_trait]
impl Connector for GitHubConnector {
    fn connector_id(&self) -> &str {
        "continuity.connector.github"
    }

    fn capabilities(&self) -> ConnectorCapabilities {
        ConnectorCapabilities {
            can_read: true,
            can_search: true,
            can_write: self.token.is_some(),
            supports_webhooks: true,
            supports_polling: true,
            supports_incremental_sync: true,
            supports_deletion_events: true,
        }
    }

    async fn sync_incremental(
        &self,
        cursor: Option<&str>,
    ) -> Result<(Vec<IngestedItem>, Option<String>), String> {
        let dummy_items = vec![IngestedItem {
            external_id: format!("{}/{}/issues/42", self.repo_owner, self.repo_name),
            title: "Refactor task scheduler for bounded Rayon pool".into(),
            body: "Current scheduler spawns unbounded threads. Need to cap CPU threads.".into(),
            author_ref: "octocat".into(),
            parent_thread_ref: None,
            created_at_iso: "2026-11-01T10:00:00Z".into(),
            url: Some(format!(
                "https://github.com/{}/{}/issues/42",
                self.repo_owner, self.repo_name
            )),
            raw_metadata: json!({ "state": "open", "labels": ["performance"] }),
        }];
        let next_cursor = Some("cursor_sha_20261101".to_string());
        Ok((dummy_items, next_cursor))
    }

    async fn search(&self, query: &str) -> Result<Vec<IngestedItem>, String> {
        Ok(vec![])
    }

    async fn write_back(&self, target_ref: &str, content: &str) -> Result<String, String> {
        if self.token.is_none() {
            return Err("Missing GitHub token for write operations".into());
        }
        Ok(format!("comment_created_on_{target_ref}"))
    }
}
