//! Core bot entity, identity, lifecycle state, and patch requests.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The lifecycle state of a bot profile.
///
/// The state machine has one owner: `phoenix-core`, next to `SwarmState`,
/// because the storage layer validates transitions against it. This crate
/// re-exports it, so `phoenix_bot::BotState` is that type and not a second one.
///
/// Two things a reader used to find here are elsewhere, and each is where it
/// belongs:
///
/// * **Pausing** is a flag on the profile — [`BotProfile::paused`],
///   `paused_at` and `paused_reason` — not a lifecycle state. A paused bot is
///   still `active`, and it can be resumed.
/// * **Death** is a health fact — the heartbeat liveness of the fleet — not a
///   lifecycle state. A bot whose heartbeat stopped is dead whatever its state
///   says.
pub use phoenix_core::BotState;

/// A change to a bot profile.
///
/// The patch is declared once, in the kernel, because the plugin, the storage
/// layer and the API all speak it.
pub use phoenix_core::BotPatch;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BotProfile {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub role: String,
    pub state: BotState,
    pub status: String,
    pub alive: bool,
    pub model: Option<String>,
    pub soul: Option<String>,
    pub department: String,
    pub capabilities: Vec<String>,
    pub toolsets: Vec<String>,
    pub skills: Vec<String>,
    pub budget: Option<serde_json::Value>,
    pub max_concurrency: u32,
    pub paused: bool,
    pub paused_reason: Option<String>,
    pub paused_at: Option<DateTime<Utc>>,
    pub dispatchable: bool,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
    pub heartbeat_task_id: Option<String>,
    pub heartbeat_details: Option<String>,
    pub version: i64,
    pub metadata: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_active: DateTime<Utc>,
    pub archived_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotTransitionRequest {
    pub target_state: BotState,
    pub reason: Option<String>,
}

impl BotProfile {
    /// The bot's declared memory scope.
    ///
    /// A bot that has not been given a partition of its own reads and writes
    /// the owner's memory, so the default is the workspace.
    pub fn memory_scope(&self) -> String {
        self.metadata_string("memory_scope")
            .unwrap_or_else(|| "workspace".to_string())
    }

    /// The MCP servers the bot declared.
    pub fn mcp_servers(&self) -> Vec<String> {
        let Some(metadata) = self.metadata.as_ref() else {
            return Vec::new();
        };
        metadata
            .get("mcp_servers")
            .and_then(|value| value.as_array())
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The bot's custom-agent metadata, if it has any.
    ///
    /// The custom-agent block is where a bot keeps the settings that are about
    /// *how it runs* rather than what it is: its subagents, its model
    /// settings, whether it may use every skill.
    pub fn custom_agent(&self) -> Option<&serde_json::Value> {
        self.metadata
            .as_ref()
            .and_then(|metadata| metadata.get("phoenix_custom_agent"))
    }

    /// A string the profile's metadata carries.
    fn metadata_string(&self, key: &str) -> Option<String> {
        self.metadata
            .as_ref()
            .and_then(|metadata| metadata.get(key))
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    }
}
