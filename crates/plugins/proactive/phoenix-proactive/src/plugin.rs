//! Proactive Plugin Lifecycle Registration.
//!
//! The plugin is the seam between the host and the engine. On activation it
//! validates the operator's settings, builds the engine over shared handles,
//! registers the inbox and engine as host services, binds the agent-facing
//! tools, and starts the tick loop **under the host's supervision** — never as
//! a detached task. On deactivation or host shutdown the loop stops and the
//! engine pauses; nothing leaks past the host's cancellation token.
//!
//! Registration denials are not activation failures: a host that did not grant
//! `services.register` simply does not expose the handles, and the plugin says
//! so in its logs rather than pretending nothing happened. What *is* fatal is
//! the tick loop failing to be supervised — an engine nobody runs is worse
//! than no engine.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::RwLock;

use crate::attention::AttentionState;
use crate::dispatch::CardDispatcher;
use crate::engine::{MetricSnapshot, ProactiveEngine, TickInput};
use crate::feedback::{FeedbackDecision, SensitivityModel};
use crate::inbox::{SuggestionInbox, SuggestionStatus};
use crate::judgment::ModelCall;
use crate::policy::ProactiveConfig;
use crate::signal::SignalKind;

/// The operator's settings for this plugin. Every field optional; every value
/// validated before anything is built.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProactivePluginSettings {
    /// Whether the engine starts enabled.
    pub enabled: bool,
    /// Seconds between ticks, clamped to 1..=3600 at use.
    pub tick_seconds: u64,
    /// The daily attention budget.
    pub attention_budget: u32,
}

impl Default for ProactivePluginSettings {
    fn default() -> Self {
        ProactivePluginSettings {
            enabled: true,
            tick_seconds: 20,
            attention_budget: 12,
        }
    }
}

/// What the plugin owns between activate and deactivate.
struct ActiveProactive {
    engine: Arc<ProactiveEngine>,
    #[allow(dead_code)]
    inbox: Arc<SuggestionInbox>,
    #[allow(dead_code)]
    config: Arc<RwLock<ProactiveConfig>>,
}

pub struct ProactivePlugin {
    active: RwLock<Option<ActiveProactive>>,
    stopping: Arc<AtomicBool>,
    dispatcher: Option<Arc<dyn CardDispatcher>>,
    model_call: Option<ModelCall>,
}

impl Default for ProactivePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ProactivePlugin {
    pub const ID: &'static str = "phoenix.proactive.core";
    pub const INBOX_SERVICE: &'static str = "phoenix.proactive.inbox";
    pub const ENGINE_SERVICE: &'static str = "phoenix.proactive.engine";

    pub fn new() -> Self {
        ProactivePlugin {
            active: RwLock::new(None),
            stopping: Arc::new(AtomicBool::new(false)),
            dispatcher: None,
            model_call: None,
        }
    }

    /// Attach a [`CardDispatcher`] (such as the Kanban dispatcher) to be wired
    /// into the [`ProactiveEngine`] upon plugin activation.
    pub fn with_dispatcher(mut self, dispatcher: Arc<dyn CardDispatcher>) -> Self {
        self.dispatcher = Some(dispatcher);
        self
    }

    /// Attach a [`ModelCall`] judge to be wired into the [`ProactiveEngine`]
    /// upon plugin activation.
    pub fn with_model_call(mut self, model_call: ModelCall) -> Self {
        self.model_call = Some(model_call);
        self
    }

    /// Returns the active [`ProactiveEngine`] once activated.
    pub async fn engine(&self) -> Option<Arc<ProactiveEngine>> {
        self.active
            .read()
            .await
            .as_ref()
            .map(|a| Arc::clone(&a.engine))
    }

    /// Returns the active [`SuggestionInbox`] once activated.
    pub async fn inbox(&self) -> Option<Arc<SuggestionInbox>> {
        self.active
            .read()
            .await
            .as_ref()
            .map(|a| Arc::clone(&a.inbox))
    }

