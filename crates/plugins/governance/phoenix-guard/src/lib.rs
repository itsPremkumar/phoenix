//! Loop guards (phoenix.guard).
//!
//! Two policies that keep an agent from spinning:
//!
//! * a repeated-tool-call reminder - identical calls inside a window earn one
//!   model-facing reminder instead of a silent loop;
//! * a per-tool timeout policy - one place that answers how long a tool may run,
//!   clamped by an operator ceiling.
//!
//! Both are policy, not enforcement: the tool pipeline may consult the service
//! and remains free to ignore it, exactly like every other advisory seam.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The service name the plugin registers.
pub const GUARD_SERVICE: &str = "guard.policy";

/// Operator configuration. Every field defaults so stored configs stay readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuardConfig {
    /// How many recent calls are remembered.
    pub repeat_window: usize,
    /// Identical calls inside the window before a reminder is issued.
    pub repeat_threshold: usize,
    /// Timeout for tools without an override.
    pub default_timeout_ms: u64,
    /// Per-tool timeout overrides.
    pub tool_timeouts: BTreeMap<String, u64>,
    /// Hard ceiling applied to every answer.
    pub max_timeout_ms: u64,
}

impl Default for GuardConfig {
    fn default() -> Self {
        Self {
            repeat_window: 8,
            repeat_threshold: 3,
            default_timeout_ms: 60_000,
            tool_timeouts: BTreeMap::new(),
            max_timeout_ms: 600_000,
        }
    }
}

/// The policy answer for one proposed call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardDecision {
    /// Proceed.
    Allow,
    /// Proceed, but tell the model it is repeating itself.
    Remind(String),
}

impl GuardDecision {
    /// The reminder text, when the decision carries one.
    pub fn reminder(&self) -> Option<&str> {
        match self {
            Self::Allow => None,
            Self::Remind(text) => Some(text),
        }
    }
}

/// One remembered call.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Signature {
    tool: String,
    fingerprint: String,
}

/// The guard service.
#[derive(Debug)]
pub struct GuardPolicy {
    config: GuardConfig,
    seen: Mutex<VecDeque<Signature>>,
}

impl GuardPolicy {
    /// Build the policy.
    pub fn new(config: GuardConfig) -> Self {
        let window = config.repeat_window.max(1);
        Self {
            config: GuardConfig {
                repeat_window: window,
                repeat_threshold: config.repeat_threshold.max(2),
                ..config
            },
            seen: Mutex::new(VecDeque::new()),
        }
    }

    /// The operator configuration.
    pub fn config(&self) -> &GuardConfig {
        &self.config
    }

    /// Remember one call and answer whether it is a repeat.
    ///
    /// The fingerprint is the canonical JSON of the arguments, so key order does
    /// not create a false negative.
    pub fn observe(&self, tool: &str, arguments: &Value) -> GuardDecision {
        let fingerprint = serde_json::to_string(arguments).unwrap_or_default();
        let signature = Signature {
            tool: tool.to_string(),
            fingerprint,
        };
        let mut seen = self.seen.lock().unwrap_or_else(|error| error.into_inner());
        let repeats = seen
            .iter()
            .filter(|previous| **previous == signature)
            .count();
        if seen.len() >= self.config.repeat_window {
            seen.pop_front();
        }
        seen.push_back(signature);
        if repeats + 1 >= self.config.repeat_threshold {
            return GuardDecision::Remind(format!(
                "You have called {tool} with identical arguments {} times. Read the last result again, then either change the arguments, use a different tool, or state why repeating the call will produce a different outcome.",
                repeats + 1
            ));
        }
        GuardDecision::Allow
    }

    /// How long the named tool may run, clamped by the ceiling.
    pub fn timeout_for(&self, tool: &str) -> u64 {
        let configured = self
            .config
            .tool_timeouts
            .get(tool)
            .copied()
            .unwrap_or(self.config.default_timeout_ms);
        configured.min(self.config.max_timeout_ms).max(1)
    }

