//! The job model: what an automation is, what it does, and what state it is in.

use std::collections::BTreeMap;

use phoenix_core::ThreadId;
use serde::{Deserialize, Serialize};

use crate::automations::schedule::Schedule;

/// The largest a job name may be, in bytes.
pub const MAX_NAME_BYTES: usize = 120;
/// The largest a system event or agent message may be, in bytes.
pub const MAX_PAYLOAD_TEXT_BYTES: usize = 32 * 1024;
/// The largest a command payload's argv may be.
pub const MAX_ARGV_ENTRIES: usize = 64;
/// The largest a single argv entry may be, in bytes.
pub const MAX_ARGV_ENTRY_BYTES: usize = 4096;
/// The largest an automation's captured output may be, in bytes.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;
/// The longest a command payload may run, in seconds.
pub const MAX_COMMAND_TIMEOUT_SECONDS: u64 = 3600;
/// The longest an agent turn may run, in seconds.
pub const MAX_AGENT_TIMEOUT_SECONDS: u64 = 3600;
/// The most tools one job may be allowed to use.
pub const MAX_TOOL_ALLOWLIST: usize = 64;

/// Where an automation's work happens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionTarget {
    /// Enqueue into a bound thread that keeps its history.
    Main,
    /// Use a dedicated thread per automation so runs never contaminate each other.
    Isolated,
    /// Use a named thread that persists across runs.
    Custom {
        /// The thread name.
        name: String,
    },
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

/// What an automation does when it fires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Payload {
    /// Enqueue a system message into the target thread. No model call happens.
    SystemEvent {
        /// The event text.
        text: String,
    },
    /// Run a model-backed turn.
    AgentMessage {
        /// The prompt.
        message: String,
        /// An optional model override.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// The wall-clock budget for the turn, in seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    /// Run an explicit argv on the host. No model call happens.
    Command {
        /// The program and its arguments. There is no shell string.
        argv: Vec<String>,
        /// The working directory.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        /// Extra environment variables.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env: BTreeMap<String, String>,
        /// The wall-clock budget, in seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
        /// The largest captured output, in bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_output_bytes: Option<usize>,
    },
}

impl Payload {
    /// The payload kind as a stable string.
    pub fn kind(&self) -> &'static str {
        match self {
            Payload::SystemEvent { .. } => "system_event",
            Payload::AgentMessage { .. } => "agent_message",
            Payload::Command { .. } => "command",
        }
    }

    /// A short description of the payload for listings.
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

/// How a completed run is delivered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryMode {
    /// Keep the result in the run history only.
    #[default]
    None,
    /// Post the result to a webhook.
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

/// The bounds an automation's next check may be paced into.
///
/// Pacing lets a scheduled turn say "check back in thirty minutes" instead of running on a
/// fixed cadence. The proposal is clamped into these bounds, so a paced job can never
/// disappear (the minimum) or stall (the maximum).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacingBounds {
    /// The smallest allowed delay, in seconds.
    pub min_seconds: u64,
    /// The largest allowed delay, in seconds.
    pub max_seconds: u64,
}

impl PacingBounds {
    /// Build the bounds, refusing an empty or inverted range.
    pub fn new(min_seconds: u64, max_seconds: u64) -> Option<Self> {
        if min_seconds == 0 || max_seconds == 0 || min_seconds > max_seconds {
            return None;
        }
        Some(Self {
            min_seconds,
            max_seconds,
        })
    }

    /// Clamp a proposed delay into the bounds.
    pub fn clamp(&self, proposed_seconds: u64) -> u64 {
        proposed_seconds.clamp(self.min_seconds, self.max_seconds)
    }
}

/// The outcome of one automation run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Ok,
    Error,
    Skipped,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RunStatus::Ok => "ok",
            RunStatus::Error => "error",
            RunStatus::Skipped => "skipped",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "ok" => RunStatus::Ok,
            "error" => RunStatus::Error,
            "skipped" => RunStatus::Skipped,
            _ => return None,
        })
    }
}

/// Why the scheduler disabled a job on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoDisableReason {
    /// Too many consecutive run failures.
    ConsecutiveFailures,
    /// Too many consecutive schedule-computation failures.
    ScheduleErrors,
}

impl AutoDisableReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            AutoDisableReason::ConsecutiveFailures => "consecutive_failures",
            AutoDisableReason::ScheduleErrors => "schedule_errors",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "consecutive_failures" => AutoDisableReason::ConsecutiveFailures,
            "schedule_errors" => AutoDisableReason::ScheduleErrors,
            _ => return None,
        })
    }
}

