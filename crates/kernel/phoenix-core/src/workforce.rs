use serde::{Deserialize, Serialize};

use crate::budget::Budget;
use crate::error::{PhoenixError, Result};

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
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            BotState::Active => "active",
            BotState::Sleeping => "sleeping",
            BotState::Suspended => "suspended",
            BotState::Archived => "archived",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => BotState::Active,
            "sleeping" => BotState::Sleeping,
            "suspended" => BotState::Suspended,
            "archived" => BotState::Archived,
            _ => return None,
        })
    }

    #[must_use]
    pub fn is_dispatchable(self) -> bool {
        matches!(self, BotState::Active | BotState::Sleeping)
    }

    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, BotState::Archived)
    }

    #[must_use]
    pub fn allowed_targets(self) -> &'static [BotState] {
        use BotState::{Active, Archived, Sleeping, Suspended};
        match self {
            Active => &[Sleeping, Suspended, Archived],
            Sleeping => &[Active, Suspended, Archived],
            Suspended => &[Active, Sleeping, Archived],
            Archived => &[],
        }
    }

    #[must_use]
    pub fn can_transition_to(self, next: BotState) -> bool {
        self.allowed_targets().contains(&next)
    }

    /// # Errors
    ///
    /// Returns [`PhoenixError::Invalid`] when `next` is not an allowed target
    /// of the current state.
    pub fn transition_to(self, next: BotState) -> Result<BotState> {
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
    #[must_use]
    pub fn as_str(self) -> &'static str {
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

    #[must_use]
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

    #[must_use]
    pub fn is_terminal(self) -> bool {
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

    #[must_use]
    pub fn allowed_targets(self) -> &'static [SwarmState] {
        use SwarmState::{
            Aggregating, BudgetExhausted, Cancelled, Completed, Failed, PartialSuccess, Paused,
            Planning, Running, Stalled,
        };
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

    #[must_use]
    pub fn can_transition_to(self, next: SwarmState) -> bool {
        self.allowed_targets().contains(&next)
    }

    /// # Errors
    ///
    /// Returns [`PhoenixError::Invalid`] when `next` is not an allowed target
    /// of the current state.
    pub fn transition_to(self, next: SwarmState) -> Result<SwarmState> {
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BotPatch {
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub soul: Option<String>,
    pub model: Option<String>,
    pub department: Option<String>,
    pub capabilities: Option<Vec<String>>,
    pub toolsets: Option<Vec<String>>,
    pub skills: Option<Vec<String>>,
    pub budget: Option<Budget>,
    pub max_concurrency: Option<u32>,
    pub metadata: Option<serde_json::Value>,
}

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
    #[must_use]
    pub fn as_str(self) -> &'static str {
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

    #[must_use]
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

    #[must_use]
    pub fn blackboard_default() -> Self {
        AgentMessageKind::Observation
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMessageStatus {
    Unread,
    Read,
    Acked,
}

impl AgentMessageStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AgentMessageStatus::Unread => "unread",
            AgentMessageStatus::Read => "read",
            AgentMessageStatus::Acked => "acked",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "unread" => AgentMessageStatus::Unread,
            "read" => AgentMessageStatus::Read,
            "acked" => AgentMessageStatus::Acked,
            _ => return None,
        })
    }
}

pub const MAX_MESSAGE_CHARS: usize = 16_000;

/// Normalizes a bot name to its canonical lowercase form.
///
/// # Errors
///
/// Returns [`PhoenixError::Invalid`] when the trimmed name is empty, longer
/// than 64 characters, or contains anything but `a-z`, `0-9`, `_` and `-`.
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
        assert_eq!(BotState::parse("archived"), Some(BotState::Archived));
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
            assert_eq!(state.allowed_targets().len(), 0);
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

    // Exhaustive property tests over the SwarmState transition table. The
    // variant list names every state; adding one means extending it.

    const ALL_SWARM_STATES: [SwarmState; 10] = [
        SwarmState::Planning,
        SwarmState::Running,
        SwarmState::Paused,
        SwarmState::Aggregating,
        SwarmState::Completed,
        SwarmState::Failed,
        SwarmState::PartialSuccess,
        SwarmState::Cancelled,
        SwarmState::BudgetExhausted,
        SwarmState::Stalled,
    ];

    #[test]
    fn swarm_state_terminal_states_have_no_successors() {
        for state in ALL_SWARM_STATES {
            if state.is_terminal() {
                assert!(
                    state.allowed_targets().is_empty(),
                    "terminal swarm state `{}` still has successors: {:?}",
                    state.as_str(),
                    state.allowed_targets()
                );
            }
        }
    }

    #[test]
    fn swarm_state_every_live_state_has_an_exit() {
        for state in ALL_SWARM_STATES {
            if !state.is_terminal() {
                assert!(
                    !state.allowed_targets().is_empty(),
                    "live swarm state `{}` is a dead end",
                    state.as_str()
                );
            }
        }
    }

    #[test]
    fn swarm_state_parse_and_display_round_trip() {
        for state in ALL_SWARM_STATES {
            assert_eq!(
                SwarmState::parse(state.as_str()),
                Some(state),
                "swarm state `{}` must round-trip through parse",
                state.as_str()
            );
        }
    }

    #[test]
    fn swarm_state_can_transition_to_agrees_with_the_table() {
        // H3-1: restart-recovery resume once requeued task leases and then
        // asked for running -> running, which this table forbids (the request
        // failed with 400 after the side effect). The route now recovers the
        // leases without a state transition, so running -> running must stay
        // illegal; a change here would reopen H3-1.
        assert!(!SwarmState::Running.can_transition_to(SwarmState::Running));
        for from in ALL_SWARM_STATES {
            for to in ALL_SWARM_STATES {
                assert_eq!(
                    from.can_transition_to(to),
                    from.allowed_targets().contains(&to),
                    "swarm transition {} -> {} disagrees with allowed_targets",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn swarm_state_transition_to_accepts_exactly_the_table() {
        for from in ALL_SWARM_STATES {
            for to in ALL_SWARM_STATES {
                assert_eq!(
                    from.transition_to(to).is_ok(),
                    from.can_transition_to(to),
                    "swarm transition {} -> {} disagrees with can_transition_to",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }
}
