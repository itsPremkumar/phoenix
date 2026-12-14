//! Durable admission of bot replies.
//!
//! A bot reply is admitted once per `(group, source message, bot target)`.
//! The admission is recorded in the owner's key/value ledger before the reply
//! message is written, so a replayed admission (retry, duplicate mention,
//! crash recovery) cannot insert a second reply.
//!
//! The native room acknowledgement in
//! `phoenix-api-collaboration/src/collaboration/groups.rs` derives the same
//! ledger key and reply id for the same triple, so one bot reply is admitted
//! across both delivery paths even though the two crates cannot share code
//! (a host route crate and a plugin crate must not depend on each other).

use serde::{Deserialize, Serialize};

/// Prefix of the reply-admission ledger. Both delivery paths use it.
pub const REPLY_ADMISSION_KEY_PREFIX: &str = "plugin.bot_reply.admission.v1:";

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
    /// Keep this format in sync with `bot_reply_admission_key` in
    /// `phoenix-api-collaboration/src/collaboration/groups.rs`.
    pub fn ledger_key(&self) -> String {
        format!(
            "{REPLY_ADMISSION_KEY_PREFIX}{}:{}:{}",
            self.group_id, self.message_id, self.bot_target
        )
    }

    /// Deterministic reply message id: a replay upserts the same row, and the
    /// native room path computes the identical id for the identical triple.
    ///
    /// Keep this algorithm in sync with `bot_reply_message_id` in
    /// `phoenix-api-collaboration/src/collaboration/groups.rs`.
    pub fn reply_id(&self) -> String {
        let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, self.ledger_key().as_bytes());
        format!("reply_{}", id.simple())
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
        assert_eq!(
            admission.ledger_key(),
            "plugin.bot_reply.admission.v1:grp_a:gmsg_1:architect"
        );
    }

    /// Pinned so the native room path (a different crate) cannot drift from
    /// this algorithm without failing its own copy of this assertion.
    #[test]
    fn reply_ids_match_the_shared_cross_crate_convention() {
        assert_eq!(
            BotReplyAdmission::new("grp_a", "gmsg_1", "architect").reply_id(),
            "reply_b2b2d7313e0853d3a64f632a25f44dc5"
        );
    }
}