    /// Validate settings without activating — also called by the host before
    /// activation through [`PhoenixPlugin::validate_settings`].
    pub fn validate(settings: &Value) -> Result<ProactivePluginSettings, String> {
        let settings: ProactivePluginSettings = serde_json::from_value(settings.clone())
            .map_err(|error| format!("invalid proactive plugin settings: {error}"))?;
        if settings.tick_seconds == 0 || settings.tick_seconds > 3600 {
            return Err(format!(
                "tick_seconds must be 1..=3600, got {}",
                settings.tick_seconds
            ));
        }
        if settings.attention_budget > 1000 {
            return Err(format!(
                "attention_budget must be at most 1000, got {}",
                settings.attention_budget
            ));
        }
        Ok(settings)
    }
}

#[async_trait]
impl PhoenixPlugin for ProactivePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("proactive", "mandates"));
        manifest.capabilities.extend([
            "proactive.watch".into(),
            "proactive.mandate.eval".into(),
            "proactive.inbox.manage".into(),
            "proactive.changefeed.consume".into(),
            "proactive.attention.manage".into(),
            "proactive.insight.read".into(),
            "proactive.predict.read".into(),
            "proactive.trust.read".into(),
            "proactive.goal.manage".into(),
            "proactive.trigger.register".into(),
            "proactive.anomaly.watch".into(),
            "proactive.feedback.learn".into(),
            "proactive.eval.replay".into(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
            "tasks.spawn".to_string(),
            "routes.register".to_string(),
        ]);
        manifest
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        Self::validate(settings).map(|_| ())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let settings = Self::validate(context.settings())?;
        let config = Arc::new(RwLock::new(ProactiveConfig {
            enabled: settings.enabled,
            ..ProactiveConfig::default()
        }));
        let inbox = Arc::new(SuggestionInbox::new());
        let sensitivity = Arc::new(RwLock::new(SensitivityModel::default()));
        let engine = Arc::new(ProactiveEngine::new(
            Arc::clone(&inbox),
            Arc::clone(&config),
            Arc::clone(&sensitivity),
        ));
        engine.set_attention_budget(settings.attention_budget).await;
        if let Some(dispatcher) = &self.dispatcher {
            engine.set_dispatcher(Some(Arc::clone(dispatcher))).await;
        }
        if let Some(model_call) = &self.model_call {
            engine.attach_model_call(Some(Arc::clone(model_call))).await;
        }

        // Unlike the visibility registrations below, the inbox's HTTP surface is plugin-owned
        // and required: the API host mounts this contribution behind its shared auth and
        // request-bounds policy, and a host that cannot mount it fails this activation instead
        // of reporting a surfaceless inbox.
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::router::create_router_with_engine(
                    Arc::clone(&inbox),
                    Some(Arc::clone(&engine)),
                ),
            )
            .map_err(|error| error.to_string())?;

        // Visibility registrations: denied grants are logged, not fatal.
        if let Err(error) = context.register_service("phoenix.proactive.inbox", Arc::clone(&inbox))
        {
            tracing::warn!(plugin = Self::ID, %error, "inbox service not registered (grant denied?)");
        }
        if let Err(error) =
            context.register_service("phoenix.proactive.engine", Arc::clone(&engine))
        {
            tracing::warn!(plugin = Self::ID, %error, "engine service not registered (grant denied?)");
        }
        for tool in [
            Arc::new(ProactiveInboxTool {
                engine: Arc::clone(&engine),
            }) as Arc<dyn PhoenixTool>,
            Arc::new(ProactiveAttentionTool {
                engine: Arc::clone(&engine),
            }) as Arc<dyn PhoenixTool>,
            Arc::new(ProactiveFeedbackTool {
                engine: Arc::clone(&engine),
            }) as Arc<dyn PhoenixTool>,
        ] {
            if let Err(error) = context.register_tool(tool) {
                tracing::warn!(plugin = Self::ID, %error, "tool not registered (grant denied?)");
            }
        }

        // The supervised tick loop. If the host cannot supervise it, the
        // engine would be an unused object — refuse the activation instead.
        let loop_engine = Arc::clone(&engine);
        let cancellation = context.cancellation();
        let tick_seconds = settings.tick_seconds.clamp(1, 3600);
        context
            .spawn_task(async move {
                let mut interval =
                    tokio::time::interval(std::time::Duration::from_secs(tick_seconds));
                loop {
                    tokio::select! {
                        _ = cancellation.cancelled() => break,
                        _ = interval.tick() => {
                            if !loop_engine.is_running() {
                                continue;
                            }
                            let _report = loop_engine.tick_full(TickInput::default()).await;
                        }
                    }
                }
                tracing::info!(plugin = ProactivePlugin::ID, "proactive tick loop stopped");
            })
            .map_err(|error| format!("proactive tick loop could not be supervised: {error}"))?;

        // Host shutdown pauses the engine even if deactivate never runs.
        let shutdown_engine = Arc::clone(&engine);
        let _ = context.on_shutdown(async move {
            shutdown_engine.set_running(false);
            Ok(())
        });

        *self.active.write().await = Some(ActiveProactive {
            engine,
            inbox,
            config,
        });
        self.stopping
            .store(false, std::sync::atomic::Ordering::SeqCst);
        tracing::info!(plugin = Self::ID, "activated Phoenix Proactive Plugin");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        let active = self.active.read().await;
        let Some(active) = active.as_ref() else {
            return Err("proactive plugin is not activated".to_string());
        };
        let status = active.engine.status().await;
        if !status.running {
            return Err("proactive engine is paused".to_string());
        }
        let config = active.config.read().await;
        let max_age = chrono::Duration::seconds((config.tick_seconds * 5).max(60) as i64);
        match status
            .last_tick_at
            .as_deref()
            .and_then(|stamp| chrono::DateTime::parse_from_rfc3339(stamp).ok())
        {
            Some(last) if chrono::Utc::now() - last.with_timezone(&chrono::Utc) > max_age => {
                Err(format!(
                    "the proactive engine has not ticked since {}",
                    status.last_tick_at.clone().unwrap_or_default()
                ))
            }
            _ => Ok(()),
        }
    }

    async fn deactivate(&self) -> Result<(), String> {
        if let Some(active) = self.active.write().await.take() {
            active.engine.set_running(false);
        }
        self.stopping
            .store(true, std::sync::atomic::Ordering::SeqCst);
        tracing::info!(plugin = Self::ID, "deactivated Phoenix Proactive Plugin");
        Ok(())
    }
}

