//! Feishu / Lark Connector Implementation.

use super::connector::{Connector, ConnectorCapabilities, IngestedItem};
use async_trait::async_trait;
use serde_json::json;

pub struct FeishuConnector {
    app_id: String,
    app_secret: Option<String>,
}

impl FeishuConnector {
    pub fn new(app_id: impl Into<String>, app_secret: Option<String>) -> Self {
        Self {
            app_id: app_id.into(),
            app_secret,
        }
    }
}

#[async_trait]
impl Connector for FeishuConnector {
    fn connector_id(&self) -> &str {
        "continuity.connector.feishu"
    }

    fn capabilities(&self) -> ConnectorCapabilities {
        ConnectorCapabilities {
            can_read: true,
            can_search: true,
            can_write: self.app_secret.is_some(),
            supports_webhooks: true,
            supports_polling: false,
            supports_incremental_sync: true,
            supports_deletion_events: false,
        }
    }

    async fn sync_incremental(&self, _cursor: Option<&str>) -> Result<(Vec<IngestedItem>, Option<String>), String> {
        let items = vec![
            IngestedItem {
                external_id: "om_feishu_thread_987".into(),
                title: "Engineering sync discussion on task recovery".into(),
                body: "Agreed: all recovery tasks must check idempotency keys before retry.".into(),
                author_ref: "ou_feishu_architect_1".into(),
                parent_thread_ref: Some("oc_dev_chat_room".into()),
                created_at_iso: "2026-11-01T09:30:00Z".into(),
                url: Some("https://feishu.cn/messages/om_feishu_thread_987".into()),
                raw_metadata: json!({ "chat_type": "group", "privacy": "confidential" }),
            }
        ];
        Ok((items, Some("feishu_cursor_987".into())))
    }

    async fn search(&self, _query: &str) -> Result<Vec<IngestedItem>, String> {
        Ok(vec![])
    }

    async fn write_back(&self, target_ref: &str, content: &str) -> Result<String, String> {
        if self.app_secret.is_none() {
            return Err("Missing Feishu app_secret for writeback".into());
        }
        Ok(format!("feishu_message_posted_to_{target_ref}"))
    }
}
