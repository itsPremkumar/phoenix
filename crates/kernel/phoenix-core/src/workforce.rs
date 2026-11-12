//! Workforce domain: durable bot profiles, swarms and agent-to-agent messages.
//!
//! A *bot* is an operator-owned agent profile. A *swarm* binds a bounded set of bots to one
//! goal's task graph. Task assignment (`tasks.assigned_bot`) selects the execution-time model
//! and budget for a claim; it never grants tools or permissions beyond the host tool policy.
//!
//! State transitions are validated in code, exactly like the run/task/goal machines, so an
//! invalid transition is a precise programming error rather than a silent row write.

use serde::{Deserialize, Serialize};

use crate::budget::Budget;
use crate::error::{PhoenixError, Result};

/// Lifecycle state of a bot profile.
///
/// `active` and `sleeping` are dispatchable; a sleeping bot is woken by claiming its work.
/// `suspended` and `archived` refuse new dispatch. Independence from the kill switch: the kill
/// switch pauses dispatch without changing lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BotState {
    #[default]
    Active,
    Sleeping,
    Suspended,
    Archived,
}

impl BotState {
    pub fn as_str(&self) -> &'static str {
        match self {
            BotState::Active => "active",
            BotState::Sleeping => "sleeping",
            BotState::Suspended => "suspended",
            BotState::Archived => "archived",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => BotState::Active,
            "sleeping" => BotState::Sleeping,
            "suspended" => BotState::Suspended,
            "archived" => BotState::Archived,
            _ => return None,
        })
    }

    /// Whether this bot may receive new task claims.
    pub fn is_dispatchable(&self) -> bool {
        matches!(self, BotState::Active | BotState::Sleeping)
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, BotState::Archived)
    }

    pub fn allowed_targets(&self) -> &'static [BotState] {
        use BotState::*;
        match self {
            Active => &[Sleeping, Suspended, Archived],
            Sleeping => &[Active, Suspended, Archived],
            Suspended => &[Active, Sleeping, Archived],
            Archived => &[],
        }
    }

    pub fn can_transition_to(&self, next: BotState) -> bool {
        self.allowed_targets().contains(&next)
    }

    pub fn transition_to(&self, next: BotState) -> Result<BotState> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(PhoenixError::Invalid(format!(
                "illegal bot transition {} -> {}",
                self.as_str(),
                next.as_str()
            )))
        }
    }
}

/// Lifecycle state of a swarm bound to a goal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmState {
    Planning,
    Running,
    Paused,
    Aggregating,
    Completed,
    Failed,
    PartialSuccess,
    Cancelled,
    BudgetExhausted,
    Stalled,
}

impl SwarmState {
    pub fn as_str(&self) -> &'static str {
        match self {
            SwarmState::Planning => "planning",
            SwarmState::Running => "running",
            SwarmState::Paused => "paused",
            SwarmState::Aggregating => "aggregating",
            SwarmState::Completed => "completed",
            SwarmState::Failed => "failed",
            SwarmState::PartialSuccess => "partial_success",
            SwarmState::Cancelled => "cancelled",
            SwarmState::BudgetExhausted => "budget_exhausted",
            SwarmState::Stalled => "stalled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "planning" => SwarmState::Planning,
            "running" => SwarmState::Running,
            "paused" => SwarmState::Paused,
            "aggregating" => SwarmState::Aggregating,
            "completed" => SwarmState::Completed,
            "failed" => SwarmState::Failed,
            "partial_success" => SwarmState::PartialSuccess,
            "cancelled" => SwarmState::Cancelled,
            "budget_exhausted" => SwarmState::BudgetExhausted,
            "stalled" => SwarmState::Stalled,
            _ => return None,
        })
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            SwarmState::Completed
                | SwarmState::Failed
                | SwarmState::PartialSuccess
                | SwarmState::Cancelled
                | SwarmState::BudgetExhausted
                | SwarmState::Stalled
        )
    }

    pub fn allowed_targets(&self) -> &'static [SwarmState] {
        use SwarmState::*;
        match self {
            Planning => &[Running, Failed, Cancelled],
            Running => &[
                Paused,
                Aggregating,
                Completed,
                Failed,
                PartialSuccess,
                Cancelled,
                BudgetExhausted,
                Stalled,
            ],
            Paused => &[Running, Failed, Cancelled, Stalled],
            Aggregating => &[
                Completed,
                Failed,
                PartialSuccess,
                Cancelled,
                BudgetExhausted,
                Stalled,
            ],
            Completed | Failed | PartialSuccess | Cancelled | BudgetExhausted | Stalled => &[],
        }
    }

    pub fn can_transition_to(&self, next: SwarmState) -> bool {
        self.allowed_targets().contains(&next)
    }

    pub fn transition_to(&self, next: SwarmState) -> Result<SwarmState> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(PhoenixError::Invalid(format!(
                "illegal swarm transition {} -> {}",
                self.as_str(),
                next.as_str()
            )))
        }
    }
}

