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
use crate::authority::{ProactiveReadiness, ProactiveScope};
use crate::board::BoardSource;
use crate::dispatch::CardDispatcher;
use crate::engine::{ProactiveEngine, TickInput};
use crate::feedback::{FeedbackDecision, SensitivityModel};
use crate::inbox::{SuggestionInbox, SuggestionStatus};
use crate::judgment::ModelCall;
use crate::mandate::AutonomyLevel;
use crate::policy::ProactiveConfig;
use crate::signal::SignalKind;
use phoenix_storage_surrealdb::ProactiveCandidateRepository;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProactivePluginSettings {
    pub enabled: bool,
    pub tick_seconds: u64,
    pub attention_budget: u32,
    /// Operator-declared starting trust rung for kinds with no learned
    /// decisions. Without it an unattended install never reaches `Act`.
    #[serde(default)]
    pub bootstrap_autonomy: Option<AutonomyLevel>,
    /// Bounded batch of queued signals the plugin drains into candidates on
    /// each tick. The repository owns the queue; this only sizes one pass.
    #[serde(default = "default_signal_batch_limit")]
    pub signal_batch_limit: usize,
    /// Kanban boards whose blocked cards are harvested as proactive signals.
    /// Empty means no board is watched: a fixed default board is exactly the
    /// unscoped behavior this setting replaces.
    #[serde(default)]
    pub watch_board_ids: Vec<String>,
}

fn default_signal_batch_limit() -> usize {
    20
}

impl Default for ProactivePluginSettings {
    fn default() -> Self {
        ProactivePluginSettings {
            enabled: true,
            tick_seconds: 20,
            attention_budget: 12,
            bootstrap_autonomy: None,
            signal_batch_limit: default_signal_batch_limit(),
            watch_board_ids: Vec::new(),
        }
    }
}

impl ProactivePluginSettings {
    /// The engine configuration this activation's settings imply.
    ///
    /// `watch_board_ids` is the operator's only board scope, so the engine
    /// reads exactly the boards it names - and none when it names none.
    fn engine_config(&self) -> ProactiveConfig {
        ProactiveConfig {
            enabled: self.enabled,
            bootstrap_autonomy: self.bootstrap_autonomy,
            board_ids: self.watch_board_ids.clone(),
            ..ProactiveConfig::default()
        }
    }
}

struct ActiveProactive {
    engine: Arc<ProactiveEngine>,
    inbox: Arc<SuggestionInbox>,
    config: Arc<RwLock<ProactiveConfig>>,
    readiness: ProactiveReadiness,
}

