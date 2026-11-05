//! Feishu / Lark Event Stream Adapter, Interactive Cards, and Message Parsing.

use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tracing::info;

use crate::engine::coordinator::SuperagentCoordinator;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeishuConfig {
    pub app_id: String,
    pub app_secret: String,
    pub bot_name: String,
    pub verification_token: Option<String>,
    pub encrypt_key: Option<String>,
}

impl Default for FeishuConfig {
    fn default() -> Self {
        Self {
            app_id: String::new(),
            app_secret: String::new(),
            bot_name: "PhoenixSuperagent".into(),
            verification_token: None,
            encrypt_key: None,
        }
    }
}

pub struct FeishuSource {
    config: FeishuConfig,
    #[allow(dead_code)]
    client: reqwest::Client,
    coordinator: Arc<SuperagentCoordinator>,
}

impl FeishuSource {
    pub fn new(config: FeishuConfig, coordinator: Arc<SuperagentCoordinator>) -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        let client = reqwest::Client::builder()
            .default_headers(headers)
            .build()
            .unwrap_or_default();

        Self {
            config,
            client,
            coordinator,
        }
    }

    /// Handles incoming Feishu webhook event callbacks (`im.message.receive_v1`, card clicks).
    pub async fn handle_event(&self, event_json: &Value) -> Result<Option<String>, String> {
        // 1. URL Verification Challenge
        if let Some(challenge) = event_json.get("challenge").and_then(|c| c.as_str()) {
            info!("responding to Feishu URL verification challenge");
            return Ok(Some(json!({ "challenge": challenge }).to_string()));
        }

        let header = &event_json["header"];
        let event_type = header["event_type"].as_str().unwrap_or_default();

        if event_type == "im.message.receive_v1" {
            let event = &event_json["event"];
            let message = &event["message"];
            let message_id = message["message_id"].as_str().unwrap_or_default();
            let chat_id = message["chat_id"].as_str().unwrap_or_default();
            let thread_id = message["root_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(chat_id);
            let sender = &event["sender"]["sender_id"]["open_id"]
                .as_str()
                .unwrap_or("unknown");
            let sender_type = event["sender"]["sender_type"].as_str().unwrap_or("user");
            let is_bot = sender_type == "bot";

            let content_str = message["content"].as_str().unwrap_or("{}");
            let parsed_content: Value = serde_json::from_str(content_str).unwrap_or_default();
            let _text = parsed_content["text"].as_str().unwrap_or_default();

            // Detect @mentions of bot
            let mentions = message["mentions"].as_array();
            let mut addresses_agent = false;
            if let Some(mention_list) = mentions {
                for m in mention_list {
                    if m["name"].as_str().unwrap_or_default() == self.config.bot_name {
                        addresses_agent = true;
                        break;
                    }
                }
            }

            let external_thread = format!("feishu:{thread_id}");
            let external_event = format!("feishu_msg:{message_id}");

            info!(message_id = %message_id, chat_id = %chat_id, "ingesting Feishu message");

            return self
                .coordinator
                .process_event(
                    "feishu",
                    &external_thread,
                    &external_event,
                    sender,
                    sender,
                    is_bot,
                    addresses_agent,
                    parsed_content,
                    Some(format!("Feishu Chat {}", &chat_id[..6.min(chat_id.len())])),
                )
                .await;
        }

        Ok(None)
    }

    /// Renders an interactive Feishu Card with title, markdown body, and action buttons.
    pub fn build_interactive_card(
        title: &str,
        content_markdown: &str,
        actions: &[(String, String)], // (label, action_value)
    ) -> Value {
        let mut elements = vec![
            json!({
                "tag": "div",
                "text": {
                    "tag": "lark_md",
                    "content": content_markdown
                }
            }),
            json!({ "tag": "hr" }),
        ];

        if !actions.is_empty() {
            let mut action_elements = Vec::new();
            for (label, value) in actions {
                action_elements.push(json!({
                    "tag": "button",
                    "text": {
                        "tag": "plain_text",
                        "content": label
                    },
                    "type": "primary",
                    "value": { "action": value }
                }));
            }

            elements.push(json!({
                "tag": "action",
                "actions": action_elements
            }));
        }

        json!({
            "config": { "wide_screen_mode": true },
            "header": {
                "title": { "tag": "plain_text", "content": title },
                "template": "blue"
            },
            "elements": elements
        })
    }
}
