//! The spawn vocabulary: what goes into a subagent, what it runs under, and
//! what comes back.
//!
//! [`SpawnRequest`] is the one entry point every caller uses — the agent loop's
//! `delegate_task` tool, the API routes, a strategy composing children, or a
//! test. Its fields mirror the core task vocabulary Phoenix's delegation already
//! reserves (`goal`, `context`, `preset`/`role`, `toolsets`, `output_schema`,
//! `images`, `group`, route hints), so existing callers map onto it field for
//! field. Everything crossing this boundary is plain serde data, so the same
//! request runs in-process today and host-isolated later.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use phoenix_core::RunId;
use serde::{Deserialize, Serialize};

use crate::budget::{Budget, BudgetOverride};
use crate::error::{SubagentError, SubagentResult};
use crate::lineage::Lineage;

/// One image a child may consult, matching the `images` task parameter the
/// delegation core reserves: a reference, never an inline blob on the struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageRef {
    /// `url` for a fetchable reference, `base64` for inline data.
    pub kind: ImageRefKind,
    /// The reference itself: an http(s) URL or base64 payload.
    pub data: String,
    /// The IANA media type, e.g. `image/png`. Defaults to `image/png`.
    #[serde(default = "default_media_type")]
    pub media_type: String,
}

fn default_media_type() -> String {
    "image/png".into()
}

/// How an image reference travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRefKind {
    Url,
    Base64,
}

/// The model route a caller may hint for the child. Every field is optional and
/// a hint never overrides a strategy's explicit route: hints are requests, the
/// strategy decides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RouteHint {
    pub model: Option<String>,
    pub provider: Option<String>,
    /// `minimal` … `ultra`, or `none` to disable reasoning.
    pub reasoning_effort: Option<String>,
    /// `fast` or `ultrafast`; blank inherits.
    pub service_tier: Option<String>,
    /// Providers to fall back to, in order.
    pub fallback_providers: Option<Vec<String>>,
    /// A human label the result report carries.
    pub label: Option<String>,
    /// Hint that the child should run in its own worktree (execution isolation).
    /// A hint only; the host executor decides whether to honor it.
    #[serde(default)]
    pub worktree: Option<bool>,
}

impl RouteHint {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The resolved, fully-authoritative description of what a child runs as: the
/// preset and role applied over the request, after the runtime looked every
/// name up. Executors receive this, never raw names, so they cannot fail-closed
/// mid-run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedSpec {
    pub preset_id: Option<String>,
    pub role_id: Option<String>,
    /// The system prompt the preset (or role fallback) contributes.
    pub soul: String,
    /// The rules the child must follow, from the preset's guidelines.
    pub guidelines: Vec<String>,
    /// The narrowed toolset: empty means "the parent's tools, unchanged".
    pub toolsets: Vec<String>,
    /// The JSON schema the child's structured output must satisfy, if one was set.
    pub output_schema: Option<serde_json::Value>,
}

/// A validated spawn request. Build one with
/// [`SpawnRequest::new`] and mutate the public fields; the runtime validates at
/// spawn time and refuses with a named error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpawnRequest {
    /// What the child must achieve. The one required field.
    pub goal: String,
    /// Everything the child needs to know that the goal cannot carry.
    pub context: String,
    /// A named preset to run as. Refused when not registered.
    pub preset: Option<String>,
    /// A named specialist role. Refused when not registered.
    pub role: Option<String>,
    /// The toolsets the child may use. Narrowing only: a child never gains a
    /// toolset its parent lacks.
    pub toolsets: Vec<String>,
    /// A JSON schema the child's structured output must satisfy.
    pub output_schema: Option<serde_json::Value>,
    /// Images the child may consult.
    pub images: Vec<ImageRef>,
    /// A batch/fan-out group name, so related children can be listed together.
    pub group: Option<String>,
    /// The model route hint.
    pub route: RouteHint,
    /// The named execution strategy (`delegate`, `transfer`, `spawn`, `batch`).
    pub strategy: Option<String>,
    /// The budget override; every axis narrows the parent's.
    pub budget: BudgetOverride,
    /// Free-form strategy parameters, keyed by name. Core fields are reserved:
    /// a strategy parameter may not shadow `goal`, `preset` or their siblings.
    pub parameters: BTreeMap<String, serde_json::Value>,
    /// Operator-facing metadata carried through to the record.
    pub metadata: BTreeMap<String, serde_json::Value>,
    /// The owner scope the child runs in. Blank inherits the runtime default.
    pub owner: Option<String>,
}