// ----------------------------------------------------------------------
// Agent-facing tools
// ----------------------------------------------------------------------

/// List the inbox, or record a decision on one card. The structural form of
/// "the agent may read its own suggestions and report the user's decisions".
struct ProactiveInboxTool {
    engine: Arc<ProactiveEngine>,
}

#[async_trait]
impl PhoenixTool for ProactiveInboxTool {
    fn plugin_id(&self) -> &str {
        ProactivePlugin::ID
    }

    fn spec(&self) -> phoenix_core::ToolSpec {
        phoenix_core::ToolSpec::new(
            "proactive_inbox_query",
            "List the proactive inbox's pending cards, or record the user's decision on one card. Decisions feed the engine's learning loop.",
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "decide"]},
                    "card_id": {"type": "string", "description": "required for decide"},
                    "decision": {"type": "string", "enum": ["accept", "reject", "ignore", "snooze"], "description": "required for decide"}
                },
                "required": ["action"]
            }),
            phoenix_core::RiskLevel::ReadOnly,
        )
        .with_source(phoenix_core::ToolSource::Plugin {
            plugin: ProactivePlugin::ID.to_string(),
        })
        .with_idempotent(false)
    }

    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("list");
        match action {
            "list" => {
                let cards = self.engine.inbox_handle().list_pending().await;
                match serde_json::to_string(&cards) {
                    Ok(text) => phoenix_core::ToolOutput::ok(text),
                    Err(error) => phoenix_core::ToolOutput::error(error.to_string()),
                }
            }
            "decide" => {
                let Some(card_id) = arguments.get("card_id").and_then(Value::as_str) else {
                    return phoenix_core::ToolOutput::error("decide requires card_id");
                };
                let Some(decision) = arguments.get("decision").and_then(Value::as_str) else {
                    return phoenix_core::ToolOutput::error("decide requires decision");
                };
                let Some(parsed) = FeedbackDecision::parse(decision) else {
                    return phoenix_core::ToolOutput::error(format!(
                        "unknown decision `{decision}`"
                    ));
                };
                let status = match parsed {
                    FeedbackDecision::Accept => SuggestionStatus::Approved,
                    FeedbackDecision::Reject => SuggestionStatus::Rejected,
                    FeedbackDecision::Ignore => SuggestionStatus::Ignored,
                    FeedbackDecision::Snooze => SuggestionStatus::Snoozed,
                };
                let inbox = self.engine.inbox_handle();
                let decided = inbox.decide(card_id, status).await;
                match decided {
                    Ok(Some(card)) => {
                        let kind = card
                            .signal_kind
                            .as_deref()
                            .and_then(SignalKind::parse)
                            .unwrap_or(SignalKind::Custom);
                        self.engine.record_feedback(kind, parsed, &card.title).await;
                        phoenix_core::ToolOutput::ok(format!(
                            "{{\"recorded\": true, \"card_id\": \"{card_id}\"}}"
                        ))
                    }
                    Ok(None) => {
                        phoenix_core::ToolOutput::error(format!("card {card_id} not found"))
                    }
                    Err(error) => phoenix_core::ToolOutput::error(error),
                }
            }
            other => phoenix_core::ToolOutput::error(format!("unknown action `{other}`")),
        }
    }
}