pub struct ProactivePlugin {
    active: RwLock<Option<ActiveProactive>>,
    stopping: Arc<AtomicBool>,
    dispatcher: Option<Arc<dyn CardDispatcher>>,
    board_source: Option<Arc<dyn BoardSource>>,
    model_call: Option<ModelCall>,
    state_store: Option<crate::persistence::StateStore>,
    state_loader: Option<crate::persistence::StateLoader>,
    candidate_repository: Option<Arc<dyn ProactiveCandidateRepository>>,
    owner_scope: Option<String>,
    workspace_scope: Option<String>,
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
            board_source: None,
            model_call: None,
            state_store: None,
            state_loader: None,
            candidate_repository: None,
            owner_scope: None,
            workspace_scope: None,
        }
    }

    /// Attach the owner-scoped proactive repository. It becomes the authority
    /// for inbox entries, deduplication fingerprints, approvals and outcomes;
    /// the in-memory inbox remains a cache.
    pub fn with_candidate_repository(
        mut self,
        repository: Arc<dyn ProactiveCandidateRepository>,
    ) -> Self {
        self.candidate_repository = Some(repository);
        self
    }

    /// Bind every proactive action to an explicit owner and workspace.
    pub fn with_owner_scope(
        mut self,
        owner_id: impl Into<String>,
        workspace_id: impl Into<String>,
    ) -> Self {
        self.owner_scope = Some(owner_id.into());
        self.workspace_scope = Some(workspace_id.into());
        self
    }

    pub fn with_dispatcher(mut self, dispatcher: Arc<dyn CardDispatcher>) -> Self {
        self.dispatcher = Some(dispatcher);
        self
    }

    /// Attach the board read authority used by proactive board features.
    pub fn with_board_source(mut self, source: Arc<dyn BoardSource>) -> Self {
        self.board_source = Some(source);
        self
    }

    /// The attached board read authority, if the host wired one.
    pub fn board_source(&self) -> Option<Arc<dyn BoardSource>> {
        self.board_source.clone()
    }

    pub fn with_model_call(mut self, model_call: ModelCall) -> Self {
        self.model_call = Some(model_call);
        self
    }

    /// Attach durable persistence for learned trust/sensitivity state.
    pub fn with_state_persistence(
        mut self,
        store: crate::persistence::StateStore,
        loader: crate::persistence::StateLoader,
    ) -> Self {
        self.state_store = Some(store);
        self.state_loader = Some(loader);
        self
    }

    pub async fn engine(&self) -> Option<Arc<ProactiveEngine>> {
        self.active
            .read()
            .await
            .as_ref()
            .map(|a| Arc::clone(&a.engine))
    }

    pub async fn inbox(&self) -> Option<Arc<SuggestionInbox>> {
        self.active
            .read()
            .await
            .as_ref()
            .map(|a| Arc::clone(&a.inbox))
    }

    /// Which proactive controls are enforceable in this activation.
    pub async fn readiness(&self) -> Option<ProactiveReadiness> {
        self.active
            .read()
            .await
            .as_ref()
            .map(|active| active.readiness.clone())
    }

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
        if settings.signal_batch_limit == 0 || settings.signal_batch_limit > 200 {
            return Err(format!(
                "signal_batch_limit must be 1..=200, got {}",
                settings.signal_batch_limit
            ));
        }
        for board in &settings.watch_board_ids {
            if board.trim().is_empty() {
                return Err("watch_board_ids entries must not be blank".into());
            }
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
        let config = Arc::new(RwLock::new(settings.engine_config()));
        let inbox = Arc::new(SuggestionInbox::new());
        let sensitivity = Arc::new(RwLock::new(SensitivityModel::default()));
        let engine = Arc::new(ProactiveEngine::new(
            Arc::clone(&inbox),
            Arc::clone(&config),
            Arc::clone(&sensitivity),
        ));
        engine.set_attention_budget(settings.attention_budget).await;

        // Every proactive action is bound to one explicit owner/workspace.
        // The repository is the durable authority; when either half of the
        // scope is unresolved the routes report a typed degraded state.
        let owner_scope = self
            .owner_scope
            .clone()
            .unwrap_or_else(phoenix_storage_surrealdb::configured_owner);
        let workspace_scope = self
            .workspace_scope
            .clone()
            // Matches the engine's existing default workspace label so
            // standalone activations keep emitting the same envelope scope.
            .unwrap_or_else(|| "local".to_string());
        let readiness = ProactiveReadiness::evaluate(
            self.candidate_repository.as_ref(),
            Some(&owner_scope),
            Some(&workspace_scope),
        );
        if let (Some(repository), true) = (
            self.candidate_repository.clone(),
            readiness.mutation_allowed(),
        ) {
            inbox
                .attach_durable(
                    repository,
                    ProactiveScope::new(owner_scope.clone(), workspace_scope.clone()),
                )
                .await
                .map_err(|error| {
                    format!("proactive durable authority could not be attached: {error}")
                })?;
        }
        engine.set_owner(owner_scope.clone()).await;
        engine.set_workspace_id(workspace_scope.clone()).await;
        if let Some(dispatcher) = &self.dispatcher {
            engine.set_dispatcher(Some(Arc::clone(dispatcher))).await;
        }
        if let Some(board_source) = &self.board_source {
            engine
                .set_board_source(Some(Arc::clone(board_source)))
                .await;
        }
        if let Some(model_call) = &self.model_call {
            engine.attach_model_call(Some(Arc::clone(model_call))).await;
        }
        // Restore learned state (trust/sensitivity) before any tick uses it.
        if let (Some(store), Some(loader)) = (&self.state_store, &self.state_loader) {
            engine
                .set_state_persistence(Some(Arc::clone(store)), Some(Arc::clone(loader)))
                .await;
            engine.load_learned_state().await;
        }

        // One lock shared by the background loop and the HTTP tick route: a
        // tick is a read-modify-write pass over counters, trust and the
        // anomaly detector, so two of them must never interleave.
        let tick_lock = Arc::new(tokio::sync::Mutex::new(()));
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::router::create_router_with_tick_lock(
                    Arc::clone(&inbox),
                    Some(Arc::clone(&engine)),
                    readiness.clone(),
                    Arc::clone(&tick_lock),
                ),
            )
            .map_err(|error| error.to_string())?;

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

        let loop_engine = Arc::clone(&engine);
        let loop_repository = self.candidate_repository.clone();
        let signal_batch_limit = settings.signal_batch_limit.clamp(1, 200);
        let cancellation = context.cancellation();
        let tick_seconds = settings.tick_seconds.clamp(1, 3600);
        context
            .spawn_task(async move {
                let mut interval =
                    tokio::time::interval(std::time::Duration::from_secs(tick_seconds));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        _ = cancellation.cancelled() => break,
                        _ = interval.tick() => {
                            // `enabled` is a live operator toggle: the config API
                            // replaces ProactiveConfig in place, so freezing the
                            // activation-time value made runtime disable a no-op.
                            let enabled = loop_engine.config_handle().read().await.enabled;
                            if !enabled || !loop_engine.is_running() {
                                continue;
                            }
                            // Signal processing lives here, in the plugin, so
                            // the periodic host sweep is reconciliation only.
                            if let Some(repository) = loop_repository.as_ref() {
                                match repository.process_pending_signals(signal_batch_limit).await {
                                    Ok(0) => {}
                                    Ok(count) => tracing::info!(count, "processed proactive signals"),
                                    Err(error) => tracing::warn!(%error, "proactive signal processing failed"),
                                }
                            }
                            // Accepted durable candidates reach the board here:
                            // the marker write makes the pass restart-safe.
                            let dispatch = loop_engine.dispatch_accepted(20).await;
                            tracing::debug!(
                                dispatched = dispatch.dispatched,
                                failed = dispatch.failed,
                                skipped = dispatch.skipped,
                                "accepted proactive candidate dispatch pass"
                            );
                            let _report = crate::router::serialized_tick(
                                &loop_engine,
                                &tick_lock,
                                TickInput::default(),
                            )
                            .await;
                        }
                    }
                }
                tracing::info!(plugin = ProactivePlugin::ID, "proactive tick loop stopped");
            })
            .map_err(|error| format!("proactive tick loop could not be supervised: {error}"))?;

        let shutdown_engine = Arc::clone(&engine);
        let _ = context.on_shutdown(async move {
            shutdown_engine.set_running(false);
            Ok(())
        });

        *self.active.write().await = Some(ActiveProactive {
            engine,
            inbox,
            config,
            readiness,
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
        if !config.enabled {
            // An intentionally paused plugin cannot advance last_tick_at; that
            // is not staleness and must not page an operator.
            return Ok(());
        }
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
        assert!(ProactivePlugin::validate(&json!({"signal_batch_limit": 0})).is_err());
        assert!(ProactivePlugin::validate(&json!({"signal_batch_limit": 201})).is_err());
        assert!(ProactivePlugin::validate(&json!({"watch_board_ids": [""]})).is_err());
        assert!(ProactivePlugin::validate(&json!({"watch_board_ids": ["ops"]})).is_ok());
        assert!(ProactivePlugin::validate(&json!({"unknown_field": true})).is_err());
        let bootstrapped =
            ProactivePlugin::validate(&json!({"bootstrap_autonomy": "L4BoundedExecute"}))
                .expect("bootstrap setting is accepted from plugin config");
        assert_eq!(
            bootstrapped.bootstrap_autonomy,
            Some(AutonomyLevel::L4BoundedExecute)
        );
    }

    #[test]
    fn watched_board_ids_become_the_engine_board_scope() {
        let settings = ProactivePlugin::validate(&json!({
            "watch_board_ids": ["default", "project:p1"]
        }))
        .expect("watched board ids are valid settings");
        assert_eq!(
            settings.engine_config().board_ids,
            vec!["default".to_string(), "project:p1".to_string()]
        );

        let defaulted = ProactivePlugin::validate(&json!({})).expect("empty settings are valid");
        assert!(
            defaulted.engine_config().board_ids.is_empty(),
            "no board is watched unless the operator names one"
        );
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
