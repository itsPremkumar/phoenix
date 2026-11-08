//! Session insight (phoenix.session.insight).
//!
//! Three read-side facts a session should be able to answer about itself:
//!
//! * how many tokens it has spent, split by kind;
//! * what it has done (turns, steps, tool calls, errors);
//! * what it is called, and who decided that.
//!
//! A user rename pins the title: automatic generation stops scheduling, and a
//! later provider title is ignored rather than overwriting a human decision.

use std::sync::{Arc, Mutex};

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The service name.
pub const INSIGHT_SERVICE: &str = "session.insight";

/// Token counts for one request or a whole session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageRecord {
    /// Prompt tokens.
    pub input_tokens: u64,
    /// Completion tokens.
    pub output_tokens: u64,
    /// Tokens served from a cache.
    pub cached_tokens: u64,
}

impl UsageRecord {
    /// Total tokens across all kinds.
    pub fn total(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cached_tokens)
    }
}

/// Accumulates usage.
#[derive(Debug, Default)]
pub struct TokenMeter {
    total: Mutex<UsageRecord>,
}

impl TokenMeter {
    /// Build an empty meter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one request's usage and return the running total.
    pub fn record(&self, input_tokens: u64, output_tokens: u64, cached_tokens: u64) -> UsageRecord {
        let mut total = self.total.lock().unwrap_or_else(|error| error.into_inner());
        total.input_tokens = total.input_tokens.saturating_add(input_tokens);
        total.output_tokens = total.output_tokens.saturating_add(output_tokens);
        total.cached_tokens = total.cached_tokens.saturating_add(cached_tokens);
        *total
    }

    /// The running total.
    pub fn total(&self) -> UsageRecord {
        *self.total.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Forget everything.
    pub fn reset(&self) {
        *self.total.lock().unwrap_or_else(|error| error.into_inner()) = UsageRecord::default();
    }
}

/// What a session has done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionStats {
    /// Turns opened.
    pub turns: u64,
    /// Model requests.
    pub steps: u64,
    /// Tool calls issued.
    pub tool_calls: u64,
    /// Tool calls that failed.
    pub tool_errors: u64,
}

impl SessionStats {
    /// Record one turn.
    pub fn turn(&mut self) {
        self.turns = self.turns.saturating_add(1);
    }

    /// Record one model step.
    pub fn step(&mut self) {
        self.steps = self.steps.saturating_add(1);
    }

    /// Record one tool call.
    pub fn tool_call(&mut self, is_error: bool) {
        self.tool_calls = self.tool_calls.saturating_add(1);
        if is_error {
            self.tool_errors = self.tool_errors.saturating_add(1);
        }
    }
}

/// Who produced the current title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleSource {
    /// Derived without a model.
    Fallback,
    /// Produced by a model.
    Provider,
    /// Chosen by the user. Pins the title.
    User,
}

/// The title and its provenance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleState {
    /// Current title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Who set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TitleSource>,
    /// Whether a user rename pinned it.
    pub pinned: bool,
}

/// Why a title write was refused.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum InsightError {
    /// The title text was empty or too long.
    #[error("a session title must be 1..=120 characters")]
    InvalidTitle,
}

/// The session-level read model.
#[derive(Debug, Default)]
pub struct SessionInsight {
    meter: TokenMeter,
    stats: Mutex<SessionStats>,
    title: Mutex<TitleState>,
}

impl SessionInsight {
    /// Build an empty insight.
    pub fn new() -> Self {
        Self::default()
    }

    /// The token meter.
    pub fn meter(&self) -> &TokenMeter {
        &self.meter
    }

    /// Record usage.
    pub fn record_usage(&self, input_tokens: u64, output_tokens: u64, cached_tokens: u64) {
        self.meter
            .record(input_tokens, output_tokens, cached_tokens);
    }

