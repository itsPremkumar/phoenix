use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use phoenix_core::BotState;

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
    /// The scope declaration the profile carries, if any.
    pub fn declared_memory_scope(&self) -> Option<String> {
        self.metadata_string("memory_scope")
    }

    /// The effective declaration: the profile's own, or the private default
    /// (`bot`) that [`crate::scope::BotMemoryScope::scope_key`] expands with
    /// this bot's id. It is never the operator's workspace scope unless the
    /// profile explicitly says so.
    pub fn memory_scope(&self) -> String {
        self.declared_memory_scope()
            .unwrap_or_else(|| crate::scope::BotMemoryScope::DEFAULT_DECLARED.to_string())
    }

    /// The effective memory scope of this bot, resolved to its storage key.
    pub fn memory_scope_key(&self) -> String {
        crate::scope::BotMemoryScope::parse(&self.memory_scope()).scope_key(&self.id)
    }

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

    pub fn custom_agent(&self) -> Option<&serde_json::Value> {
        self.metadata
            .as_ref()
            .and_then(|metadata| metadata.get("phoenix_custom_agent"))
    }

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

/// Refuse a patch the store cannot accept.
///
/// One validator for both callers: the service refuses it before writing and
/// the API route maps the same refusal to 400 instead of blaming the store.
pub fn validate_bot_patch(patch: &BotPatch) -> Result<(), String> {
    if let Some(budget) = patch.budget.as_ref() {
        if budget.is_unlimited() {
            return Err("a bot budget must set at least one limit".into());
        }
    }
    Ok(())
}
