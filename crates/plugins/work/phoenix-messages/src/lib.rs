//! Phoenix Messages Plugin (`phoenix.messages.core`).
//!
//! Enterprise Multi-Agent Messaging, Real-time Group Chat, Direct Threads, and Reactive Activity Feeds Plugin.

pub mod api;
pub mod domain;
pub mod services;
pub mod storage;

pub use api::create_messages_router;
pub use domain::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct MessagesPlugin {
    manifest: PluginManifest,
    service: Option<Arc<MessagesService>>,
}

impl MessagesPlugin {
    pub const ID: &'static str = "phoenix.messages.core";
    pub const SERVICE: &'static str = "phoenix.messages.service";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("communication", "messaging"));
        manifest.capabilities.extend([
            "messages.groups".into(),
            "messages.direct".into(),
            "messages.reactions".into(),
            "messages.pinning".into(),
            "messages.presence".into(),
            "messages.typing".into(),
            "messages.activity".into(),
        ]);
        manifest.requested_permissions.extend([
            "messages.write".into(),
            "messages.read".into(),
            "tools.register".into(),
            "services.register".into(),
            "routes.register".into(),
        ]);

        Self {
            manifest,
            service: None,
        }
    }

    pub fn with_service(mut self, service: Arc<MessagesService>) -> Self {
        self.service = Some(service);
        self
    }
}

impl Default for MessagesPlugin {
    fn default() -> Self {
        Self::new()
    }
}

struct MessagesRoomTool {
    service: Arc<MessagesService>,
}

