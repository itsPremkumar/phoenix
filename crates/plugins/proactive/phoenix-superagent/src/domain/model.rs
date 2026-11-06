//! Core Domain Model Entities for Phoenix Superagent.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    policy::Mandate,
    stage::{ReportStatus, TicketStage},
};

/// Type of integration source stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    GitHub,
    Feishu,
    Slack,
    Webhook,
    Cron,
    FsWatch,
    GitLab,
    AgentToAgent,
}

/// An integration source instance.
///
/// Option fields are skipped (rather than serialized as JSON `null`) when
/// absent: the SurrealDB SCHEMAFULL columns they land in are `option<...>`
/// and an explicit JSON `null` is rejected on `CONTENT` writes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub kind: SourceKind,
    pub name: String,
    pub enabled: bool,
    pub config: Value,
    pub bot_identities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_cursor: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// An immutable, structured trigger ingested from a source.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Trigger {
    pub id: String,
    pub thread_id: String,
    pub external_event_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub is_bot: bool,
    pub addresses_agent: bool,
    pub payload: Value,
    pub payload_hash: String,
    pub received_at: DateTime<Utc>,
}

/// A conversation or activity thread grouping related triggers in time order.
/// Option fields are skipped when absent (see [`Source`]: the SCHEMAFULL
/// columns are `option<...>` and JSON `null` is rejected on writes).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Thread {
    pub id: String,
    pub source_id: String,
    pub external_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub eval_in_progress: bool,
    pub last_trigger_at: DateTime<Utc>,
}

/// Specialization domain for an authorized ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketDomain {
    Coding,
    Sre,
    Research,
    General,
}

impl Default for TicketDomain {
    fn default() -> Self {
        Self::Coding
    }
}

impl std::fmt::Display for TicketDomain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Coding => write!(f, "coding"),
            Self::Sre => write!(f, "sre"),
            Self::Research => write!(f, "research"),
            Self::General => write!(f, "general"),
        }
    }
}

/// A structured question posed to a human when an agent needs a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attention {
    pub question_id: String,
    pub prompt: String,
    pub options: Vec<String>,
    pub posed_at: DateTime<Utc>,
}

/// Progress report emitted by a Worker assignment.
/// Option fields are skipped when absent (see [`Source`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignmentReport {
    pub status: ReportStatus,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    pub reported_at: DateTime<Utc>,
}

/// The Ticket: Aggregate root representing authorized autonomous work.
/// Option fields are skipped when absent (see [`Source`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ticket {
    pub id: String,
    pub short_slug: String,
    pub title: String,
    pub domain_kind: TicketDomain,
    pub stage: TicketStage,
    pub mandate: Mandate,
    pub origin_trigger_id: String,
    pub work_directory: String,
    pub channels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_attention: Option<Attention>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_report: Option<AssignmentReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Ticket {
    pub fn is_open(&self) -> bool {
        self.ended_at.is_none()
    }
}

/// Status of an Assignment binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssignmentStatus {
    Pending,
    Running,
    Ended,
}

/// The Assignment: Binding of a Ticket to an isolated worker session.
/// Option fields are skipped when absent (see [`Source`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assignment {
    pub id: String,
    pub ticket_id: String,
    pub worker_session_id: String,
    pub worker_role: String,
    pub status: AssignmentStatus,
    pub interrupted: bool,
    pub started_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_report: Option<AssignmentReport>,
}

/// Outbox item for at-least-once external messaging delivery.
/// Option fields are skipped when absent (see [`Source`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_id: Option<String>,
    pub source_id: String,
    pub channel_address: String,
    pub content: Value,
    pub attempts: u32,
    pub next_attempt_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}
