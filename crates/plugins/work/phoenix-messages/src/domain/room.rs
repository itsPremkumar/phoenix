use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomStatus {
    Active,
    Archived,
    Paused,
}

impl RoomStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
            Self::Paused => "paused",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_lowercase().as_str() {
            "archived" => Self::Archived,
            "paused" => Self::Paused,
            _ => Self::Active,
        }
    }
}

impl Default for RoomStatus {
    fn default() -> Self {
        Self::Active
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomMode {
    Mention,
    Moderated,
    Quorum,
    Parallel,
    RoundRobin,
}

impl RoomMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mention => "mention",
            Self::Moderated => "moderated",
            Self::Quorum => "quorum",
            Self::Parallel => "parallel",
            Self::RoundRobin => "round_robin",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_lowercase().as_str() {
            "moderated" => Self::Moderated,
            "quorum" => Self::Quorum,
            "parallel" => Self::Parallel,
            "round_robin" => Self::RoundRobin,
            _ => Self::Mention,
        }
    }
}

impl Default for RoomMode {
    fn default() -> Self {
        Self::Mention
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupRoom {
    pub name: String,
    pub members: Vec<String>,
    /// Member -> role, read from the room's member rows. The member rows are
    /// the source of truth; this view never rewrites them.
    #[serde(default)]
    pub roles: BTreeMap<String, String>,
    pub status: RoomStatus,
    pub mode: RoomMode,
    pub category: Option<String>,
    pub description: Option<String>,
    pub parent_room: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl GroupRoom {
    pub fn new(name: impl Into<String>, members: Vec<String>) -> Self {
        let now = Utc::now();
        Self {
            name: name.into(),
            members,
            roles: BTreeMap::new(),
            status: RoomStatus::Active,
            mode: RoomMode::Mention,
            category: Some("general".into()),
            description: None,
            parent_room: None,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn add_member(&mut self, bot: impl Into<String>) {
        let b = bot.into();
        if !self.members.contains(&b) {
            self.members.push(b);
            self.updated_at = Utc::now();
        }
    }

    pub fn remove_member(&mut self, bot: &str) {
        self.members.retain(|m| m != bot);
        self.updated_at = Utc::now();
    }
}
