use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_storage_surrealdb::store::ChannelMessageDraft;
use phoenix_storage_surrealdb::Store;
use serde::{Deserialize, Serialize};

use crate::bindings::{BindingError, BotBindings, BotChannelBinding};
use crate::governor::{RateGovernor, RateLimit};
use crate::{DeliveryReceipt, InboundMessage, OutboundMessage};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPrincipal {
    pub channel: String,
    pub sender_id: String,
    pub display_name: Option<String>,
    pub principal_id: Option<String>,
    pub is_bot: bool,
    pub chat_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RespondTo {
    All,
    DmOnly,
    Mention,
    Auto,
}

impl RespondTo {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "all" => RespondTo::All,
            "dm_only" | "dm" => RespondTo::DmOnly,
            "mention" => RespondTo::Mention,
            "auto" => RespondTo::Auto,
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            RespondTo::All => "all",
            RespondTo::DmOnly => "dm_only",
            RespondTo::Mention => "mention",
            RespondTo::Auto => "auto",
        }
    }

    pub fn should_answer(&self, message: &InboundMessage) -> bool {
        match self {
            RespondTo::All => true,
            RespondTo::DmOnly => message.is_direct,
            RespondTo::Mention => message.mentioned_bot,
            RespondTo::Auto => message.is_direct || message.mentioned_bot,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelTarget {
    pub channel: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
}

impl ChannelTarget {
    pub fn new(channel: impl Into<String>, chat_id: impl Into<String>) -> Self {
        Self {
            channel: channel.into(),
            chat_id: chat_id.into(),
            thread_id: None,
        }
    }

    pub fn key(&self) -> String {
        match &self.thread_id {
            Some(thread) => format!("{}:{}:{}", self.channel, self.chat_id, thread),
            None => format!("{}:{}", self.channel, self.chat_id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChannelHealth {
    Ok,
    Degraded { reason: String },
    Unavailable { reason: String },
}

impl ChannelHealth {
    pub fn as_str(&self) -> &'static str {
        match self {
            ChannelHealth::Ok => "ok",
            ChannelHealth::Degraded { .. } => "degraded",
            ChannelHealth::Unavailable { .. } => "unavailable",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    #[error("the channel {0:?} is not configured")]
    NotConfigured(String),
    #[error("the channel {channel:?} refused the message: {reason}")]
    Refused { channel: String, reason: String },
    #[error("the channel {0:?} is not reachable: {1}")]
    Unreachable(String, String),
    #[error("the channel {0:?} timed out")]
    Timeout(String),
    #[error("the message is too large for the channel {0:?}")]
    TooLarge(String),
    #[error("{0}")]
    Storage(String),
    #[error("{0}")]
    Other(String),
}

impl From<PhoenixError> for ChannelError {
    fn from(error: PhoenixError) -> Self {
        match error {
            PhoenixError::Storage(message) => ChannelError::Storage(message),
            other => ChannelError::Other(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub allowed_chats: Vec<String>,
    #[serde(default)]
    pub respond_to: Option<String>,
    #[serde(default)]
    pub rate_per_minute: Option<u32>,
    #[serde(default)]
    pub rate_burst: Option<u32>,
}

#[async_trait]
pub trait ChannelAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    async fn health(&self) -> ChannelHealth;
    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> std::result::Result<DeliveryReceipt, ChannelError>;
    fn supports_polling(&self) -> bool {
        false
    }
    async fn poll(&self) -> std::result::Result<Vec<InboundMessage>, ChannelError> {
        Ok(Vec::new())
    }
}

pub struct ChannelManager {
    store: Store,
    adapters: HashMap<String, Arc<dyn ChannelAdapter>>,
    configs: HashMap<String, ChannelConfig>,
    governor: std::sync::Mutex<RateGovernor>,
    bindings: BotBindings,
}

impl ChannelManager {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            adapters: HashMap::new(),
            configs: HashMap::new(),
            governor: std::sync::Mutex::new(RateGovernor::default()),
            bindings: BotBindings::default(),
        }
    }

    pub fn register(&mut self, adapter: Arc<dyn ChannelAdapter>, config: ChannelConfig) {
        let id = adapter.id().to_string();
        self.register_as(&id, adapter, config);
    }

    pub fn register_as(
        &mut self,
        channel: &str,
        adapter: Arc<dyn ChannelAdapter>,
        config: ChannelConfig,
    ) {
        let mut governor = self
            .governor
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        if let Some(per_minute) = config.rate_per_minute {
            governor = RateGovernor::new(
                per_minute,
                config.rate_burst.unwrap_or(crate::governor::DEFAULT_BURST),
            );
        }
        if let Ok(mut guard) = self.governor.lock() {
            *guard = governor;
        }
        let config = match self.configs.get(channel) {
            Some(existing)
                if config.allowed_users.is_empty() && config.allowed_chats.is_empty() =>
            {
                ChannelConfig {
                    allowed_users: existing.allowed_users.clone(),
                    allowed_chats: existing.allowed_chats.clone(),
                    respond_to: config
                        .respond_to
                        .clone()
                        .or_else(|| existing.respond_to.clone()),
                    ..config
                }
            }
            _ => config,
        };
        self.configs.insert(channel.to_string(), config);
        self.adapters.insert(channel.to_string(), adapter);
    }

    pub fn set_config(&mut self, channel: &str, config: ChannelConfig) {
        self.configs.insert(channel.to_string(), config);
    }

    /// Remove a channel's adapter and configuration so it stops delivering.
    ///
    /// Returns whether an adapter was registered. Queued outbox entries for
    /// the channel fail as "not configured" instead of being delivered by a
    /// transport the operator has disconnected.
    pub fn unregister(&mut self, channel: &str) -> bool {
        self.configs.remove(channel);
        self.adapters.remove(channel).is_some()
    }

    /// Bind an external channel identity to a bot.
    ///
    /// An identity belongs to at most one bot: a second bot's bind is refused
    /// instead of silently stealing the delivery. Returns whether a binding
    /// was created.
    pub fn bind_bot(&mut self, binding: BotChannelBinding) -> Result<bool, BindingError> {
        self.bindings.bind(binding)
    }

    /// Remove one identity from a bot. Another bot cannot unbind it.
    pub fn unbind_bot(&mut self, bot_id: &str, channel: &str, external_id: &str) -> bool {
        self.bindings.unbind(bot_id, channel, external_id)
    }

    /// The bot that owns an external identity, if any.
    pub fn bound_bot(&self, channel: &str, external_id: &str) -> Option<&str> {
        self.bindings.owner(channel, external_id)
    }

    /// Every identity the bot owns.
    pub fn bot_bindings(&self, bot_id: &str) -> Vec<BotChannelBinding> {
        self.bindings.bindings_for(bot_id)
    }

    /// Remove every binding a bot holds and unregister each live adapter that
    /// no remaining bot needs.
    ///
    /// A disconnect that only flips a durable ledger row leaves the adapter in
    /// the registry, so delivery continues until the next restart. This is the
    /// in-process half: once the last bot on a channel is gone, the adapter
    /// leaves the registry and queued entries fail as "not configured".
    pub fn disconnect_bot(&mut self, bot_id: &str) -> Vec<BotChannelBinding> {
        let removed = self.bindings.remove_bot(bot_id);
        let mut channels: Vec<&str> = removed
            .iter()
            .map(|binding| binding.channel.as_str())
            .collect();
        channels.sort_unstable();
        channels.dedup();
        for channel in channels {
            if !self.bindings.has_channel(channel) {
                self.unregister(channel);
            }
        }
        removed
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn channels(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.adapters.keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn adapter(&self, channel: &str) -> Option<Arc<dyn ChannelAdapter>> {
        self.adapters.get(channel).cloned()
    }

    pub fn config(&self, channel: &str) -> Option<&ChannelConfig> {
        self.configs.get(channel)
    }

    pub async fn health(&self) -> Vec<(String, ChannelHealth)> {
        let mut out = Vec::with_capacity(self.adapters.len());
        for (id, adapter) in &self.adapters {
            out.push((id.clone(), adapter.health().await));
        }
        out.sort_by(|left, right| left.0.cmp(&right.0));
        out
    }

    /// Whether the channel admits this principal.
    ///
    /// Every configured allowlist must match: a configured user list admits
    /// only those senders, a configured chat list admits only those chats, and
    /// with both configured a message must be from a listed sender in a listed
    /// chat. A principal with no chat identity never satisfies a chat list.
    pub fn is_allowed(&self, channel: &str, principal: &ChannelPrincipal) -> bool {
        let Some(config) = self.configs.get(channel) else {
            return false;
        };
        if !config.enabled {
            return false;
        }
        if config.allowed_users.is_empty() && config.allowed_chats.is_empty() {
            return false;
        }
        if !config.allowed_users.is_empty()
            && !config
                .allowed_users
                .iter()
                .any(|entry| entry == &principal.sender_id)
        {
            return false;
        }
        if !config.allowed_chats.is_empty() {
            let Some(chat_id) = principal.chat_id.as_deref() else {
                return false;
            };
            if !config.allowed_chats.iter().any(|entry| entry == chat_id) {
                return false;
            }
        }
        true
    }

    pub fn should_answer(&self, channel: &str, message: &InboundMessage) -> bool {
        let respond_to = self
            .configs
            .get(channel)
            .and_then(|config| config.respond_to.as_deref())
            .and_then(RespondTo::parse)
            .unwrap_or(RespondTo::Auto);
        if !self.is_allowed(
            channel,
            &ChannelPrincipal {
                channel: channel.to_string(),
                sender_id: message.sender_id.clone(),
                display_name: message.sender_name.clone(),
                principal_id: None,
                is_bot: false,
                chat_id: Some(message.chat_id.clone()),
            },
        ) {
            return false;
        }
        respond_to.should_answer(message)
    }

    /// The bot that owns an inbound message's channel identity.
    pub fn route_inbound(&self, message: &InboundMessage) -> Option<&str> {
        self.bindings.owner(&message.channel, &message.chat_id)
    }

    /// Whether this bot is the one that should answer the message.
    pub fn should_answer_for_bot(&self, bot_id: &str, message: &InboundMessage) -> bool {
        self.route_inbound(message) == Some(bot_id) && self.should_answer(&message.channel, message)
    }

    pub async fn resolve_thread(
        &self,
        channel: &str,
        chat_id: &str,
        title: &str,
    ) -> Result<ThreadId> {
        if let Some(binding) = self.store.channel_binding(channel, chat_id).await? {
            if binding.active {
                if let Ok(thread_id) = binding.thread_id.parse::<ThreadId>() {
                    return Ok(thread_id);
                }
            }
        }
        let thread_id = ThreadId::new();
        self.store
            .create_thread(thread_id, Some(title), None)
            .await?;
        self.store
            .bind_channel(channel, chat_id, thread_id, None, None, Some(title))
            .await?;
        Ok(thread_id)
    }

    pub async fn enqueue(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
        idempotency_key: Option<&str>,
    ) -> std::result::Result<(), ChannelError> {
        let payload = serde_json::to_string(message)
            .map_err(|error| ChannelError::Other(error.to_string()))?;
        self.store
            .enqueue_delivery(&target.channel, &target.chat_id, &payload, idempotency_key)
            .await?;
        Ok(())
    }

    pub async fn flush_outbox(&self) -> Result<usize> {
        let due = self.store.due_deliveries(50).await?;
        let mut sent = 0usize;
        for entry in due {
            let Some(adapter) = self.adapter(&entry.channel) else {
                self.store
                    .finish_delivery(
                        &entry.id,
                        false,
                        Some("the channel is not configured"),
                        None,
                    )
                    .await?;
                continue;
            };
            let message: OutboundMessage = match serde_json::from_str(&entry.payload) {
                Ok(message) => message,
                Err(error) => {
                    self.store
                        .finish_delivery(
                            &entry.id,
                            false,
                            Some(&format!("the queued message is unreadable: {error}")),
                            None,
                        )
                        .await?;
                    continue;
                }
            };
            let target = ChannelTarget::new(entry.channel.clone(), entry.chat_id.clone());
            match self
                .deliver_with_governor(&adapter, &target, &message)
                .await
            {
                Ok(_) => {
                    self.store
                        .finish_delivery(&entry.id, true, None, None)
                        .await?;
                    sent += 1;
                }
                Err(error) => {
                    let retry = match &error {
                        ChannelError::Timeout(_) => 30,
                        ChannelError::Refused { .. } => 120,
                        _ => 60,
                    };
                    self.store
                        .finish_delivery(&entry.id, false, Some(&error.to_string()), Some(retry))
                        .await?;
                }
            }
        }
        Ok(sent)
    }

    async fn deliver_with_governor(
        &self,
        adapter: &Arc<dyn ChannelAdapter>,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> std::result::Result<DeliveryReceipt, ChannelError> {
        let decision = {
            let mut governor = self
                .governor
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            let decision = governor.take(&target.channel);
            if let Ok(mut guard) = self.governor.lock() {
                *guard = governor;
            }
            decision
        };
        if let RateLimit::Delayed(delay) = decision {
            tracing::debug!(channel = %target.channel, ?delay, "the channel rate limit delayed a message");
        }
        adapter.deliver(target, message).await
    }

    pub async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> std::result::Result<DeliveryReceipt, ChannelError> {
        let adapter = self
            .adapter(&target.channel)
            .ok_or_else(|| ChannelError::NotConfigured(target.channel.clone()))?;
        self.deliver_with_governor(&adapter, target, message).await
    }

    /// Deliver on behalf of a bot.
    ///
    /// The target identity must be bound to the bot: a bot without a binding
    /// sends nothing, and a bot never delivers another bot's traffic.
    pub async fn deliver_for_bot(
        &self,
        bot_id: &str,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> std::result::Result<DeliveryReceipt, ChannelError> {
        match self.bindings.owner(&target.channel, &target.chat_id) {
            Some(owner) if owner == bot_id => {}
            Some(_) => {
                return Err(ChannelError::Refused {
                    channel: target.channel.clone(),
                    reason: "the target identity is bound to another bot".to_string(),
                })
            }
            None => {
                return Err(ChannelError::Refused {
                    channel: target.channel.clone(),
                    reason: format!("the bot {bot_id:?} has no binding for this target"),
                })
            }
        }
        let adapter = self
            .adapter(&target.channel)
            .ok_or_else(|| ChannelError::NotConfigured(target.channel.clone()))?;
        self.deliver_with_governor(&adapter, target, message).await
    }

    pub async fn record_inbound(
        &self,
        message: &InboundMessage,
        thread_id: ThreadId,
    ) -> Result<String> {
        let row = self
            .store
            .record_channel_message(ChannelMessageDraft {
                channel: &message.channel,
                chat_id: &message.chat_id,
                direction: "inbound",
                thread_id: Some(thread_id),
                run_id: None,
                message_id: message.message_id.as_deref(),
                body: Some(&message.text),
                media_kind: message.media_kind.as_deref(),
                media_ref: message.media_ref.as_deref(),
                idempotency_key: message.idempotency_key.as_deref(),
            })
            .await?;
        Ok(row.id)
    }
}

pub fn retry_backoff(attempts: i64) -> Duration {
    let seconds = 30i64.saturating_mul(2i64.saturating_pow(attempts.clamp(0, 6) as u32));
    Duration::from_secs(seconds.clamp(30, 3600) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeAdapter;

    #[async_trait]
    impl ChannelAdapter for FakeAdapter {
        fn id(&self) -> &'static str {
            "fake"
        }
        fn display_name(&self) -> &'static str {
            "Fake"
        }
        async fn health(&self) -> ChannelHealth {
            ChannelHealth::Ok
        }
        async fn deliver(
            &self,
            _target: &ChannelTarget,
            _message: &OutboundMessage,
        ) -> std::result::Result<DeliveryReceipt, ChannelError> {
            Ok(DeliveryReceipt {
                message_id: Some("1".into()),
                timestamp: None,
            })
        }
    }

    fn inbound(sender: &str, direct: bool, mentioned: bool) -> InboundMessage {
        InboundMessage {
            channel: "fake".into(),
            chat_id: "c1".into(),
            thread_id: None,
            message_id: None,
            sender_id: sender.into(),
            sender_name: None,
            text: "hello".into(),
            media_kind: None,
            media_ref: None,
            mentioned_bot: mentioned,
            is_direct: direct,
            idempotency_key: None,
        }
    }

    fn manager() -> ChannelManager {
        let mut manager = ChannelManager::new(
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:")).expect("store"),
        );
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: true,
                allowed_users: vec!["u1".into()],
                respond_to: Some("auto".into()),
                ..ChannelConfig::default()
            },
        );
        manager
    }

    #[test]
    fn an_identity_on_the_allowlist_may_talk() {
        let manager = manager();
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "u1".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: None,
        };
        assert!(manager.is_allowed("fake", &principal));
    }

    #[test]
    fn an_identity_off_the_allowlist_may_not_talk() {
        let manager = manager();
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "stranger".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: None,
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn a_chat_only_allowlist_admits_nobody_without_a_chat_identity() {
        let mut manager = manager();
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: true,
                allowed_users: Vec::new(),
                allowed_chats: vec!["c1".into()],
                ..ChannelConfig::default()
            },
        );
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "u1".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: None,
        };
        assert!(
            !manager.is_allowed("fake", &principal),
            "a chat-only allowlist has no chat identity to match and must fail closed"
        );
    }

    fn chat_only_manager() -> ChannelManager {
        let mut manager = manager();
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: true,
                allowed_users: Vec::new(),
                allowed_chats: vec!["c1".into()],
                ..ChannelConfig::default()
            },
        );
        manager
    }

    #[test]
    fn a_chat_only_allowlist_admits_a_sender_in_the_listed_chat() {
        let manager = chat_only_manager();
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "anyone".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: Some("c1".into()),
        };
        assert!(manager.is_allowed("fake", &principal));
    }

    #[test]
    fn a_chat_only_allowlist_refuses_a_sender_in_another_chat() {
        let manager = chat_only_manager();
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "anyone".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: Some("c2".into()),
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn a_listed_sender_in_an_unlisted_chat_is_refused() {
        let mut manager = manager();
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: true,
                allowed_users: vec!["u1".into()],
                allowed_chats: vec!["c1".into()],
                ..ChannelConfig::default()
            },
        );
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "u1".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: Some("c2".into()),
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn an_unlisted_sender_in_a_listed_chat_is_refused() {
        let mut manager = manager();
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: true,
                allowed_users: vec!["u1".into()],
                allowed_chats: vec!["c1".into()],
                ..ChannelConfig::default()
            },
        );
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "stranger".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: Some("c1".into()),
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn should_answer_enforces_the_chat_allowlist() {
        let manager = chat_only_manager();
        assert!(manager.should_answer("fake", &inbound("anyone", true, false)));
        let elsewhere = InboundMessage {
            chat_id: "c2".into(),
            ..inbound("anyone", true, false)
        };
        assert!(!manager.should_answer("fake", &elsewhere));
    }

    #[test]
    fn re_registering_with_an_explicit_empty_allowlist_clears_the_old_one() {
        let mut manager = manager();
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "u1".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: None,
        };
        assert!(manager.is_allowed("fake", &principal));
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: true,
                allowed_users: Vec::new(),
                allowed_chats: Vec::new(),
                respond_to: None,
                ..ChannelConfig::default()
            },
        );
        let stored = manager
            .config("fake")
            .expect("the channel stays registered");
        assert!(
            stored.allowed_users.is_empty() && stored.allowed_chats.is_empty(),
            "an explicit empty allowlist must replace the old one, not merge: {stored:?}"
        );
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn an_enabled_channel_with_an_empty_allowlist_answers_nobody() {
        let mut manager = manager();
        assert!(manager.unregister("fake"));
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: true,
                allowed_users: Vec::new(),
                allowed_chats: Vec::new(),
                respond_to: None,
                ..ChannelConfig::default()
            },
        );
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "u1".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: None,
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn unregistering_a_channel_stops_its_delivery() {
        let mut manager = manager();
        assert!(manager.adapter("fake").is_some());
        assert!(manager.unregister("fake"));
        assert!(manager.adapter("fake").is_none());
        assert!(manager.config("fake").is_none());
        assert!(!manager.unregister("fake"));
    }

    #[test]
    fn a_disabled_channel_answers_nobody() {
        let mut manager = manager();
        manager.register(
            Arc::new(FakeAdapter),
            ChannelConfig {
                enabled: false,
                allowed_users: vec!["u1".into()],
                respond_to: None,
                ..ChannelConfig::default()
            },
        );
        let principal = ChannelPrincipal {
            channel: "fake".into(),
            sender_id: "u1".into(),
            display_name: None,
            principal_id: None,
            is_bot: false,
            chat_id: None,
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn the_group_filter_answers_a_mention_but_not_a_stranger() {
        let manager = manager();
        assert!(manager.should_answer("fake", &inbound("u1", false, true)));
        assert!(!manager.should_answer("fake", &inbound("u1", false, false)));
        assert!(manager.should_answer("fake", &inbound("u1", true, false)));
        assert!(!manager.should_answer("fake", &inbound("stranger", true, true)));
    }

    #[test]
    fn the_respond_to_modes_parse_and_behave() {
        assert_eq!(RespondTo::parse("dm_only"), Some(RespondTo::DmOnly));
        assert_eq!(RespondTo::parse("nonsense"), None);
        assert!(RespondTo::All.should_answer(&inbound("u1", false, false)));
        assert!(!RespondTo::DmOnly.should_answer(&inbound("u1", false, true)));
        assert!(RespondTo::Mention.should_answer(&inbound("u1", false, true)));
    }

    #[test]
    fn the_backoff_grows_and_is_capped() {
        assert_eq!(retry_backoff(0).as_secs(), 30);
        assert_eq!(retry_backoff(1).as_secs(), 60);
        assert_eq!(retry_backoff(2).as_secs(), 120);
        assert!(retry_backoff(20).as_secs() <= 3600);
    }

    struct RecordingAdapter {
        delivered: std::sync::Mutex<Vec<String>>,
    }

    impl RecordingAdapter {
        fn new() -> Self {
            Self {
                delivered: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn delivered(&self) -> Vec<String> {
            match self.delivered.lock() {
                Ok(log) => log.clone(),
                Err(poisoned) => poisoned.into_inner().clone(),
            }
        }
    }

    #[async_trait]
    impl ChannelAdapter for RecordingAdapter {
        fn id(&self) -> &'static str {
            "fake"
        }
        fn display_name(&self) -> &'static str {
            "Recording fake"
        }
        async fn health(&self) -> ChannelHealth {
            ChannelHealth::Ok
        }
        async fn deliver(
            &self,
            target: &ChannelTarget,
            _message: &OutboundMessage,
        ) -> std::result::Result<DeliveryReceipt, ChannelError> {
            match self.delivered.lock() {
                Ok(mut log) => log.push(target.key()),
                Err(poisoned) => poisoned.into_inner().push(target.key()),
            }
            Ok(DeliveryReceipt {
                message_id: None,
                timestamp: None,
            })
        }
    }

    fn recording_manager() -> (ChannelManager, std::sync::Arc<RecordingAdapter>) {
        let mut manager = ChannelManager::new(
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:")).expect("store"),
        );
        let adapter = std::sync::Arc::new(RecordingAdapter::new());
        manager.register(
            adapter.clone(),
            ChannelConfig {
                enabled: true,
                allowed_users: vec!["u1".into()],
                respond_to: Some("auto".into()),
                ..ChannelConfig::default()
            },
        );
        (manager, adapter)
    }

    fn a_text() -> OutboundMessage {
        OutboundMessage::Text {
            text: "hello".into(),
        }
    }

    #[test]
    fn a_delivery_reaches_only_the_bot_that_owns_the_identity() {
        let (mut manager, adapter) = recording_manager();
        manager
            .bind_bot(BotChannelBinding::new("bot-a", "fake", "c1"))
            .expect("bind a");
        manager
            .bind_bot(BotChannelBinding::new("bot-b", "fake", "c2"))
            .expect("bind b");

        crate::futures_block_on(manager.deliver_for_bot(
            "bot-a",
            &ChannelTarget::new("fake", "c1"),
            &a_text(),
        ))
        .expect("bot a delivers on its own identity");
        assert_eq!(adapter.delivered(), vec!["fake:c1".to_string()]);

        let refused = crate::futures_block_on(manager.deliver_for_bot(
            "bot-b",
            &ChannelTarget::new("fake", "c1"),
            &a_text(),
        ));
        assert!(
            matches!(refused, Err(ChannelError::Refused { .. })),
            "bot b must never receive bot a's delivery: {refused:?}"
        );
        assert_eq!(
            adapter.delivered(),
            vec!["fake:c1".to_string()],
            "the refused delivery must not reach any adapter"
        );

        crate::futures_block_on(manager.deliver_for_bot(
            "bot-b",
            &ChannelTarget::new("fake", "c2"),
            &a_text(),
        ))
        .expect("bot b delivers on its own identity");
        assert_eq!(
            adapter.delivered(),
            vec!["fake:c1".to_string(), "fake:c2".to_string()]
        );
    }

    #[test]
    fn unbinding_a_bot_stops_its_delivery() {
        let (mut manager, adapter) = recording_manager();
        manager
            .bind_bot(BotChannelBinding::new("bot-a", "fake", "c1"))
            .expect("bind a");
        assert!(manager.unbind_bot("bot-a", "fake", "c1"));
        let refused = crate::futures_block_on(manager.deliver_for_bot(
            "bot-a",
            &ChannelTarget::new("fake", "c1"),
            &a_text(),
        ));
        assert!(matches!(refused, Err(ChannelError::Refused { .. })));
        assert!(adapter.delivered().is_empty());
        assert!(!manager.unbind_bot("bot-a", "fake", "c1"));
    }

    #[test]
    fn a_bot_cannot_claim_or_unbind_another_bots_identity() {
        let (mut manager, _adapter) = recording_manager();
        manager
            .bind_bot(BotChannelBinding::new("bot-a", "fake", "c1"))
            .expect("bind a");
        assert!(manager
            .bind_bot(BotChannelBinding::new("bot-b", "fake", "c1"))
            .is_err());
        assert!(!manager.unbind_bot("bot-b", "fake", "c1"));
        assert_eq!(manager.bound_bot("fake", "c1"), Some("bot-a"));
    }

    #[test]
    fn an_inbound_message_is_answered_by_its_owning_bot_only() {
        let (mut manager, _adapter) = recording_manager();
        manager
            .bind_bot(BotChannelBinding::new("bot-a", "fake", "c1"))
            .expect("bind a");
        manager
            .bind_bot(BotChannelBinding::new("bot-b", "fake", "c2"))
            .expect("bind b");
        let on_c1 = inbound("u1", true, false);
        let on_c2 = InboundMessage {
            chat_id: "c2".into(),
            ..inbound("u1", true, false)
        };
        assert!(manager.should_answer_for_bot("bot-a", &on_c1));
        assert!(!manager.should_answer_for_bot("bot-b", &on_c1));
        assert!(manager.should_answer_for_bot("bot-b", &on_c2));
        assert!(!manager.should_answer_for_bot("bot-a", &on_c2));
    }

    #[test]
    fn disconnecting_the_last_bot_unregisters_the_live_adapter() {
        let (mut manager, _adapter) = recording_manager();
        manager
            .bind_bot(BotChannelBinding::new("bot-a", "fake", "c1"))
            .expect("bind a");
        manager
            .bind_bot(BotChannelBinding::new("bot-b", "fake", "c2"))
            .expect("bind b");
        assert_eq!(manager.disconnect_bot("bot-a").len(), 1);
        assert!(
            manager.adapter("fake").is_some(),
            "the adapter stays while another bot still has a binding"
        );
        assert_eq!(manager.disconnect_bot("bot-b").len(), 1);
        assert!(
            manager.adapter("fake").is_none(),
            "the last disconnect must unregister the live adapter, not wait for a restart"
        );
    }
}
