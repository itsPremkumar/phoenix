use std::collections::BTreeMap;

use phoenix_core::ThreadId;
use serde::{Deserialize, Serialize};

use crate::automations::schedule::Schedule;

pub const MAX_NAME_BYTES: usize = 120;
pub const MAX_PAYLOAD_TEXT_BYTES: usize = 32 * 1024;
pub const MAX_ARGV_ENTRIES: usize = 64;
pub const MAX_ARGV_ENTRY_BYTES: usize = 4096;
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;
pub const MAX_COMMAND_TIMEOUT_SECONDS: u64 = 3600;
pub const MAX_AGENT_TIMEOUT_SECONDS: u64 = 3600;
pub const MAX_TOOL_ALLOWLIST: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionTarget {
    Main,
    Isolated,
    Custom { name: String },
}

impl SessionTarget {
    pub fn as_str(&self) -> &str {
        match self {
            SessionTarget::Main => "main",
            SessionTarget::Isolated => "isolated",
            SessionTarget::Custom { .. } => "custom",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Payload {
    SystemEvent {
        text: String,
    },
    AgentMessage {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    Command {
        argv: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_output_bytes: Option<usize>,
    },
}

impl Payload {
    pub fn kind(&self) -> &'static str {
        match self {
            Payload::SystemEvent { .. } => "system_event",
            Payload::AgentMessage { .. } => "agent_message",
            Payload::Command { .. } => "command",
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Payload::SystemEvent { text } => {
                format!("system event: {}", first_line(text))
            }
            Payload::AgentMessage { message, .. } => {
                format!("agent message: {}", first_line(message))
            }
            Payload::Command { argv, .. } => format!("command: {}", argv.join(" ")),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryMode {
    #[default]
    None,
    Webhook,
}

impl DeliveryMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DeliveryMode::None => "none",
            DeliveryMode::Webhook => "webhook",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "none" => DeliveryMode::None,
            "webhook" => DeliveryMode::Webhook,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacingBounds {
    pub min_seconds: u64,
    pub max_seconds: u64,
}

impl PacingBounds {
    pub fn new(min_seconds: u64, max_seconds: u64) -> Option<Self> {
        if min_seconds == 0 || max_seconds == 0 || min_seconds > max_seconds {
            return None;
        }
        Some(Self {
            min_seconds,
            max_seconds,
        })
    }

    pub fn clamp(&self, proposed_seconds: u64) -> u64 {
        proposed_seconds.clamp(self.min_seconds, self.max_seconds)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// The durable run record is reserved but the attempt has not reported.
    Running,
    Ok,
    Error,
    Skipped,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RunStatus::Running => "running",
            RunStatus::Ok => "ok",
            RunStatus::Error => "error",
            RunStatus::Skipped => "skipped",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "running" => RunStatus::Running,
            "ok" => RunStatus::Ok,
            "error" => RunStatus::Error,
            "skipped" => RunStatus::Skipped,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoDisableReason {
    ConsecutiveFailures,
    ScheduleErrors,
    /// The provider stayed unreachable across repeated scheduled skips.
    ConsecutiveSkipped,
}

impl AutoDisableReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            AutoDisableReason::ConsecutiveFailures => "consecutive_failures",
            AutoDisableReason::ScheduleErrors => "schedule_errors",
            AutoDisableReason::ConsecutiveSkipped => "consecutive_skipped",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "consecutive_failures" => AutoDisableReason::ConsecutiveFailures,
            "schedule_errors" => AutoDisableReason::ScheduleErrors,
            "consecutive_skipped" => AutoDisableReason::ConsecutiveSkipped,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationState {
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<RunStatus>,
    pub last_error: Option<String>,
    pub last_duration_ms: Option<i64>,
    pub last_output: Option<String>,
    pub consecutive_errors: u32,
    pub consecutive_skipped: u32,
    pub schedule_error_count: u32,
    pub auto_disabled: Option<AutoDisableReason>,
    pub auto_disabled_at: Option<String>,
    pub next_check_seconds: Option<u64>,
    pub paced_next_run_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationJob {
    pub id: String,
    pub name: String,
    pub schedule: Schedule,
    pub payload: Payload,
    pub session_target: SessionTarget,
    pub thread_id: Option<String>,
    pub enabled: bool,
    pub keep_after_run: bool,
    pub tools: Vec<String>,
    pub model: Option<String>,
    pub delivery: DeliveryMode,
    pub delivery_url: Option<String>,
    pub owner_id: Option<String>,
    pub state: AutomationState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing: Option<PacingBounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<crate::automations::spec::ExecutionSpec>,
    pub created_at: String,
    pub updated_at: String,
}

impl AutomationJob {
    pub fn new(
        name: impl Into<String>,
        schedule: Schedule,
        payload: Payload,
        session_target: SessionTarget,
        owner_id: Option<String>,
    ) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id: phoenix_core::AutomationId::new().to_string(),
            name: name.into(),
            schedule,
            payload,
            session_target,
            thread_id: None,
            enabled: true,
            keep_after_run: false,
            tools: Vec::new(),
            model: None,
            delivery: DeliveryMode::None,
            delivery_url: None,
            owner_id,
            state: AutomationState::default(),
            pacing: None,
            spec: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    pub fn thread_id(&self) -> Option<ThreadId> {
        self.thread_id.as_deref().and_then(|id| id.parse().ok())
    }

    /// The model this job asks for: the job-level selection first, then the
    /// agent payload's own model. `None` means "the runtime default". The
    /// scheduler preflight and the executor read this one method, so the model
    /// that is probed is exactly the model that runs.
    pub fn requested_model(&self) -> Option<&str> {
        self.model.as_deref().or(match &self.payload {
            Payload::AgentMessage { model, .. } => model.as_deref(),
            _ => None,
        })
    }

    pub fn describe_schedule(&self) -> String {
        self.schedule.describe()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRun {
    pub id: String,
    pub job_id: String,
    pub status: RunStatus,
    pub trigger: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub output: Option<String>,
    pub error: Option<String>,
    pub silent: bool,
}

fn first_line(value: &str) -> String {
    let line = value.lines().next().unwrap_or("").trim();
    if line.chars().count() > 80 {
        let truncated: String = line.chars().take(77).collect();
        format!("{truncated}...")
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_job_is_enabled_and_owned() {
        let job = AutomationJob::new(
            "Morning brief",
            Schedule::cron("0 7 * * *"),
            Payload::AgentMessage {
                message: "Summarize the night".into(),
                model: None,
                timeout_seconds: None,
            },
            SessionTarget::Isolated,
            Some("user-1".into()),
        );
        assert!(job.enabled);
        assert!(!job.keep_after_run);
        assert_eq!(job.id.starts_with("auto_"), true);
        assert_eq!(job.owner_id.as_deref(), Some("user-1"));
    }

    #[test]
    fn payload_descriptions_stay_on_one_line() {
        let payload = Payload::SystemEvent {
            text: "first line\nsecond line".into(),
        };
        assert_eq!(payload.describe(), "system event: first line");
        assert_eq!(payload.kind(), "system_event");
    }
}