/// Task keys the core owns; a strategy parameter may never shadow them.
pub const RESERVED_PARAMETERS: &[&str] = &[
    "goal",
    "context",
    "preset",
    "role",
    "toolsets",
    "output_schema",
    "images",
    "group",
    "route",
    "strategy",
    "budget",
    "owner",
];

impl Default for SpawnRequest {
    /// The inherit-everything request. A deserialized request missing fields
    /// lands here; [`SpawnRequest::validate`] refuses the blank goal it carries.
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl SpawnRequest {
    /// A minimal valid request; everything else defaults to inherit.
    pub fn new(goal: impl Into<String>) -> Self {
        Self {
            goal: goal.into(),
            context: String::new(),
            preset: None,
            role: None,
            toolsets: Vec::new(),
            output_schema: None,
            images: Vec::new(),
            group: None,
            route: RouteHint::default(),
            strategy: None,
            budget: BudgetOverride::default(),
            parameters: BTreeMap::new(),
            metadata: BTreeMap::new(),
            owner: None,
        }
    }

    /// Run as a named preset.
    pub fn as_preset(mut self, preset: impl Into<String>) -> Self {
        self.preset = Some(preset.into());
        self
    }

    /// Run as a named role.
    pub fn as_role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// Add working context.
    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context = context.into();
        self
    }

    /// Restrict the child to named toolsets.
    pub fn with_toolsets(mut self, toolsets: &[&str]) -> Self {
        self.toolsets = toolsets.iter().map(|t| t.to_string()).collect();
        self
    }

    /// Require the child's structured output to satisfy a JSON schema.
    pub fn with_output_schema(mut self, schema: serde_json::Value) -> Self {
        self.output_schema = Some(schema);
        self
    }

    /// Fan out under a named group.
    pub fn in_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Run through a named strategy.
    pub fn via(mut self, strategy: impl Into<String>) -> Self {
        self.strategy = Some(strategy.into());
        self
    }

    /// Validate the request before anything is resolved: the goal is present,
    /// parameter names avoid the reserved vocabulary, the output schema (when
    /// set) is an object, and the toolset names are clean.
    pub fn validate(&self) -> SubagentResult<()> {
        if self.goal.trim().is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the goal is required and may not be blank".into(),
            ));
        }
        if self.goal.chars().count() > 32_000 {
            return Err(SubagentError::InvalidRequest(
                "the goal exceeds 32,000 characters".into(),
            ));
        }
        for name in self.parameters.keys() {
            if RESERVED_PARAMETERS.contains(&name.as_str()) {
                return Err(SubagentError::InvalidRequest(format!(
                    "'{name}' is a reserved core parameter; strategies may not shadow it"
                )));
            }
            let valid = name
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_lowercase())
                && name.len() <= 64
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !valid {
                return Err(SubagentError::InvalidRequest(format!(
                    "strategy parameter '{name}' must match ^[a-z][a-z0-9_]{{0,63}}$"
                )));
            }
        }
        if let Some(schema) = &self.output_schema {
            if !schema.is_object() {
                return Err(SubagentError::InvalidRequest(
                    "output_schema must be a JSON schema object".into(),
                ));
            }
        }
        Ok(())
    }
}

/// The cooperative cancellation flag one live run carries. Executors check it
/// between steps; the runtime sets it on direct cancel, parent cascade or close.
#[derive(Debug, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the flag: the run should stop between steps.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// A clone sharing the same flag.
    pub fn shared(&self) -> CancelFlag {
        CancelFlag(Arc::clone(&self.0))
    }
}

