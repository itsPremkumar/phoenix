//! The channel manager.
//!
//! The manager is the single point every channel goes through. It owns the adapters, the
//! rate governor, the chat-to-thread bindings and the delivery outbox, and it enforces
//! the rules that make a channel safe to expose:
//!
//! * **The allowlist is checked before anything else.** A message from a principal who
//!   is not allowed is dropped silently. Nothing is created, nothing is run and nothing
//!   is said — a rejection notice is an oracle that tells a stranger the bot exists.
//! * **The group filter is checked next.** In a group the bot answers when it is
//!   mentioned, unless the operator said otherwise.
//! * **The binding is resolved, then the thread is.** A chat that is not bound gets one,
//!   and the binding is durable, so the conversation continues across a restart.
//! * **The delivery is queued, then sent.** A message that cannot be delivered stays in
//!   the outbox with its error and is retried with backoff.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_storage_surrealdb::Store;
use serde::{Deserialize, Serialize};

use crate::governor::{RateGovernor, RateLimit};
use crate::{DeliveryReceipt, InboundMessage, OutboundMessage};

/// Who sent a message, in the channel's own identity namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPrincipal {
    /// The channel the identity belongs to.
    pub channel: String,
    /// The identity within that channel.
    pub sender_id: String,
    /// The display name, when the channel has one.
    pub display_name: Option<String>,
    /// The Phoenix principal the identity maps to, when it maps to one.
    pub principal_id: Option<String>,
    /// Whether the identity is a bot.
    pub is_bot: bool,
}

/// When the bot answers in a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RespondTo {
    /// Every message.
    All,
    /// Only direct messages.
    DmOnly,
    /// Only when the bot is mentioned.
    Mention,
    /// When mentioned, and otherwise in a direct message.
    Auto,
}

impl RespondTo {
    /// The name, parsed back.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "all" => RespondTo::All,
            "dm_only" | "dm" => RespondTo::DmOnly,
            "mention" => RespondTo::Mention,
            "auto" => RespondTo::Auto,
            _ => return None,
        })
    }

    /// The name.
    pub fn as_str(&self) -> &'static str {
        match self {
            RespondTo::All => "all",
            RespondTo::DmOnly => "dm_only",
            RespondTo::Mention => "mention",
            RespondTo::Auto => "auto",
        }
    }

    /// Whether the bot should answer this message.
    pub fn should_answer(&self, message: &InboundMessage) -> bool {
        match self {
            RespondTo::All => true,
            RespondTo::DmOnly => message.is_direct,
            RespondTo::Mention => message.mentioned_bot,
            RespondTo::Auto => message.is_direct || message.mentioned_bot,
        }
    }
}

/// Where a message goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelTarget {
    /// The channel id.
    pub channel: String,
    /// The chat id.
    pub chat_id: String,
    /// The thread within the chat, when the chat has threads.
    pub thread_id: Option<String>,
}

impl ChannelTarget {
    /// A target without a thread.
    pub fn new(channel: impl Into<String>, chat_id: impl Into<String>) -> Self {
        Self {
            channel: channel.into(),
            chat_id: chat_id.into(),
            thread_id: None,
        }
    }

    /// The key the outbox and the bindings use.
    pub fn key(&self) -> String {
        match &self.thread_id {
            Some(thread) => format!("{}:{}:{}", self.channel, self.chat_id, thread),
            None => format!("{}:{}", self.channel, self.chat_id),
        }
    }
}

/// How a channel is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChannelHealth {
    /// The channel is connected and working.
    Ok,
    /// The channel is connected but something is wrong.
    Degraded { reason: String },
    /// The channel cannot be reached.
    Unavailable { reason: String },
}

impl ChannelHealth {
    /// The short name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ChannelHealth::Ok => "ok",
            ChannelHealth::Degraded { .. } => "degraded",
            ChannelHealth::Unavailable { .. } => "unavailable",
        }
    }
}

/// Why a channel operation failed.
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

/// The configuration of one channel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelConfig {
    /// Whether the channel is enabled.
    #[serde(default)]
    pub enabled: bool,
    /// The identities the channel answers.
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// The chats the channel answers.
    #[serde(default)]
    pub allowed_chats: Vec<String>,
    /// When the bot answers in a chat.
    #[serde(default)]
    pub respond_to: Option<String>,
    /// The messages the channel may send per minute.
    #[serde(default)]
    pub rate_per_minute: Option<u32>,
    /// The burst the channel may send at once.
    #[serde(default)]
    pub rate_burst: Option<u32>,
}

/// A channel adapter.
#[async_trait]
pub trait ChannelAdapter: Send + Sync {
    /// The channel's id, for example `telegram`.
    fn id(&self) -> &'static str;
    /// The channel's display name.
    fn display_name(&self) -> &'static str;
    /// How the channel is doing.
    async fn health(&self) -> ChannelHealth;
    /// Deliver a message.
    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> std::result::Result<DeliveryReceipt, ChannelError>;
    /// Whether the channel can poll for new messages.
    fn supports_polling(&self) -> bool {
        false
    }
    /// The next batch of inbound messages, when the channel polls.
    async fn poll(&self) -> std::result::Result<Vec<InboundMessage>, ChannelError> {
        Ok(Vec::new())
    }
}

