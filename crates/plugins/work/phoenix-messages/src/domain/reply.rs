//! Durable admission of bot replies.
//!
//! A bot reply is admitted once per `(group, source message, bot target)`.
//! The admission is persisted in the owner's key/value ledger before the
//! reply message is written, so a replayed admission (retry, duplicate
//! mention, crash recovery) cannot insert a second reply.

use serde::{Deserialize, Serialize};

/// Namespace for the uuid v5 reply ids derived from an admission key. It is a
/// fixed, arbitrary value: changing it would orphan every admitted reply.
const REPLY_ID_NAMESPACE: uuid::Uuid = uuid::Uuid::from_u128(0x6d73_6772_6570_6c79_5f61_646d_6973_7369);

/// One bot reply admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotReplyAdmission {
    pub group_id: String,
    pub message_id: String,
    pub bot_target: String,
}

impl BotReplyAdmission {
    pub fn new(
        group_id: impl Into<String>,
        message_id: impl Into<String>,
        bot_target: impl Into<String>,
    ) -> Self {
        Self {
            group_id: group_id.into(),
            message_id: message_id.into(),
            bot_target: bot_target.into(),
        }
    }

    /// Ledger key persisted before the reply message.
    ///
    /// The native room acknowledgement in
    /// `phoenix-api-collaboration/src/collaboration/groups.rs` uses the same
    /// `(group, message, bot)` triple for its own ledger; keep the two key
    /// schemes in sync when either side changes.
    pub fn ledger_key(&self) -> String {
        format!(
            "plugin.messages.reply_admission.v1:{}:{}:{}",
            self.group_id, self.message_id, self.bot_target
        )
    }

    /// Deterministic reply message id: a lost claim race upserts this same row
    /// instead of inserting a duplicate.
    pub fn reply_id(&self) -> String {
        format!(
            "msg-reply-{}",
            uuid::Uuid::new_v5(&REPLY_ID_NAMESPACE, self.ledger_key().as_bytes()).simple()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::BotReplyAdmission;

    #[test]
    fn reply_ids_are_stable_and_distinct_per_admission() {
        let admission = BotReplyAdmission::new("grp_a", "gmsg_1", "architect");
        assert_eq!(admission.reply_id(), admission.clone().reply_id());
        assert_ne!(
            admission.reply_id(),
            BotReplyAdmission::new("grp_a", "gmsg_1", "coder").reply_id()
        );
        assert_ne!(
            admission.reply_id(),
            BotReplyAdmission::new("grp_a", "gmsg_2", "architect").reply_id()
        );
        assert_ne!(
            admission.reply_id(),
            BotReplyAdmission::new("grp_b", "gmsg_1", "architect").reply_id()
        );
    }

    #[test]
    fn ledger_keys_include_the_full_admission_triple() {
        let admission = BotReplyAdmission::new("grp_a", "gmsg_1", "architect");
        let key = admission.ledger_key();
        assert!(key.starts_with("plugin.messages.reply_admission.v1:"));
        assert!(key.contains("grp_a"));
        assert!(key.contains("gmsg_1"));
        assert!(key.ends_with("architect"));
    }
}