    /// Forget every remembered call. The host calls this at a turn boundary.
    pub fn reset(&self) {
        self.seen
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
}

/// The plugin (phoenix.guard).
pub struct GuardPlugin {
    manifest: PluginManifest,
    config: GuardConfig,
}

impl GuardPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.guard";

    /// Build the guard plugin.
    pub fn new(config: GuardConfig) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("governance", "guard"));
        manifest
            .capabilities
            .extend(["guard.repeat_tool".to_string(), "guard.timeout".to_string()]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, config }
    }
}

#[async_trait]
impl PhoenixPlugin for GuardPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let policy = Arc::new(GuardPolicy::new(self.config.clone()));
        context
            .register_service(GUARD_SERVICE, policy)
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "guard policy mounted");
        Ok(())
    }
}

impl Default for GuardPlugin {
    fn default() -> Self {
        Self::new(GuardConfig::default())
    }
}

/// Resolve the guard service from a plugin context.
pub fn guard_from(context: &PluginContext) -> Result<Arc<GuardPolicy>, String> {
    context
        .service::<GuardPolicy>(GUARD_SERVICE)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn identical_calls_earn_a_reminder_after_the_threshold() {
        let policy = GuardPolicy::new(GuardConfig::default());
        let arguments = json!({"path": "a.txt"});
        assert_eq!(policy.observe("read", &arguments), GuardDecision::Allow);
        assert_eq!(policy.observe("read", &arguments), GuardDecision::Allow);
        match policy.observe("read", &arguments) {
            GuardDecision::Remind(text) => assert!(text.contains("read")),
            other => panic!("expected a reminder, got {other:?}"),
        }
    }

    #[test]
    fn changed_arguments_do_not_count_as_repeats() {
        let policy = GuardPolicy::new(GuardConfig::default());
        assert_eq!(
            policy.observe("read", &json!({"path": "a"})),
            GuardDecision::Allow
        );
        assert_eq!(
            policy.observe("read", &json!({"path": "b"})),
            GuardDecision::Allow
        );
        assert_eq!(
            policy.observe("read", &json!({"path": "c"})),
            GuardDecision::Allow
        );
    }

    #[test]
    fn the_window_forgets_old_calls() {
        let policy = GuardPolicy::new(GuardConfig {
            repeat_window: 2,
            repeat_threshold: 3,
            ..GuardConfig::default()
        });
        let arguments = json!({});
        policy.observe("ping", &arguments);
        policy.observe("other", &arguments);
        policy.observe("third", &arguments);
        assert_eq!(policy.observe("ping", &arguments), GuardDecision::Allow);
    }

    #[test]
    fn timeouts_prefer_the_override_and_respect_the_ceiling() {
        let mut tool_timeouts = BTreeMap::new();
        tool_timeouts.insert("web_fetch".to_string(), 20_000);
        tool_timeouts.insert("bash".to_string(), 9_000_000);
        let policy = GuardPolicy::new(GuardConfig {
            tool_timeouts,
            max_timeout_ms: 120_000,
            ..GuardConfig::default()
        });
        assert_eq!(policy.timeout_for("web_fetch"), 20_000);
        assert_eq!(policy.timeout_for("bash"), 120_000);
        assert_eq!(policy.timeout_for("unknown"), 60_000);
    }

    #[test]
    fn reset_clears_the_window() {
        let policy = GuardPolicy::new(GuardConfig::default());
        let arguments = json!({});
        policy.observe("read", &arguments);
        policy.observe("read", &arguments);
        policy.reset();
        assert_eq!(policy.observe("read", &arguments), GuardDecision::Allow);
    }

    #[tokio::test]
    async fn plugin_activates_and_serves_the_policy() {
        let plugin = GuardPlugin::default();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(GuardPlugin::ID, grants);
        plugin.activate(context).await.unwrap();
        assert_eq!(GuardPlugin::default().config.max_timeout_ms, 600_000);
    }
}
