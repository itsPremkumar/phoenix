//! Per-bot channel bindings.
//!
//! A binding claims one external channel identity - a chat, workspace or
//! account id on one provider - for exactly one bot. Delivery and inbound
//! routing consult the table, so two bots sharing a provider never answer for
//! each other and unbinding one bot leaves the other bot's traffic alone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One bot's claim on an external channel identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BotChannelBinding {
    pub bot_id: String,
    pub channel: String,
    pub external_id: String,
}

impl BotChannelBinding {
    pub fn new(
        bot_id: impl Into<String>,
        channel: impl Into<String>,
        external_id: impl Into<String>,
    ) -> Self {
        Self {
            bot_id: bot_id.into(),
            channel: channel.into(),
            external_id: external_id.into(),
        }
    }
}

/// Why a binding was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BindingError {
    #[error("a binding needs a non-empty {field}")]
    EmptyField { field: &'static str },
    #[error("the identity {channel:?}/{external_id:?} is already bound to bot {bot_id:?}")]
    AlreadyBound {
        channel: String,
        external_id: String,
        bot_id: String,
    },
}

/// The binding table. An external identity has at most one owning bot.
///
/// There is exactly one source of truth: the identity-to-bot map. Bot-centric
/// views (a bot's bindings, whether a channel still has any binding) are
/// derived from it instead of kept in a second index that could drift.
#[derive(Debug, Default, Clone)]
pub struct BotBindings {
    owners: BTreeMap<(String, String), String>,
}

impl BotBindings {
    fn identity(channel: &str, external_id: &str) -> (String, String) {
        (channel.to_owned(), external_id.to_owned())
    }

    /// Claim an identity for a bot.
    ///
    /// Returns whether a binding was created: re-binding the same triple is an
    /// idempotent success, while an identity another bot owns is refused.
    pub fn bind(&mut self, binding: BotChannelBinding) -> Result<bool, BindingError> {
        let BotChannelBinding {
            bot_id,
            channel,
            external_id,
        } = binding;
        for (field, value) in [
            ("bot_id", bot_id.as_str()),
            ("channel", channel.as_str()),
            ("external_id", external_id.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(BindingError::EmptyField { field });
            }
        }
        let identity = (channel, external_id);
        match self.owners.get(&identity) {
            Some(owner) if owner == &bot_id => Ok(false),
            Some(owner) => Err(BindingError::AlreadyBound {
                channel: identity.0,
                external_id: identity.1,
                bot_id: owner.clone(),
            }),
            None => {
                self.owners.insert(identity, bot_id);
                Ok(true)
            }
        }
    }

    /// Remove an identity from a bot. Only the owner can remove it, so one
    /// bot's unbind can never stop another bot's delivery.
    pub fn unbind(&mut self, bot_id: &str, channel: &str, external_id: &str) -> bool {
        let identity = Self::identity(channel, external_id);
        if self.owners.get(&identity).map(String::as_str) != Some(bot_id) {
            return false;
        }
        self.owners.remove(&identity);
        true
    }

    /// The bot that owns an identity.
    pub fn owner(&self, channel: &str, external_id: &str) -> Option<&str> {
        self.owners
            .get(&Self::identity(channel, external_id))
            .map(String::as_str)
    }

    pub fn is_bound(&self, bot_id: &str, channel: &str, external_id: &str) -> bool {
        self.owner(channel, external_id) == Some(bot_id)
    }

    /// Every identity the bot owns, ordered by channel then identity.
    pub fn bindings_for(&self, bot_id: &str) -> Vec<BotChannelBinding> {
        self.owners
            .iter()
            .filter(|(_, owner)| owner.as_str() == bot_id)
            .map(|((channel, external_id), owner)| BotChannelBinding {
                bot_id: owner.clone(),
                channel: channel.clone(),
                external_id: external_id.clone(),
            })
            .collect()
    }

    /// Remove every identity the bot owns and return them.
    pub fn remove_bot(&mut self, bot_id: &str) -> Vec<BotChannelBinding> {
        let removed = self.bindings_for(bot_id);
        for binding in &removed {
            self.owners
                .remove(&Self::identity(&binding.channel, &binding.external_id));
        }
        removed
    }

    /// Whether any bot still holds an identity on the channel.
    pub fn has_channel(&self, channel: &str) -> bool {
        self.owners
            .keys()
            .any(|(bound, _)| bound.as_str() == channel)
    }

    pub fn len(&self) -> usize {
        self.owners.len()
    }

    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_has_exactly_one_owner() {
        let mut bindings = BotBindings::default();
        assert!(bindings
            .bind(BotChannelBinding::new("bot-a", "telegram", "chat-1"))
            .expect("bind a"));
        assert!(!bindings
            .bind(BotChannelBinding::new("bot-a", "telegram", "chat-1"))
            .expect("rebind a"));
        assert!(bindings
            .bind(BotChannelBinding::new("bot-b", "telegram", "chat-1"))
            .is_err());
        assert_eq!(bindings.owner("telegram", "chat-1"), Some("bot-a"));
    }

    #[test]
    fn unbinding_is_scoped_to_the_owner() {
        let mut bindings = BotBindings::default();
        bindings
            .bind(BotChannelBinding::new("bot-a", "telegram", "chat-1"))
            .expect("bind a");
        assert!(!bindings.unbind("bot-b", "telegram", "chat-1"));
        assert_eq!(bindings.owner("telegram", "chat-1"), Some("bot-a"));
        assert!(bindings.unbind("bot-a", "telegram", "chat-1"));
        assert_eq!(bindings.owner("telegram", "chat-1"), None);
    }

    #[test]
    fn removing_a_bot_returns_only_its_bindings() {
        let mut bindings = BotBindings::default();
        bindings
            .bind(BotChannelBinding::new("bot-a", "telegram", "chat-1"))
            .expect("bind a1");
        bindings
            .bind(BotChannelBinding::new("bot-a", "slack", "workspace-1"))
            .expect("bind a2");
        bindings
            .bind(BotChannelBinding::new("bot-b", "telegram", "chat-2"))
            .expect("bind b");
        let removed = bindings.remove_bot("bot-a");
        assert_eq!(removed.len(), 2);
        assert!(bindings.bindings_for("bot-a").is_empty());
        assert_eq!(bindings.owner("telegram", "chat-2"), Some("bot-b"));
        assert!(bindings.has_channel("telegram"));
    }

    #[test]
    fn empty_fields_are_refused() {
        let mut bindings = BotBindings::default();
        assert_eq!(
            bindings.bind(BotChannelBinding::new(" ", "telegram", "chat-1")),
            Err(BindingError::EmptyField { field: "bot_id" })
        );
        assert_eq!(
            bindings.bind(BotChannelBinding::new("bot-a", "telegram", "")),
            Err(BindingError::EmptyField {
                field: "external_id"
            })
        );
        assert!(bindings.is_empty());
    }
}
