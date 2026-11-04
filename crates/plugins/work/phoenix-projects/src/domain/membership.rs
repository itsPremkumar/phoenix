//! Project membership and bot workforce presence.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberRole {
    Lead,
    Worker,
    Reviewer,
    Observer,
}

impl MemberRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Worker => "worker",
            Self::Reviewer => "reviewer",
            Self::Observer => "observer",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "lead" | "architect" | "lead_agent" => Self::Lead,
            "reviewer" | "tester" | "qa" => Self::Reviewer,
            "observer" | "spectator" => Self::Observer,
            _ => Self::Worker,
        }
    }
}

impl Default for MemberRole {
    fn default() -> Self {
        Self::Worker
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceStatus {
    Active,
    Idle,
    Working,
    Blocked,
    Offline,
}

impl PresenceStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Offline => "offline",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "idle" => Self::Idle,
            "working" | "in_progress" => Self::Working,
            "blocked" => Self::Blocked,
            "offline" => Self::Offline,
            _ => Self::Active,
        }
    }
}

impl Default for PresenceStatus {
    fn default() -> Self {
        Self::Active
    }
}

/// A bot membership row in a project crew.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMember {
    pub project_id: String,
    pub bot_name: String,
    pub role_in_project: String,
    pub status: PresenceStatus,
    pub current_task_id: Option<String>,
    pub blocked_reason: Option<String>,
    pub joined_at: DateTime<Utc>,
    pub last_heartbeat_at: DateTime<Utc>,
}

impl ProjectMember {
    pub fn new(
        project_id: impl Into<String>,
        bot_name: impl Into<String>,
        role: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            project_id: project_id.into(),
            bot_name: bot_name.into(),
            role_in_project: role.into(),
            status: PresenceStatus::Active,
            current_task_id: None,
            blocked_reason: None,
            joined_at: now,
            last_heartbeat_at: now,
        }
    }

    pub fn heartbeat(
        &mut self,
        status: Option<&str>,
        current_task_id: Option<String>,
        blocked_reason: Option<String>,
    ) {
        self.last_heartbeat_at = Utc::now();
        if let Some(st) = status {
            self.status = PresenceStatus::parse(st);
        }
        if current_task_id.is_some() {
            self.current_task_id = current_task_id;
        }
        if blocked_reason.is_some() {
            self.blocked_reason = blocked_reason;
        }
    }
}