    /// A snapshot of the counters.
    pub fn stats(&self) -> SessionStats {
        *self.stats.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Count one turn.
    pub fn turn(&self) {
        self.stats
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .turn();
    }

    /// Count one step.
    pub fn step(&self) {
        self.stats
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .step();
    }

    /// Count one tool call.
    pub fn tool_call(&self, is_error: bool) {
        self.stats
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .tool_call(is_error);
    }

    /// Set an automatically produced title. Ignored once the user pinned one.
    pub fn set_title(&self, source: TitleSource, title: &str) -> Result<TitleState, InsightError> {
        let trimmed = title.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 120 {
            return Err(InsightError::InvalidTitle);
        }
        let mut state = self.title.lock().unwrap_or_else(|error| error.into_inner());
        if state.pinned {
            return Ok(state.clone());
        }
        state.title = Some(trimmed.to_string());
        state.source = Some(source);
        Ok(state.clone())
    }

    /// A user rename. Pins the title.
    pub fn rename(&self, title: &str) -> Result<TitleState, InsightError> {
        let trimmed = title.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 120 {
            return Err(InsightError::InvalidTitle);
        }
        let mut state = self.title.lock().unwrap_or_else(|error| error.into_inner());
        state.title = Some(trimmed.to_string());
        state.source = Some(TitleSource::User);
        state.pinned = true;
        Ok(state.clone())
    }

    /// The current title state.
    pub fn title(&self) -> TitleState {
        self.title
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

/// The plugin (phoenix.session.insight).
pub struct SessionInsightPlugin {
    manifest: PluginManifest,
    insight: Arc<SessionInsight>,
}

impl SessionInsightPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.session.insight";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("memory", "session_insight"));
        manifest.capabilities.extend([
            "session.insight.usage".to_string(),
            "session.insight.stats".to_string(),
            "session.insight.title".to_string(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            insight: Arc::new(SessionInsight::new()),
        }
    }

    /// The shared insight.
    pub fn insight(&self) -> Arc<SessionInsight> {
        self.insight.clone()
    }
}

impl Default for SessionInsightPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for SessionInsightPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(INSIGHT_SERVICE, self.insight.clone())
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_accumulates_across_requests() {
        let meter = TokenMeter::new();
        meter.record(100, 20, 10);
        let total = meter.record(50, 5, 0);
        assert_eq!(total.input_tokens, 150);
        assert_eq!(total.output_tokens, 25);
        assert_eq!(total.total(), 185);
        meter.reset();
        assert_eq!(meter.total(), UsageRecord::default());
    }

    #[test]
    fn stats_count_turns_steps_and_errors() {
        let insight = SessionInsight::new();
        insight.turn();
        insight.step();
        insight.tool_call(false);
        insight.tool_call(true);
        let stats = insight.stats();
        assert_eq!(stats.turns, 1);
        assert_eq!(stats.steps, 1);
        assert_eq!(stats.tool_calls, 2);
        assert_eq!(stats.tool_errors, 1);
    }

    #[test]
    fn a_provider_title_is_replaced_until_the_user_pins_one() {
        let insight = SessionInsight::new();
        insight.set_title(TitleSource::Fallback, "first").unwrap();
        insight.set_title(TitleSource::Provider, "better").unwrap();
        assert_eq!(insight.title().title.as_deref(), Some("better"));
        insight.rename("mine").unwrap();
        insight.set_title(TitleSource::Provider, "ignored").unwrap();
        assert_eq!(insight.title().title.as_deref(), Some("mine"));
        assert!(insight.title().pinned);
        assert_eq!(insight.title().source, Some(TitleSource::User));
    }

    #[test]
    fn empty_or_overlong_titles_are_refused() {
        let insight = SessionInsight::new();
        assert!(matches!(
            insight.set_title(TitleSource::Fallback, "   "),
            Err(InsightError::InvalidTitle)
        ));
        let long = "x".repeat(121);
        assert!(matches!(
            insight.rename(&long),
            Err(InsightError::InvalidTitle)
        ));
    }

    #[tokio::test]
    async fn the_plugin_registers_the_service() {
        let plugin = SessionInsightPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(SessionInsightPlugin::ID, grants);
        plugin.activate(context).await.unwrap();
        plugin.insight().record_usage(1, 2, 3);
        assert_eq!(plugin.insight().meter().total().total(), 6);
    }
}
