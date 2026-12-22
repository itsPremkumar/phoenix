use serde::{Deserialize, Serialize};

use crate::trust::mode::SessionMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InboundPolicy {
    #[default]
    Accept,
    Ask,
    Refuse,
}

impl InboundPolicy {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            InboundPolicy::Accept => "accept",
            InboundPolicy::Ask => "ask",
            InboundPolicy::Refuse => "refuse",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "accept" | "allow" => InboundPolicy::Accept,
            "ask" | "hold" | "prompt" => InboundPolicy::Ask,
            "refuse" | "deny" | "block" => InboundPolicy::Refuse,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagingPolicy {
    pub inbound: InboundPolicy,
    #[serde(default)]
    pub isolate_peer_machines: bool,
    #[serde(default = "default_dialog_expiry_minutes")]
    pub dialog_expiry_minutes: u32,
}

pub const DEFAULT_DIALOG_EXPIRY_MINUTES: u32 = 5;

fn default_dialog_expiry_minutes() -> u32 {
    DEFAULT_DIALOG_EXPIRY_MINUTES
}

impl Default for MessagingPolicy {
    fn default() -> Self {
        Self {
            inbound: InboundPolicy::default(),
            isolate_peer_machines: false,
            dialog_expiry_minutes: DEFAULT_DIALOG_EXPIRY_MINUTES,
        }
    }
}

impl MessagingPolicy {
    #[must_use]
    pub fn expiry_seconds(&self) -> u64 {
        u64::from(self.dialog_expiry_minutes) * 60
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "disposition", rename_all = "snake_case")]
pub enum MessageDisposition {
    Deliver,
    Hold {
        reason: String,
        expires_in_secs: u64,
    },
    Refuse {
        reason: String,
    },
}

impl MessageDisposition {
    #[must_use]
    pub fn is_delivered(&self) -> bool {
        matches!(self, MessageDisposition::Deliver)
    }

    #[must_use]
    pub fn is_held(&self) -> bool {
        matches!(self, MessageDisposition::Hold { .. })
    }
}

#[must_use]
pub fn effective_inbound(
    configured: InboundPolicy,
    receiver_mode: SessionMode,
    sender_mode: SessionMode,
) -> InboundPolicy {
    match configured {
        InboundPolicy::Refuse => InboundPolicy::Refuse,
        InboundPolicy::Ask => InboundPolicy::Ask,
        InboundPolicy::Accept => {
            if receiver_mode.bypasses_prompts() && !sender_mode.bypasses_prompts() {
                InboundPolicy::Ask
            } else {
                InboundPolicy::Accept
            }
        }
    }
}

#[must_use]
pub fn evaluate_delivery(
    policy: &MessagingPolicy,
    sender_mode: SessionMode,
    sender_machine: &str,
    receiver_mode: SessionMode,
    receiver_machine: &str,
) -> MessageDisposition {
    if policy.inbound == InboundPolicy::Refuse {
        return MessageDisposition::Refuse {
            reason: "the receiving session refuses inbound messages".into(),
        };
    }
    let same_machine = sender_machine.is_empty()
        || receiver_machine.is_empty()
        || sender_machine == receiver_machine;
    if policy.isolate_peer_machines && !same_machine {
        return MessageDisposition::Hold {
            reason: format!(
                "a message to a session on machine `{}` needs an explicit approval",
                if receiver_machine.is_empty() {
                    "unknown"
                } else {
                    receiver_machine
                }
            ),
            expires_in_secs: policy.expiry_seconds(),
        };
    }
    match effective_inbound(policy.inbound, receiver_mode, sender_mode) {
        InboundPolicy::Refuse => MessageDisposition::Refuse {
            reason: "the receiving session refuses inbound messages".into(),
        },
        InboundPolicy::Ask => MessageDisposition::Hold {
            reason: "the receiving session holds inbound messages for an explicit approval".into(),
            expires_in_secs: policy.expiry_seconds(),
        },
        InboundPolicy::Accept => MessageDisposition::Deliver,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_never_delivered() {
        let policy = MessagingPolicy {
            inbound: InboundPolicy::Refuse,
            ..MessagingPolicy::default()
        };
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-b",
        );
        assert!(matches!(disposition, MessageDisposition::Refuse { .. }));
    }

    #[test]
    fn a_message_between_two_normal_sessions_is_delivered() {
        let policy = MessagingPolicy::default();
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-b",
        );
        assert!(disposition.is_delivered());
    }

    #[test]
    fn a_bypass_session_holds_what_it_receives() {
        let policy = MessagingPolicy::default();
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::BypassPermissions,
            "machine-a",
        );
        assert!(disposition.is_held());
    }

    #[test]
    fn a_bypass_sender_is_not_asking_a_favour() {
        let policy = MessagingPolicy::default();
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::BypassPermissions,
            "machine-a",
            SessionMode::BypassPermissions,
            "machine-a",
        );
        assert!(disposition.is_delivered());
    }

    #[test]
    fn a_held_message_carries_the_expiry() {
        let policy = MessagingPolicy {
            inbound: InboundPolicy::Ask,
            dialog_expiry_minutes: 5,
            ..MessagingPolicy::default()
        };
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-a",
        );
        match disposition {
            MessageDisposition::Hold {
                expires_in_secs, ..
            } => assert_eq!(expires_in_secs, 300),
            other => assert!(
                matches!(other, MessageDisposition::Hold { .. }),
                "expected a hold, got {other:?}"
            ),
        }
    }

    #[test]
    fn machine_isolation_holds_a_message_that_leaves_the_machine() {
        let policy = MessagingPolicy {
            isolate_peer_machines: true,
            ..MessagingPolicy::default()
        };
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-b",
        );
        assert!(disposition.is_held());

        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-a",
        );
        assert!(disposition.is_delivered());
    }

    #[test]
    fn an_unknown_machine_is_not_treated_as_another_machine() {
        let policy = MessagingPolicy {
            isolate_peer_machines: true,
            ..MessagingPolicy::default()
        };
        let disposition =
            evaluate_delivery(&policy, SessionMode::Default, "", SessionMode::Default, "");
        assert!(disposition.is_delivered());
    }

    #[test]
    fn a_refusal_beats_machine_isolation() {
        let policy = MessagingPolicy {
            inbound: InboundPolicy::Refuse,
            isolate_peer_machines: true,
            ..MessagingPolicy::default()
        };
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-a",
        );
        assert!(matches!(disposition, MessageDisposition::Refuse { .. }));
    }
}
