//! Machine-readable reason codes and audit annotations for decisions and transitions.

use serde::{Deserialize, Serialize};

/// Standard reason code representing domain decisions and states.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonCode {
    StartedTicket,
    AttachedToTicket,
    IgnoredFromCard,
    NotAMember,
    BotNotAdmitted,
    RuleMatched,
    RuleNotMatched,
    ObserveOnly,
    UserStopped,
    PolicyChanged,
    Timeout,
    Unavailable,
    DroppedNoWork,
    ReadyCompleted,
    BlockedOnPerson,
    FailedExecution,
    DeliveryFailed,
    RecoveredInterrupted,
    Custom(String),
}

impl ReasonCode {
    pub fn as_str(&self) -> &str {
        match self {
            Self::StartedTicket => "started_ticket",
            Self::AttachedToTicket => "attached_to_ticket",
            Self::IgnoredFromCard => "ignored_from_card",
            Self::NotAMember => "not_a_member",
            Self::BotNotAdmitted => "bot_not_admitted",
            Self::RuleMatched => "rule_matched",
            Self::RuleNotMatched => "rule_not_matched",
            Self::ObserveOnly => "observe_only",
            Self::UserStopped => "user_stopped",
            Self::PolicyChanged => "policy_changed",
            Self::Timeout => "timeout",
            Self::Unavailable => "unavailable",
            Self::DroppedNoWork => "dropped_no_work",
            Self::ReadyCompleted => "ready_completed",
            Self::BlockedOnPerson => "blocked_on_person",
            Self::FailedExecution => "failed_execution",
            Self::DeliveryFailed => "delivery_failed",
            Self::RecoveredInterrupted => "recovered_interrupted",
            Self::Custom(s) => s.as_str(),
        }
    }
}

/// An audit entry explaining why a decision or status transition occurred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    pub code: ReasonCode,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
}

impl Reason {
    pub fn new(code: ReasonCode, description: impl Into<String>) -> Self {
        Self {
            code,
            description: description.into(),
            trigger_id: None,
            rule_id: None,
        }
    }

    pub fn with_trigger(mut self, trigger_id: impl Into<String>) -> Self {
        self.trigger_id = Some(trigger_id.into());
        self
    }

    pub fn with_rule(mut self, rule_id: impl Into<String>) -> Self {
        self.rule_id = Some(rule_id.into());
        self
    }
}