/// A change to a bot profile.
///
/// The patch belongs with the bot's other words, because three crates speak it:
/// the plugin that owns the bot, the storage layer that writes it, and the API
/// that receives it. One definition, so a patch that the storage layer accepts
/// is exactly the patch the plugin sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BotPatch {
    /// The bot's display name.
    pub display_name: Option<String>,
    /// The bot's role.
    pub role: Option<String>,
    /// The bot's soul.
    pub soul: Option<String>,
    /// The bot's model.
    pub model: Option<String>,
    /// The bot's department.
    pub department: Option<String>,
    /// The capabilities the bot asks for.
    pub capabilities: Option<Vec<String>>,
    /// The toolsets the bot may use.
    pub toolsets: Option<Vec<String>>,
    /// The skills the bot may use.
    pub skills: Option<Vec<String>>,
    /// The bot's resource budget.
    pub budget: Option<Budget>,
    /// How many tasks the bot may hold at once.
    pub max_concurrency: Option<u32>,
    /// The bot's metadata.
    pub metadata: Option<serde_json::Value>,
}

/// Kind of an agent-to-agent message. Direct messages default to `note`; blackboard posts
/// default to `observation`, matching Alpha's swarm message plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMessageKind {
    Note,
    Observation,
    Status,
    Question,
    Handoff,
    Report,
    Decision,
}

impl AgentMessageKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AgentMessageKind::Note => "note",
            AgentMessageKind::Observation => "observation",
            AgentMessageKind::Status => "status",
            AgentMessageKind::Question => "question",
            AgentMessageKind::Handoff => "handoff",
            AgentMessageKind::Report => "report",
            AgentMessageKind::Decision => "decision",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "note" => AgentMessageKind::Note,
            "observation" => AgentMessageKind::Observation,
            "status" => AgentMessageKind::Status,
            "question" => AgentMessageKind::Question,
            "handoff" => AgentMessageKind::Handoff,
            "report" => AgentMessageKind::Report,
            "decision" => AgentMessageKind::Decision,
            _ => return None,
        })
    }

    /// The default kind for a blackboard post on a swarm topic.
    pub fn blackboard_default() -> Self {
        AgentMessageKind::Observation
    }
}

/// Delivery state of a direct message. Broadcast blackboard posts are posted (unread) and can
/// still be read/acked by member bots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMessageStatus {
    Unread,
    Read,
    Acked,
}

impl AgentMessageStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            AgentMessageStatus::Unread => "unread",
            AgentMessageStatus::Read => "read",
            AgentMessageStatus::Acked => "acked",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "unread" => AgentMessageStatus::Unread,
            "read" => AgentMessageStatus::Read,
            "acked" => AgentMessageStatus::Acked,
            _ => return None,
        })
    }
}

/// Maximum message body, matching Alpha's DM body bound.
pub const MAX_MESSAGE_CHARS: usize = 16_000;

