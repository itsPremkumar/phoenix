//! Core bot entity, identity, lifecycle state, and patch requests.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotState {
    Active,
    Paused,
    Suspended,
    Archived,
    Dead,
}

impl BotState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Suspended => "suspended",
            Self::Archived => "archived",
            Self::Dead => "dead",
        }
    }

    pub fn is_dispatchable(&self) -> bool {
        matches!(self, Self::Active)
    }
}

impl Default for BotState {
    fn default() -> Self {
        Self::Active
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotProfile {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub role: String,
    pub state: BotState,
    pub status: String,
    pub alive: bool,
    pub model: String,
    pub soul: String,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BotPatch {
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub model: Option<String>,
    pub soul: Option<String>,
    pub department: Option<String>,
    pub capabilities: Option<Vec<String>>,
    pub toolsets: Option<Vec<String>>,
    pub skills: Option<Vec<String>>,
    pub budget: Option<serde_json::Value>,
    pub max_concurrency: Option<u32>,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotTransitionRequest {
    pub target_state: BotState,
    pub reason: Option<String>,
}