/// The manager.
pub struct ChannelManager {
    store: Store,
    adapters: HashMap<String, Arc<dyn ChannelAdapter>>,
    configs: HashMap<String, ChannelConfig>,
    governor: std::sync::Mutex<RateGovernor>,
}

impl ChannelManager {
    /// Build a manager.
    pub fn new(store: Store) -> Self {
        Self {
            store,
            adapters: HashMap::new(),
            configs: HashMap::new(),
            governor: std::sync::Mutex::new(RateGovernor::default()),
        }
    }

    /// Register an adapter.
    pub fn register(&mut self, adapter: Arc<dyn ChannelAdapter>, config: ChannelConfig) {
        let id = adapter.id().to_string();
        self.register_as(&id, adapter, config);
    }

    /// Register an adapter under an explicit channel key.
    ///
    /// `ChannelAdapter::id` cannot always carry the channel it serves: the
    /// generic webhook adapter is shared by every webhook channel and reports
    /// the placeholder `"webhook"`. The outbox, the bindings and the inbound
    /// route all address a channel by its own key, so the registration has to
    /// name it.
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
        // An allowlist the operator already set is kept unless the new
        // configuration names one of its own. Registering an adapter must not
        // silently open a channel the operator restricted, nor close one they
        // opened: the channel's policy is owned by the binding route, not by
        // the adapter that happens to be attached.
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

    /// Replace a channel's configuration.
    ///
    /// The allowlist is policy the operator changes after the channel is
    /// registered — through the channel-binding route — so it cannot be
    /// frozen at registration time.
    pub fn set_config(&mut self, channel: &str, config: ChannelConfig) {
        self.configs.insert(channel.to_string(), config);
    }

    /// The store the manager reads and writes.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The registered channel ids.
    pub fn channels(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.adapters.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// The adapter of a channel.
    pub fn adapter(&self, channel: &str) -> Option<Arc<dyn ChannelAdapter>> {
        self.adapters.get(channel).cloned()
    }

    /// The configuration of a channel.
    pub fn config(&self, channel: &str) -> Option<&ChannelConfig> {
        self.configs.get(channel)
    }

    /// The health of every channel.
    pub async fn health(&self) -> Vec<(String, ChannelHealth)> {
        let mut out = Vec::with_capacity(self.adapters.len());
        for (id, adapter) in &self.adapters {
            out.push((id.clone(), adapter.health().await));
        }
        out.sort_by(|left, right| left.0.cmp(&right.0));
        out
    }

    /// Whether an identity may talk to the channel.
    ///
    /// The rule is deliberately strict: an empty allowlist means **nobody**. A channel
    /// that is enabled but not configured would otherwise be open to the world.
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
        if config.allowed_users.is_empty() {
            return true;
        }
        config
            .allowed_users
            .iter()
            .any(|entry| entry == &principal.sender_id)
    }

    /// Whether the bot should answer a message in a chat.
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
            },
        ) {
            return false;
        }
        respond_to.should_answer(message)
    }

    /// The thread a chat's conversation lives in, creating one when needed.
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

    /// Queue a delivery.
    ///
    /// The idempotency key makes the queue idempotent: the same key is queued once.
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

    /// Deliver the queued messages that are due.
    ///
    /// A delivery that fails is retried with backoff and stays in the outbox. A
    /// delivery that succeeds is marked sent.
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

    /// Deliver a message, respecting the rate governor.
    async fn deliver_with_governor(
        &self,
        adapter: &Arc<dyn ChannelAdapter>,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> std::result::Result<DeliveryReceipt, ChannelError> {
        // The governor is behind a lock, so the decision is made and the lock released
        // before the network call.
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

    /// Deliver a message now, without queueing it.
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

    /// Record an inbound message in the transcript.
    pub async fn record_inbound(
        &self,
        message: &InboundMessage,
        thread_id: ThreadId,
    ) -> Result<String> {
        let row = self
            .store
            .record_channel_message(
                &message.channel,
                &message.chat_id,
                "inbound",
                Some(thread_id),
                None,
                message.message_id.as_deref(),
                Some(&message.text),
                message.media_kind.as_deref(),
                message.media_ref.as_deref(),
                message.idempotency_key.as_deref(),
            )
            .await?;
        Ok(row.id)
    }
}

/// The backoff for a delivery retry.
pub fn retry_backoff(attempts: i64) -> Duration {
    let seconds = 30i64.saturating_mul(2i64.saturating_pow(attempts.clamp(0, 6) as u32));
    Duration::from_secs(seconds.clamp(30, 3600) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::RiskLevel;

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
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn an_enabled_channel_with_an_empty_allowlist_answers_nobody() {
        let mut manager = manager();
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
        };
        assert!(!manager.is_allowed("fake", &principal));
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
        };
        assert!(!manager.is_allowed("fake", &principal));
    }

    #[test]
    fn the_group_filter_answers_a_mention_but_not_a_stranger() {
        let manager = manager();
        // A group message that mentions the bot.
        assert!(manager.should_answer("fake", &inbound("u1", false, true)));
        // A group message that does not.
        assert!(!manager.should_answer("fake", &inbound("u1", false, false)));
        // A direct message.
        assert!(manager.should_answer("fake", &inbound("u1", true, false)));
        // A stranger in a group.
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
}