#[async_trait]
impl PhoenixTool for MessagesRoomTool {
    fn plugin_id(&self) -> &str {
        MessagesPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "messages_room_manage",
            "Create, list, or delete group chat rooms; read, post, edit, or delete room messages; and send or list direct messages between agents.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list_rooms", "create_room", "delete_room", "list_messages", "post_message", "edit_message", "delete_message", "react_message", "pin_message", "forward_message", "send_dm", "list_dm"]
                    },
                    "room": { "type": "string", "default": "general" },
                    "sender": { "type": "string", "default": "phoenix-agent" },
                    "recipient": { "type": "string" },
                    "target_room": { "type": "string" },
                    "emoji": { "type": "string" },
                    "pinned": { "type": "boolean" },
                    "content": { "type": "string" },
                    "message_id": { "type": "string" },
                    "members": { "type": "array", "items": { "type": "string" } },
                    "limit": { "type": "integer", "default": 20 }
                },
                "required": ["action"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec!["messages".into(), "communication".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("list_rooms");
        let room = arguments["room"].as_str().unwrap_or("general");
        let limit = arguments["limit"].as_u64().unwrap_or(20) as usize;
        match action {
            "list_rooms" => match self.service.list_rooms().await {
                Ok(rooms) => ToolOutput::ok(format!("Found {} group chat rooms", rooms.len()))
                    .with_structured(json!({ "rooms": rooms })),
                Err(err) => ToolOutput::error(format!("Failed to list rooms: {err}")),
            },
            "create_room" => {
                let members: Vec<String> = match arguments.get("members") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect(),
                    _ => Vec::new(),
                };
                match self.service.create_room(room, members).await {
                    Ok(room_obj) => ToolOutput::ok(format!("Created room #{room}"))
                        .with_structured(serde_json::to_value(room_obj).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to create room: {err}")),
                }
            }
            "delete_room" => match self.service.delete_room(room).await {
                Ok(true) => ToolOutput::ok(format!("Deleted room #{room}")),
                Ok(false) => ToolOutput::error(format!("Room #{room} not found")),
                Err(err) => ToolOutput::error(format!("Failed to delete room: {err}")),
            },
            "list_messages" => match self.service.list_messages(room, limit).await {
                Ok(msgs) => ToolOutput::ok(format!("Found {} messages in #{room}", msgs.len()))
                    .with_structured(json!({ "room": room, "messages": msgs })),
                Err(err) => ToolOutput::error(format!("Failed to list messages: {err}")),
            },
            "post_message" => {
                let Some(content) = arguments["content"].as_str() else {
                    return ToolOutput::error("content is required for post_message action");
                };
                let sender = arguments["sender"]
                    .as_str()
                    .unwrap_or("phoenix-agent")
                    .to_string();
                let _ = self.service.create_room(room, vec![sender.clone()]).await;
                match self
                    .service
                    .post_message(
                        room,
                        PostMessageParams {
                            sender,
                            content: content.to_string(),
                            intent: Some("agent_update".into()),
                            reply_to: None,
                        },
                    )
                    .await
                {
                    Ok(msg) => ToolOutput::ok(format!("Posted message {} to #{room}", msg.id))
                        .with_structured(serde_json::to_value(msg).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to post message: {err}")),
                }
            }
            "edit_message" => {
                let Some(message_id) = arguments["message_id"].as_str() else {
                    return ToolOutput::error("message_id is required for edit_message action");
                };
                let Some(content) = arguments["content"].as_str() else {
                    return ToolOutput::error("content is required for edit_message action");
                };
                match self.service.edit_message(room, message_id, content).await {
                    Ok(msg) => ToolOutput::ok(format!("Edited message {} in #{room}", msg.id))
                        .with_structured(serde_json::to_value(msg).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to edit message: {err}")),
                }
            }
            "delete_message" => {
                let Some(message_id) = arguments["message_id"].as_str() else {
                    return ToolOutput::error("message_id is required for delete_message action");
                };
                match self.service.delete_message(room, message_id).await {
                    Ok(true) => {
                        ToolOutput::ok(format!("Deleted message {message_id} from #{room}"))
                    }
                    Ok(false) => {
                        ToolOutput::error(format!("Message {message_id} not found in #{room}"))
                    }
                    Err(err) => ToolOutput::error(format!("Failed to delete message: {err}")),
                }
            }
            "react_message" => {
                let Some(message_id) = arguments["message_id"].as_str() else {
                    return ToolOutput::error("message_id is required for react_message action");
                };
                let Some(emoji) = arguments["emoji"].as_str() else {
                    return ToolOutput::error("emoji is required for react_message action");
                };
                let sender = arguments["sender"]
                    .as_str()
                    .unwrap_or("phoenix-agent")
                    .to_string();
                match self
                    .service
                    .react_to_message(room, message_id, &sender, emoji)
                    .await
                {
                    Ok(msg) => ToolOutput::ok(format!("Reacted to message {} in #{room}", msg.id))
                        .with_structured(serde_json::to_value(msg).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to react to message: {err}")),
                }
            }
            "pin_message" => {
                let Some(message_id) = arguments["message_id"].as_str() else {
                    return ToolOutput::error("message_id is required for pin_message action");
                };
                let pinned = arguments["pinned"].as_bool().unwrap_or(true);
                match self.service.pin_message(room, message_id, pinned).await {
                    Ok(msg) => ToolOutput::ok(format!(
                        "{} message {} in #{room}",
                        if pinned { "Pinned" } else { "Unpinned" },
                        msg.id
                    ))
                    .with_structured(serde_json::to_value(msg).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to pin message: {err}")),
                }
            }
            "forward_message" => {
                let Some(message_id) = arguments["message_id"].as_str() else {
                    return ToolOutput::error("message_id is required for forward_message action");
                };
                let Some(target_room) = arguments["target_room"].as_str() else {
                    return ToolOutput::error("target_room is required for forward_message action");
                };
                let sender = arguments["sender"]
                    .as_str()
                    .unwrap_or("phoenix-agent")
                    .to_string();
                match self
                    .service
                    .forward_message(
                        room,
                        message_id,
                        target_room,
                        &sender,
                        arguments["content"].as_str().map(str::to_string),
                    )
                    .await
                {
                    Ok(msg) => ToolOutput::ok(format!(
                        "Forwarded message {} from #{room} to #{target_room}",
                        msg.id
                    ))
                    .with_structured(serde_json::to_value(msg).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to forward message: {err}")),
                }
            }
            "send_dm" => {
                let Some(recipient) = arguments["recipient"].as_str() else {
                    return ToolOutput::error("recipient is required for send_dm action");
                };
                let Some(content) = arguments["content"].as_str() else {
                    return ToolOutput::error("content is required for send_dm action");
                };
                let sender = arguments["sender"]
                    .as_str()
                    .unwrap_or("phoenix-agent")
                    .to_string();
                match self.service.post_dm(&sender, recipient, content).await {
                    Ok(msg) => ToolOutput::ok(format!("Sent DM to {recipient}"))
                        .with_structured(serde_json::to_value(msg).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to send DM: {err}")),
                }
            }
            "list_dm" => {
                let participant = arguments["recipient"]
                    .as_str()
                    .or_else(|| arguments["sender"].as_str())
                    .unwrap_or("phoenix-agent");
                match self.service.list_dm_threads(participant).await {
                    Ok(threads) => ToolOutput::ok(format!(
                        "Found {} DM threads for {participant}",
                        threads.len()
                    ))
                    .with_structured(json!({ "participant": participant, "threads": threads })),
                    Err(err) => ToolOutput::error(format!("Failed to list DM threads: {err}")),
                }
            }
            other => ToolOutput::error(format!("Unsupported messages action: {other}")),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for MessagesPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        if let Some(service) = &self.service {
            let _ = context.register_service(Self::SERVICE, Arc::clone(service));
            let _ = context.register_tool(Arc::new(MessagesRoomTool {
                service: Arc::clone(service),
            }));
            // The rooms and group-chat HTTP surface is plugin-owned and required; a host that
            // cannot mount it fails this activation instead of hiding the surface.
            context
                .register_required_route(
                    format!("/api/plugins/{}/v1", Self::ID),
                    crate::create_messages_router(Arc::clone(service)),
                )
                .map_err(|error| error.to_string())?;
        }
        tracing::info!(plugin = Self::ID, "Messages plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Messages plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