/// Bot names are lowercase `[a-z0-9_-]{1,64}` and unique across the registry.
pub fn normalize_bot_name(raw: &str) -> Result<String> {
    let name = raw.trim().to_ascii_lowercase();
    if name.is_empty() || name.len() > 64 {
        return Err(PhoenixError::Invalid(
            "bot name must be 1 to 64 characters".into(),
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(PhoenixError::Invalid(
            "bot name may contain only a-z, 0-9, `_` and `-`".into(),
        ));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_state_machine_is_explicit() {
        assert!(BotState::Active.can_transition_to(BotState::Sleeping));
        assert!(BotState::Sleeping.can_transition_to(BotState::Active));
        assert!(BotState::Suspended.can_transition_to(BotState::Active));
        assert!(BotState::Active.can_transition_to(BotState::Archived));
        assert!(!BotState::Archived.can_transition_to(BotState::Active));
        assert!(BotState::Archived.is_terminal());
        assert!(BotState::Active.is_dispatchable());
        assert!(BotState::Sleeping.is_dispatchable());
        assert!(!BotState::Suspended.is_dispatchable());
        assert!(!BotState::Archived.is_dispatchable());
        assert!(BotState::parse("archived") == Some(BotState::Archived));
        assert!(BotState::parse("paused").is_none());
    }

    #[test]
    fn bot_transition_errors_name_both_states() {
        let error = BotState::Archived
            .transition_to(BotState::Active)
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("archived"), "{message}");
        assert!(message.contains("active"), "{message}");
    }

    #[test]
    fn swarm_terminal_states_are_sealed() {
        for state in [
            SwarmState::Planning,
            SwarmState::Running,
            SwarmState::Paused,
            SwarmState::Aggregating,
        ] {
            assert!(!state.is_terminal(), "{}", state.as_str());
        }
        for state in [
            SwarmState::Completed,
            SwarmState::Failed,
            SwarmState::PartialSuccess,
            SwarmState::Cancelled,
            SwarmState::BudgetExhausted,
            SwarmState::Stalled,
        ] {
            assert!(state.is_terminal(), "{}", state.as_str());
            assert!(state.allowed_targets().is_empty());
        }
        assert!(SwarmState::Planning.can_transition_to(SwarmState::Running));
        assert!(SwarmState::Running.can_transition_to(SwarmState::Paused));
        assert!(SwarmState::Paused.can_transition_to(SwarmState::Running));
        assert!(SwarmState::Running.can_transition_to(SwarmState::PartialSuccess));
        assert!(!SwarmState::Planning.can_transition_to(SwarmState::Paused));
        assert!(!SwarmState::Completed.can_transition_to(SwarmState::Running));
    }

    #[test]
    fn message_kinds_and_status_round_trip() {
        for kind in [
            AgentMessageKind::Note,
            AgentMessageKind::Observation,
            AgentMessageKind::Status,
            AgentMessageKind::Question,
            AgentMessageKind::Handoff,
            AgentMessageKind::Report,
            AgentMessageKind::Decision,
        ] {
            assert_eq!(AgentMessageKind::parse(kind.as_str()), Some(kind));
        }
        assert!(AgentMessageKind::parse("gossip").is_none());
        for status in [
            AgentMessageStatus::Unread,
            AgentMessageStatus::Read,
            AgentMessageStatus::Acked,
        ] {
            assert_eq!(AgentMessageStatus::parse(status.as_str()), Some(status));
        }
    }

    #[test]
    fn bot_names_normalize_and_validate() {
        assert_eq!(normalize_bot_name("  Coder-1 ").unwrap(), "coder-1");
        assert!(normalize_bot_name("").is_err());
        assert!(normalize_bot_name("has space").is_err());
        assert!(normalize_bot_name("émile").is_err());
        assert!(normalize_bot_name(&"x".repeat(65)).is_err());
        assert!(normalize_bot_name(&"x".repeat(64)).is_ok());
    }
}