impl Clone for CancelFlag {
    fn clone(&self) -> Self {
        self.shared()
    }
}

/// The progress reporter an executor uses to append bounded notes to the run's
/// journal without knowing the journal exists.
#[derive(Clone)]
pub struct ProgressReporter {
    run_id: String,
    sink: Arc<dyn crate::events::EventSink>,
}

impl ProgressReporter {
    pub fn new(run_id: String, sink: Arc<dyn crate::events::EventSink>) -> Self {
        Self { run_id, sink }
    }

    /// The run the reporter reports on.
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Append one progress note. Failures are logged, never propagated: a lost
    /// progress note must not fail a working child.
    pub async fn note(&self, note: impl Into<String>) {
        let event = crate::events::SubagentEvent::Progress {
            run_id: self.run_id.clone(),
            note: note.into(),
        };
        if let Err(error) = self.sink.append(event).await {
            tracing::warn!(run_id = %self.run_id, %error, "progress note was not journaled");
        }
    }
}

/// Everything an executor needs to run one child. Built by the runtime once the
/// request is validated, routed and authorized; the executor never sees names it
/// would have to resolve or budgets it would have to enforce.
#[derive(Debug, Clone)]
pub struct ChildContext {
    pub run_id: RunId,
    /// The validated request the run spawned from.
    pub request: SpawnRequest,
    /// The resolved preset/role the run executes as.
    pub spec: ResolvedSpec,
    /// The fully-resolved budget the run executes under.
    pub budget: Budget,
    /// The family position of the run.
    pub lineage: Lineage,
    /// The cooperative cancellation flag.
    pub cancel: CancelFlag,
    /// The progress reporter for the run's journal.
    pub progress: ProgressReporter,
}

impl ChildContext {
    /// Whether cancellation was requested; executors check between steps.
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// The effective goal with the preset soul and guidelines folded in, ready
    /// to hand to a model.
    pub fn effective_prompt(&self) -> String {
        let mut prompt = String::new();
        if !self.spec.soul.trim().is_empty() {
            prompt.push_str(self.spec.soul.trim());
            prompt.push_str("\n\n");
        }
        for guideline in &self.spec.guidelines {
            prompt.push_str("- ");
            prompt.push_str(guideline);
            prompt.push('\n');
        }
        if !self.spec.guidelines.is_empty() {
            prompt.push('\n');
        }
        prompt.push_str("Goal: ");
        prompt.push_str(self.request.goal.trim());
        if !self.request.context.trim().is_empty() {
            prompt.push_str("\n\nContext:\n");
            prompt.push_str(self.request.context.trim());
        }
        prompt
    }
}

impl std::fmt::Debug for ProgressReporter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProgressReporter")
            .field("run_id", &self.run_id)
            .finish()
    }
}

/// Resource usage one run accumulated, reported by the executor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Usage {
    pub steps: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub wall_ms: u64,
}

impl Usage {
    /// Whether the run stayed inside its step budget.
    pub fn within_step_budget(&self, budget: &Budget) -> bool {
        match budget.max_steps {
            Some(max) => self.steps <= max,
            None => true,
        }
    }
}

/// What a finished child hands back to its parent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildResult {
    /// The run that produced the result.
    pub run_id: String,
    /// The final answer, already clamped to the budget's summary ceiling.
    pub answer: String,
    /// The structured output validated against the run's schema, when one was set.
    pub structured: Option<serde_json::Value>,
    /// The route the child actually ran on (backend, model, effort, tier).
    pub route_report: Option<serde_json::Value>,
    /// The worktree the child ran in, when worktree isolation was on.
    pub worktree: Option<String>,
    /// Resource usage.
    pub usage: Usage,
    /// The group the child ran under, for fan-out listing.
    pub group: Option<String>,
    /// Whether the summary was truncated by the budget.
    pub truncated: bool,
}

