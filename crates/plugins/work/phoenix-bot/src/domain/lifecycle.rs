use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::bot::BotProfile;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewBot {
    pub name: String,
    pub display_name: Option<String>,
    pub role: String,
    pub soul: Option<String>,
    pub model: Option<String>,
    pub department: Option<String>,
    pub capabilities: Vec<String>,
    pub toolsets: Vec<String>,
    pub skills: Vec<String>,
    pub budget: Option<phoenix_core::Budget>,
    pub max_concurrency: u32,
    pub metadata: Option<serde_json::Value>,
    pub actor: String,
}

impl NewBot {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a bot must have a name".into());
        }
        if self.role.trim().is_empty() {
            return Err("a bot must have a role".into());
        }
        if self.actor.trim().is_empty() {
            return Err("a bot must have an actor".into());
        }
        if let Some(budget) = self.budget.as_ref() {
            if budget.is_unlimited() {
                return Err("a bot budget must set at least one limit".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotEvent {
    pub id: String,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BotModelConfig {
    pub bot_name: String,
    pub model: String,
    pub provider: Option<String>,
    pub params: serde_json::Value,
}

impl BotModelConfig {
    pub fn is_empty(&self) -> bool {
        self.model.trim().is_empty() && self.params.is_null()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotSummary {
    pub profile: BotProfile,
    pub model: Option<String>,
    pub model_source: String,
    pub memory_scope: String,
    pub dispatchable: bool,
}
