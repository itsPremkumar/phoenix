//! Cross-session messaging policy.
//!
//! Two sessions that both run Phoenix can talk to each other: one discovers the other
//! with a listing tool and delivers a short note with a messaging tool. The policy in
//! this module decides what happens to a message on its way.
//!
//! Three settings shape it, and they are the same three Claude Code exposes:
//!
//! * `crossSessionInbound` — what a session does with a message it did not ask for:
//!   [`InboundPolicy::Accept`] delivers it, [`InboundPolicy::Ask`] holds it for a human
//!   decision, and [`InboundPolicy::Refuse`] drops it.
//! * `isolatePeerMachines` — when set, a message that leaves the machine is held for an
//!   explicit approval even if everything else would have delivered it.
//! * `dialogExpiry` — how long a held message waits for a human before it is dropped.
//!
//! The permission mode of both sessions also shapes the outcome. A session that
//! bypasses permission prompts holds every inbound message for approval, unless the
//! sender bypasses them too: a session that asked for nothing has no standing to ask
//! the operator for anything.

use serde::{Deserialize, Serialize};

use crate::mode::SessionMode;

/// What a session does with a message it did not ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboundPolicy {
    /// Deliver the message.
    Accept,
    /// Hold the message for an explicit human decision.
    Ask,
    /// Drop the message without delivering it.
    Refuse,
}

impl Default for InboundPolicy {
    fn default() -> Self {
        Self::Accept
    }
}

impl InboundPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            InboundPolicy::Accept => "accept",
            InboundPolicy::Ask => "ask",
            InboundPolicy::Refuse => "refuse",
        }
    }

    /// Parse a policy name. The comparison is case-insensitive.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "accept" | "allow" => InboundPolicy::Accept,
            "ask" | "hold" | "prompt" => InboundPolicy::Ask,
            "refuse" | "deny" | "block" => InboundPolicy::Refuse,
            _ => return None,
        })
    }
}

/// The cross-session messaging configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagingPolicy {
    /// What to do with an inbound message.
    pub inbound: InboundPolicy,
    /// Whether a message that leaves this machine needs an explicit approval.
    #[serde(default)]
    pub isolate_peer_machines: bool,
    /// How many minutes a held message waits for a human decision.
    #[serde(default = "default_dialog_expiry_minutes")]
    pub dialog_expiry_minutes: u32,
}

/// Five minutes, which is the default a held message waits for a human.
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
    /// How long a held message waits, in seconds.
    pub fn expiry_seconds(&self) -> u64 {
        u64::from(self.dialog_expiry_minutes) * 60
    }
}

/// What happens to a message on its way to a peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "disposition", rename_all = "snake_case")]
pub enum MessageDisposition {
    /// The message is delivered to the peer.
    Deliver,
    /// The message waits for a human decision, and is dropped when the deadline passes.
    Hold {
        /// Why the message is held.
        reason: String,
        /// How many seconds the message waits.
        expires_in_secs: u64,
    },
    /// The message is dropped without being delivered.
    Refuse {
        /// Why the message is refused.
        reason: String,
    },
}

impl MessageDisposition {
    /// Whether the message reaches the peer.
    pub fn is_delivered(&self) -> bool {
        matches!(self, MessageDisposition::Deliver)
    }

    /// Whether the message waits for a human.
    pub fn is_held(&self) -> bool {
        matches!(self, MessageDisposition::Hold { .. })
    }
}

/// The inbound policy that actually applies to one message.
///
/// A refusal is a refusal. An explicit `accept` is the operator saying "deliver these",
/// but a session that bypasses permission prompts still holds what it receives, because
/// that session has nothing to approve the message with: it never asks the operator
/// anything. The sender's own mode is the exception — a sender that also bypasses
/// prompts is not asking the operator for a favour.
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

/// Decide what happens to a message travelling from one session to another.
///
/// `sender_machine` and `receiver_machine` are the machine identifiers of the two
/// sessions. An empty identifier means "this machine", so a single-machine deployment
/// never isolates anything by accident.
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
            reason: "the receiving session holds inbound messages for an explicit approval"
                .into(),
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
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "",
            SessionMode::Default,
            "",
        );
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