/// The mutable runtime state of an automation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationState {
    /// When the job fires next, as an RFC 3339 timestamp.
    pub next_run_at: Option<String>,
    /// When the job last ran, as an RFC 3339 timestamp.
    pub last_run_at: Option<String>,
    /// The status of the last run.
    pub last_status: Option<RunStatus>,
    /// The error of the last failed run.
    pub last_error: Option<String>,
    /// How long the last run took, in milliseconds.
    pub last_duration_ms: Option<i64>,
    /// The bounded output of the last run.
    pub last_output: Option<String>,
    /// Consecutive failed runs. A successful run resets this to zero.
    pub consecutive_errors: u32,
    /// Consecutive skipped runs. A successful or failed run resets this to zero.
    pub consecutive_skipped: u32,
    /// Consecutive schedule-computation failures.
    pub schedule_error_count: u32,
    /// Why the scheduler disabled the job, when it did.
    pub auto_disabled: Option<AutoDisableReason>,
    /// When the scheduler disabled the job, as an RFC 3339 timestamp.
    pub auto_disabled_at: Option<String>,
    /// The delay a run proposed for the next check, in seconds.
    ///
    /// A proposal is only honoured after a *successful* run, and only when the job has
    /// pacing bounds.
    pub next_check_seconds: Option<u64>,
    /// When the next run was paced to, as an RFC 3339 timestamp.
    pub paced_next_run_at: Option<String>,
}

/// A scheduled automation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationJob {
    /// The stable identifier.
    pub id: String,
    /// The operator-facing name.
    pub name: String,
    /// When the job fires.
    pub schedule: Schedule,
    /// What the job does.
    pub payload: Payload,
    /// Where the job's work happens.
    pub session_target: SessionTarget,
    /// The thread a `main` or `custom` job is bound to.
    pub thread_id: Option<String>,
    /// Whether the scheduler may run the job.
    pub enabled: bool,
    /// Whether a one-shot job survives a successful run.
    pub keep_after_run: bool,
    /// The tools the job may use. An empty list means "no tools".
    pub tools: Vec<String>,
    /// The model override for an agent turn.
    pub model: Option<String>,
    /// How a completed run is delivered.
    pub delivery: DeliveryMode,
    /// The webhook a run result is posted to.
    pub delivery_url: Option<String>,
    /// The account that owns the job.
    pub owner_id: Option<String>,
    /// The mutable runtime state.
    pub state: AutomationState,
    /// The pacing bounds, when the job may propose its own next check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing: Option<PacingBounds>,
    /// The structured execution contract.
    ///
    /// `None` keeps the free-form prompt the job always had. A contract is an opt-in
    /// that moves the failure from 3am to the moment the job is created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<crate::automations::spec::ExecutionSpec>,
    /// When the job was created, as an RFC 3339 timestamp.
    pub created_at: String,
    /// When the job was last changed, as an RFC 3339 timestamp.
    pub updated_at: String,
}

impl AutomationJob {
    /// A new job with generated identity and empty state.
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

    /// The bound thread, if any.
    pub fn thread_id(&self) -> Option<ThreadId> {
        self.thread_id.as_deref().and_then(|id| id.parse().ok())
    }

    /// A short description of the schedule for listings.
    pub fn describe_schedule(&self) -> String {
        self.schedule.describe()
    }
}

/// One recorded run of an automation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRun {
    /// The stable identifier.
    pub id: String,
    /// The job that ran.
    pub job_id: String,
    /// The outcome.
    pub status: RunStatus,
    /// How the run was started: `scheduled`, `manual` or `catch_up`.
    pub trigger: String,
    /// When the run started, as an RFC 3339 timestamp.
    pub started_at: String,
    /// When the run finished, as an RFC 3339 timestamp.
    pub finished_at: Option<String>,
    /// How long the run took, in milliseconds.
    pub duration_ms: Option<i64>,
    /// The bounded output of the run.
    pub output: Option<String>,
    /// The error of a failed run.
    pub error: Option<String>,
    /// Whether the output was deliberately suppressed.
    ///
    /// A command payload that prints only the `NO_REPLY` token produces a result nobody
    /// should see, and the history says so instead of looking like a run that produced
    /// nothing.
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