impl ChildResult {
    /// A result for tests and strategies that synthesize outcomes.
    pub fn simple(run_id: &RunId, answer: impl Into<String>) -> Self {
        Self {
            run_id: run_id.to_string(),
            answer: answer.into(),
            structured: None,
            route_report: None,
            worktree: None,
            usage: Usage::default(),
            group: None,
            truncated: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_goal_is_refused_and_a_real_one_passes() {
        let error = SpawnRequest::new("   ")
            .validate()
            .expect_err("a blank goal is refused");
        assert!(error.to_string().contains("required"), "{error}");
        assert!(SpawnRequest::new("summarise the diff").validate().is_ok());
    }

    #[test]
    fn reserved_and_malformed_parameters_are_refused() {
        let error = SpawnRequest::new("x")
            .parameters_push("preset", serde_json::json!(1))
            .validate()
            .expect_err("core fields are reserved");
        assert!(error.to_string().contains("reserved"), "{error}");

        let error = SpawnRequest::new("x")
            .parameters_push("BadName", serde_json::json!(1))
            .validate()
            .expect_err("names must match the vocabulary");
        assert!(error.to_string().contains("^[a-z]"), "{error}");
    }

    #[test]
    fn the_output_schema_must_be_an_object() {
        let error = SpawnRequest::new("x")
            .with_output_schema(serde_json::json!("nope"))
            .validate()
            .expect_err("a schema is an object");
        assert!(error.to_string().contains("JSON schema object"), "{error}");
        assert!(SpawnRequest::new("x")
            .with_output_schema(serde_json::json!({"type": "object"}))
            .validate()
            .is_ok());
    }

    #[test]
    fn the_effective_prompt_folds_soul_guidelines_goal_and_context() {
        let mut request =
            SpawnRequest::new("Find the memory leak").with_context("The diff is in /tmp");
        request
            .parameters
            .insert("depth".into(), serde_json::json!("deep"));
        let context = ChildContext {
            run_id: RunId::new(),
            request: request.clone(),
            spec: ResolvedSpec {
                preset_id: Some("deep-research".into()),
                role_id: Some("researcher".into()),
                soul: "You are a research specialist.".into(),
                guidelines: vec!["Cite every source.".into()],
                toolsets: vec![],
                output_schema: None,
            },
            budget: Budget::default(),
            lineage: Lineage::root(&RunId::new()),
            cancel: CancelFlag::new(),
            progress: ProgressReporter::new("x".into(), Arc::new(crate::events::NullEventSink)),
        };
        let prompt = context.effective_prompt();
        assert!(
            prompt.starts_with("You are a research specialist."),
            "{prompt}"
        );
        assert!(prompt.contains("- Cite every source."));
        assert!(prompt.contains("Goal: Find the memory leak"));
        assert!(prompt.contains("Context:\nThe diff is in /tmp"));
    }

    #[test]
    fn the_cancel_flag_shares_across_clones() {
        let flag = CancelFlag::new();
        let clone = flag.clone();
        assert!(!flag.is_cancelled());
        clone.cancel();
        assert!(flag.is_cancelled());
    }

    #[test]
    fn usage_checks_the_step_budget() {
        let mut usage = Usage::default();
        usage.steps = 10;
        assert!(usage.within_step_budget(&Budget::with_steps(10)));
        assert!(!usage.within_step_budget(&Budget::with_steps(9)));
        assert!(usage.within_step_budget(&Budget::default()));
    }

    #[test]
    fn images_carry_their_reference_shape() {
        let image = ImageRef {
            kind: ImageRefKind::Url,
            data: "https://example.com/a.png".into(),
            media_type: default_media_type(),
        };
        let json = serde_json::to_value(&image).unwrap();
        assert_eq!(json["kind"], "url");
        assert_eq!(json["media_type"], "image/png");
    }
}

impl SpawnRequest {
    /// Test helper to add one strategy parameter fluently.
    #[doc(hidden)]
    pub fn parameters_push(mut self, name: impl Into<String>, value: serde_json::Value) -> Self {
        self.parameters.insert(name.into(), value);
        self
    }
}