/// Report where the user's attention is. The host's word is final.
struct ProactiveAttentionTool {
    engine: Arc<ProactiveEngine>,
}

#[async_trait]
impl PhoenixTool for ProactiveAttentionTool {
    fn plugin_id(&self) -> &str {
        ProactivePlugin::ID
    }

    fn spec(&self) -> phoenix_core::ToolSpec {
        phoenix_core::ToolSpec::new(
            "proactive_attention_set",
            "Report the user's current attention state so proactive delivery times its interruptions",
            json!({
                "type": "object",
                "properties": {
                    "state": {"type": "string", "enum": ["engaged", "available", "away", "do_not_disturb"]},
                    "focus_depth": {"type": "number", "minimum": 0, "maximum": 1, "description": "how deep in focused work, 0 if unknown"}
                },
                "required": ["state"]
            }),
            phoenix_core::RiskLevel::Mutating,
        )
        .with_source(phoenix_core::ToolSource::Plugin {
            plugin: ProactivePlugin::ID.to_string(),
        })
    }

    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        let Some(state) = arguments
            .get("state")
            .and_then(Value::as_str)
            .and_then(AttentionState::parse)
        else {
            return phoenix_core::ToolOutput::error("attention requires a valid state");
        };
        let focus_depth = arguments
            .get("focus_depth")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        self.engine.set_attention(state, focus_depth).await;
        phoenix_core::ToolOutput::ok(format!(
            "{{\"state\": \"{}\", \"focus_depth\": {focus_depth}}}",
            state.as_str()
        ))
    }
}

/// Record a user decision straight into the learning loop, when the decision
/// arrives outside a card (voice, CLI, another surface).
struct ProactiveFeedbackTool {
    engine: Arc<ProactiveEngine>,
}

#[async_trait]
impl PhoenixTool for ProactiveFeedbackTool {
    fn plugin_id(&self) -> &str {
        ProactivePlugin::ID
    }

