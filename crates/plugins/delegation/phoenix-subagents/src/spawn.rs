use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use phoenix_core::RunId;
use serde::{Deserialize, Serialize};

use crate::budget::{Budget, BudgetOverride};
use crate::error::{SubagentError, SubagentResult};
use crate::lineage::Lineage;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageRef {
    pub kind: ImageRefKind,
    pub data: String,
    #[serde(default = "default_media_type")]
    pub media_type: String,
}

fn default_media_type() -> String {
    "image/png".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRefKind {
    Url,
    Base64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RouteHint {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub reasoning_effort: Option<String>,
    pub service_tier: Option<String>,
    pub fallback_providers: Option<Vec<String>>,
    pub label: Option<String>,
    #[serde(default)]
    pub worktree: Option<bool>,
}

impl RouteHint {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedSpec {
    pub preset_id: Option<String>,
    pub role_id: Option<String>,
    pub soul: String,
    pub guidelines: Vec<String>,
    pub toolsets: Vec<String>,
    pub output_schema: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpawnRequest {
    pub goal: String,
    pub context: String,
    pub preset: Option<String>,
    pub role: Option<String>,
    pub toolsets: Vec<String>,
    pub output_schema: Option<serde_json::Value>,
    pub images: Vec<ImageRef>,
    pub group: Option<String>,
    pub route: RouteHint,
    pub strategy: Option<String>,
    pub budget: BudgetOverride,
    pub parameters: BTreeMap<String, serde_json::Value>,
    pub metadata: BTreeMap<String, serde_json::Value>,
    pub owner: Option<String>,
}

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
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl SpawnRequest {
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

    pub fn with_preset(mut self, preset: impl Into<String>) -> Self {
        self.preset = Some(preset.into());
        self
    }

    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context = context.into();
        self
    }

    pub fn with_toolsets(mut self, toolsets: &[&str]) -> Self {
        self.toolsets = toolsets.iter().map(|t| t.to_string()).collect();
        self
    }

    pub fn with_output_schema(mut self, schema: serde_json::Value) -> Self {
        self.output_schema = Some(schema);
        self
    }

    pub fn in_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    pub fn via(mut self, strategy: impl Into<String>) -> Self {
        self.strategy = Some(strategy.into());
        self
    }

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

    #[doc(hidden)]
    pub fn parameters_push(mut self, name: impl Into<String>, value: serde_json::Value) -> Self {
        self.parameters.insert(name.into(), value);
        self
    }
}

#[derive(Debug, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    pub fn shared(&self) -> CancelFlag {
        CancelFlag(Arc::clone(&self.0))
    }
}

impl Clone for CancelFlag {
    fn clone(&self) -> Self {
        self.shared()
    }
}

#[derive(Clone)]
pub struct ProgressReporter {
    run_id: String,
    sink: Arc<dyn crate::events::EventSink>,
}

impl ProgressReporter {
    pub fn new(run_id: String, sink: Arc<dyn crate::events::EventSink>) -> Self {
        Self { run_id, sink }
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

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

#[derive(Debug, Clone)]
pub struct ChildContext {
    pub run_id: RunId,
    pub request: SpawnRequest,
    pub spec: ResolvedSpec,
    pub budget: Budget,
    pub lineage: Lineage,
    pub cancel: CancelFlag,
    pub progress: ProgressReporter,
}

impl ChildContext {
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Usage {
    pub steps: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub wall_ms: u64,
}

impl Usage {
    pub fn within_step_budget(&self, budget: &Budget) -> bool {
        match budget.max_steps {
            Some(max) => self.steps <= max,
            None => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildResult {
    pub run_id: String,
    pub answer: String,
    pub structured: Option<serde_json::Value>,
    pub route_report: Option<serde_json::Value>,
    pub worktree: Option<String>,
    pub usage: Usage,
    pub group: Option<String>,
    pub truncated: bool,
}

impl ChildResult {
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
        let usage = Usage {
            steps: 10,
            ..Usage::default()
        };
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