    fn spec(&self) -> phoenix_core::ToolSpec {
        phoenix_core::ToolSpec::new(
            "proactive_feedback_record",
            "Record a user accept/reject/ignore/snooze decision about a proactive signal kind, feeding the sensitivity model and the trust ladder",
            json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "description": "signal kind wire name, e.g. run_failed"},
                    "decision": {"type": "string", "enum": ["accept", "reject", "ignore", "snooze"]},
                    "title": {"type": "string", "description": "what the card said, for the declined-memory"}
                },
                "required": ["kind", "decision"]
            }),
            phoenix_core::RiskLevel::Mutating,
        )
        .with_source(phoenix_core::ToolSource::Plugin {
            plugin: ProactivePlugin::ID.to_string(),
        })
    }

    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        let Some(kind) = arguments
            .get("kind")
            .and_then(Value::as_str)
            .and_then(SignalKind::parse)
        else {
            return phoenix_core::ToolOutput::error("feedback requires a valid signal kind");
        };
        let Some(decision) = arguments
            .get("decision")
            .and_then(Value::as_str)
            .and_then(FeedbackDecision::parse)
        else {
            return phoenix_core::ToolOutput::error("feedback requires a valid decision");
        };
        let title = arguments
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default();
        self.engine.record_feedback(kind, decision, title).await;
        phoenix_core::ToolOutput::ok("{\"recorded\": true}".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_declares_the_advanced_capability_set() {
        let manifest = ProactivePlugin::new().manifest();
        assert_eq!(manifest.id, ProactivePlugin::ID);
        for capability in [
            "proactive.attention.manage",
            "proactive.trust.read",
            "proactive.goal.manage",
            "proactive.eval.replay",
        ] {
            assert!(
                manifest.capabilities.iter().any(|c| c == capability),
                "missing {capability}"
            );
        }
        assert!(manifest.requested_permissions.contains("tasks.spawn"));
        assert!(manifest.requested_permissions.contains("services.register"));
    }

    #[test]
    fn settings_validate_and_refuse_junk() {
        assert!(ProactivePlugin::validate(&json!({})).is_ok());
        assert!(ProactivePlugin::validate(&json!({"tick_seconds": 0})).is_err());
        assert!(ProactivePlugin::validate(&json!({"tick_seconds": 7200})).is_err());
        assert!(ProactivePlugin::validate(&json!({"attention_budget": 5000})).is_err());
        assert!(ProactivePlugin::validate(&json!({"unknown_field": true})).is_err());
    }

    #[tokio::test]
    async fn attention_tool_sets_the_engine_state() {
        let engine = Arc::new(ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(ProactiveConfig::default())),
            Arc::new(RwLock::new(SensitivityModel::default())),
        ));
        let tool = ProactiveAttentionTool {
            engine: Arc::clone(&engine),
        };
        let output = tool
            .execute(&json!({"state": "do_not_disturb", "focus_depth": 0.8}))
            .await;
        assert!(!output.is_error);
        let attention = engine.attention().await;
        assert_eq!(attention.state, AttentionState::DoNotDisturb);
        assert!((attention.focus_depth - 0.8).abs() < 1e-9);

        let bad = tool.execute(&json!({"state": "sleeping"})).await;
        assert!(bad.is_error);
    }

    #[tokio::test]
    async fn feedback_tool_records_decisions() {
        let engine = Arc::new(ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(ProactiveConfig::default())),
            Arc::new(RwLock::new(SensitivityModel::default())),
        ));
        let tool = ProactiveFeedbackTool {
            engine: Arc::clone(&engine),
        };
        for _ in 0..8 {
            let output = tool
                .execute(&json!({"kind": "run_failed", "decision": "accept", "title": "t"}))
                .await;
            assert!(!output.is_error);
        }
        let sensitivity = engine.sensitivity_handle();
        let model = sensitivity.read().await;
        assert!(model.accept_probability(SignalKind::RunFailed) > 0.5);
    }

    #[tokio::test]
    async fn inbox_tool_lists_and_decides() {
        let engine = Arc::new(ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(ProactiveConfig::default())),
            Arc::new(RwLock::new(SensitivityModel::default())),
        ));
        let tool = ProactiveInboxTool {
            engine: Arc::clone(&engine),
        };
        let listed = tool.execute(&json!({"action": "list"})).await;
        assert!(!listed.is_error);
        assert_eq!(listed.content.trim(), "[]");

        let bad = tool
            .execute(&json!({"action": "decide", "card_id": "missing", "decision": "accept"}))
            .await;
        assert!(bad.is_error);
        assert!(bad.content.contains("not found"));
    }
}
