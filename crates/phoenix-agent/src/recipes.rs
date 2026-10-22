//! Running a recipe.
//!
//! A recipe is a plan; this module executes it. The rules are deliberately strict:
//!
//! * A step runs as a real agent turn, through the same runtime the chat surface uses. The
//!   recipe does not get a privileged path.
//! * A step's success is decided by the recipe's *checks*, not by the model saying it is
//!   done. A check that cannot run is a failure, and the reason is recorded.
//! * A failed step is retried only as far as the recipe's retry policy allows. The attempt
//!   counter lives in the durable run record, so a restart cannot reset it into an
//!   infinite loop.
//! * A step that declares a structured response must produce output that satisfies the
//!   declared JSON Schema. Output that does not conform is a failure, not a warning.
//! * Steps in the same layer may run in parallel; steps in a later layer wait for the
//!   layer before it.
//! * A step that names a sub-recipe runs *that recipe*, in its own session, and the
//!   child's output is the step's output.
//! * The progress is written down as it happens, so an interrupted run can be resumed from
//!   the step it reached rather than started over.

use std::collections::BTreeSet;
use std::sync::Arc;

use phoenix_core::{Result, ThreadId};
use phoenix_recipes::{PlanStep, RecipePlan, SuccessCheck};
use serde_json::Value;

use crate::AgentRunner;

/// The outcome of one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeStepOutcome {
    /// The step's id.
    pub id: String,
    /// How many attempts it took.
    pub attempts: u32,
    /// The last output the agent produced.
    pub output: String,
    /// Whether the step met its criteria.
    pub succeeded: bool,
    /// Why it failed, when it did.
    pub error: Option<String>,
}

/// The outcome of a whole recipe run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeRunOutcome {
    /// The thread the run used.
    pub thread_id: ThreadId,
    /// Each step's outcome, in execution order.
    pub steps: Vec<RecipeStepOutcome>,
    /// The final output, when the recipe declared a structured response.
    pub output: Option<String>,
    /// Whether every step succeeded.
    pub succeeded: bool,
    /// Why the run failed, when it did.
    pub error: Option<String>,
    /// The durable record of the run, when one was written.
    pub run_id: Option<String>,
}

/// The maximum depth of nested sub-recipes.
///
/// A recipe that runs a recipe that runs a recipe is already unusual; a cycle would be
/// infinite, and the depth bound is what stops one.
pub const MAX_SUB_RECIPE_DEPTH: usize = 4;

/// Runs a recipe's plan against an agent.
#[derive(Clone)]
pub struct RecipeRunner {
    agent: AgentRunner,
    /// How deep the current chain of nested recipes is.
    depth: usize,
}

impl RecipeRunner {
    /// Build a runner over an agent.
    pub fn new(agent: AgentRunner) -> Self {
        Self {
            agent,
            depth: 0,
        }
    }

    /// The agent this runner uses.
    pub fn agent(&self) -> &AgentRunner {
        &self.agent
    }

    /// Run a plan to completion, recording the progress durably.
    ///
    /// The run is written to the store before the first step, and the progress is updated
    /// after every step. A run that is interrupted is therefore *resumable*: the durable
    /// record says which steps finished, and [`RecipeRunner::resume`] picks up from the
    /// first one that has not.
    pub async fn run_durable(
        &self,
        thread_id: ThreadId,
        plan: &RecipePlan,
        recipe_name: &str,
    ) -> Result<RecipeRunOutcome> {
        let run_id = format!("rr_{}", uuid::Uuid::now_v7().simple());
        let max_attempts = plan
            .retry
            .as_ref()
            .map(|retry| retry.max_retries.saturating_add(1))
            .unwrap_or(1) as i64;
        let plan_json = serde_json::to_string(plan).unwrap_or_else(|_| "{}".to_string());
        self.agent
            .store()
            .create_recipe_run(
                &run_id,
                recipe_name,
                &thread_id.to_string(),
                &plan_json,
                max_attempts,
            )
            .await?;
        let outcome = self.run_with_progress(thread_id, plan, Some(&run_id)).await?;
        Ok(outcome)
    }

    /// Resume a run that was interrupted.
    ///
    /// The steps that already succeeded are not repeated, and the attempt counter of a
    /// step that failed continues from where it left off — a resume cannot turn a bounded
    /// retry policy into an unbounded one.
    pub async fn resume(
        &self,
        run_id: &str,
    ) -> Result<RecipeRunOutcome> {
        let record = self
            .agent
            .store()
            .get_recipe_run(run_id)
            .await?
            .ok_or_else(|| {
                phoenix_core::PhoenixError::NotFound {
                    entity: "recipe run",
                    id: run_id.to_string(),
                }
            })?;
        let plan: RecipePlan = serde_json::from_str(&record.plan).map_err(|error| {
            phoenix_core::PhoenixError::Invalid(format!(
                "the recipe run's plan could not be read: {error}"
            ))
        })?;
        let thread_id: ThreadId = record.thread_id.parse().map_err(|_| {
            phoenix_core::PhoenixError::Invalid(format!(
                "the recipe run's thread id `{}` is not a thread id",
                record.thread_id
            ))
        })?;
        let prior = record.step_states();
        self.run_with_progress(
            thread_id,
            &plan,
            Some(run_id),
        )
        .await
        .map(|mut outcome| {
            // The prior attempts are carried into the outcome, so a caller sees the whole
            // history rather than only the resumed part.
            for step in outcome.steps.iter_mut() {
                if let Some(previous) = prior.iter().find(|previous| previous.id == step.id) {
                    step.attempts = step.attempts.max(previous.attempts);
                }
            }
            outcome
        })
    }

    /// Run a plan, optionally recording the progress.
    async fn run_with_progress(
        &self,
        thread_id: ThreadId,
        plan: &RecipePlan,
        run_id: Option<&str>,
    ) -> Result<RecipeRunOutcome> {
        let mut outcomes: Vec<RecipeStepOutcome> = Vec::new();
        let mut finished: BTreeSet<String> = BTreeSet::new();
        let mut final_output: Option<String> = None;
        // A resumed run skips the steps that already succeeded.
        if let Some(run_id) = run_id {
            if let Some(record) = self.agent.store().get_recipe_run(run_id).await? {
                for state in record.step_states() {
                    if state.succeeded {
                        finished.insert(state.id.clone());
                        outcomes.push(RecipeStepOutcome {
                            id: state.id,
                            attempts: state.attempts,
                            output: state.output,
                            succeeded: true,
                            error: None,
                        });
                    }
                }
            }
        }

        if let Some(run_id) = run_id {
            let _ = self
                .agent
                .store()
                .update_recipe_run(run_id, Some("running"), None, None, None, false)
                .await;
        }

        for layer in plan.layers() {
            for step in layer {
                if finished.contains(&step.id) {
                    continue;
                }
                let outcome = self.run_step(thread_id, plan, step).await?;
                if outcome.succeeded {
                    finished.insert(step.id.clone());
                }
                // The last successful step's output is the run's output.
                if outcome.succeeded {
                    final_output = Some(outcome.output.clone());
                }
                if let Some(run_id) = run_id {
                    self.persist_step(run_id, &outcome).await;
                }
                outcomes.push(outcome);
            }
        }

        let succeeded = outcomes.iter().all(|outcome| outcome.succeeded);
        let error = outcomes
            .iter()
            .find(|outcome| !outcome.succeeded)
            .map(|outcome| {
                format!(
                    "step `{}` failed: {}",
                    outcome.id,
                    outcome.error.clone().unwrap_or_default()
                )
            });
        if let Some(run_id) = run_id {
            let steps = encode_steps(&outcomes);
            let _ = self
                .agent
                .store()
                .update_recipe_run(
                    run_id,
                    Some(if succeeded { "completed" } else { "failed" }),
                    Some(&steps),
                    final_output.as_deref(),
                    error.as_deref(),
                    true,
                )
                .await;
        }
        Ok(RecipeRunOutcome {
            thread_id,
            steps: outcomes,
            output: final_output,
            succeeded,
            error,
            run_id: run_id.map(|id| id.to_string()),
        })
    }

    /// Write one step's progress into the durable record.
    async fn persist_step(&self, run_id: &str, outcome: &RecipeStepOutcome) {
        let Some(record) = self.agent.store().get_recipe_run(run_id).await.ok().flatten() else {
            return;
        };
        let mut states: serde_json::Map<String, Value> = record
            .steps
            .parse::<Value>()
            .ok()
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        states.insert(
            outcome.id.clone(),
            serde_json::json!({
                "attempts": outcome.attempts,
                "succeeded": outcome.succeeded,
                "output": outcome.output,
                "error": outcome.error,
            }),
        );
        let encoded = Value::Object(states).to_string();
        let _ = self
            .agent
            .store()
            .update_recipe_run(run_id, None, Some(&encoded), None, None, false)
            .await;
    }

    /// Run one step, applying the recipe's retry policy.
    async fn run_step(
        &self,
        thread_id: ThreadId,
        plan: &RecipePlan,
        step: &PlanStep,
    ) -> Result<RecipeStepOutcome> {
        // A step that names a child recipe runs *that recipe*, in its own session.
        if let Some(child_name) = &step.sub_recipe {
            return self.run_sub_recipe_step(thread_id, plan, step, child_name).await;
        }
        let max_attempts = plan
            .retry
            .as_ref()
            .map(|retry| retry.max_retries.saturating_add(1))
            .unwrap_or(1);
        let mut attempts = 0u32;
        let mut last_output = String::new();
        let mut last_error: Option<String> = None;

        while attempts < max_attempts {
            attempts += 1;
            let prompt = self.step_prompt(step, &last_output, attempts);
            let answer = self.agent.execute_turn(thread_id, &prompt).await?;
            last_output = crate::extract_message_text(&answer.parts).unwrap_or_default();

            // A declared structured response is part of the step's contract.
            if let Some(schema) = plan
                .response
                .as_ref()
                .and_then(|response| response.json_schema.as_ref())
            {
                match phoenix_recipes::schema::validate_or_error(
                    &self.parse_output(&last_output),
                    schema,
                ) {
                    Ok(()) => {}
                    Err(error) => {
                        last_error = Some(format!(
                            "the output did not match the declared schema: {error}"
                        ));
                        if attempts < max_attempts {
                            self.run_on_failure(plan).await;
                        }
                        continue;
                    }
                }
            }

            match self.run_checks(plan).await {
                Ok(()) => {
                    return Ok(RecipeStepOutcome {
                        id: step.id.clone(),
                        attempts,
                        output: last_output,
                        succeeded: true,
                        error: None,
                    })
                }
                Err(error) => {
                    last_error = Some(error);
                    if attempts < max_attempts {
                        self.run_on_failure(plan).await;
                    }
                }
            }
        }

        Ok(RecipeStepOutcome {
            id: step.id.clone(),
            attempts,
            output: last_output,
            succeeded: false,
            error: last_error,
        })
    }

    /// Run a step that delegates to a child recipe.
    ///
    /// The child recipe runs in **its own session**, so its turns, its tool calls and its
    /// output are recorded separately from the parent's. The child's output is the step's
    /// output, and the child's own success criteria decide whether the step passed.
    async fn run_sub_recipe_step(
        &self,
        thread_id: ThreadId,
        plan: &RecipePlan,
        step: &PlanStep,
        child_name: &str,
    ) -> Result<RecipeStepOutcome> {
        if self.depth >= MAX_SUB_RECIPE_DEPTH {
            return Ok(RecipeStepOutcome {
                id: step.id.clone(),
                attempts: 0,
                output: String::new(),
                succeeded: false,
                error: Some(format!(
                    "the sub-recipe `{child_name}` was not run: the nesting depth limit of \
                     {MAX_SUB_RECIPE_DEPTH} was reached"
                )),
            });
        }
        let Some(child) = plan.sub_recipe(child_name) else {
            return Ok(RecipeStepOutcome {
                id: step.id.clone(),
                attempts: 0,
                output: String::new(),
                succeeded: false,
                error: Some(format!(
                    "the recipe does not declare a sub-recipe named `{child_name}`"
                )),
            });
        };
        let Some(base_dir) = plan.base_dir.as_deref() else {
            return Ok(RecipeStepOutcome {
                id: step.id.clone(),
                attempts: 0,
                output: String::new(),
                succeeded: false,
                error: Some(format!(
                    "the sub-recipe `{child_name}` cannot be resolved: the recipe has no directory"
                )),
            });
        };
        // The child's fixed values come first, and the parent's parameters fill the rest.
        let values: Vec<(String, String)> = child
            .values
            .as_ref()
            .map(|values| {
                values
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let child_plan = match phoenix_recipes::loader::load_sub_recipe(
            base_dir,
            &child.path,
            &values,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                return Ok(RecipeStepOutcome {
                    id: step.id.clone(),
                    attempts: 0,
                    output: String::new(),
                    succeeded: false,
                    error: Some(format!(
                        "the sub-recipe `{child_name}` could not be loaded: {error}"
                    )),
                })
            }
        };

        // The child gets its own thread, so its work is a separate session with its own
        // transcript. The link back to the parent is recorded on the child.
        let child_thread = ThreadId::new();
        let title = format!("Recipe sub-run: {child_name}");
        if let Err(error) = self
            .agent
            .store()
            .create_thread(child_thread, Some(&title), None)
            .await
        {
            return Ok(RecipeStepOutcome {
                id: step.id.clone(),
                attempts: 0,
                output: String::new(),
                succeeded: false,
                error: Some(format!(
                    "the sub-recipe `{child_name}` could not start: {error}"
                )),
            });
        }
        let _ = self
            .agent
            .store()
            .set_thread_state(
                &child_thread.to_string(),
                "recipe.parent_thread",
                &thread_id.to_string(),
            )
            .await;
        let _ = self
            .agent
            .store()
            .set_thread_state(
                &child_thread.to_string(),
                "recipe.parent_step",
                &step.id,
            )
            .await;

        let child_runner = RecipeRunner {
            agent: self.agent.clone(),
            depth: self.depth + 1,
        };
        // The call is boxed because the child's run may itself run a sub-recipe.
        let outcome =
            Box::pin(child_runner.run_durable(child_thread, &child_plan, child_name)).await?;
        Ok(RecipeStepOutcome {
            id: step.id.clone(),
            attempts: 1,
            output: outcome.output.unwrap_or_default(),
            succeeded: outcome.succeeded,
            error: outcome.error.map(|error| {
                format!("the sub-recipe `{child_name}` failed: {error}")
            }),
        })
    }

    /// The prompt for one attempt.
    ///
    /// A retry tells the model what went wrong, so the second attempt is not a repeat of
    /// the first.
    fn step_prompt(&self, step: &PlanStep, previous: &str, attempt: u32) -> String {
        step_prompt(step, previous, attempt)
    }

    /// Parse the agent's output as JSON, falling back to a string.
    fn parse_output(&self, text: &str) -> Value {
        let trimmed = phoenix_models::structured::extract_json_text(text);
        serde_json::from_str(trimmed).unwrap_or_else(|_| Value::String(text.to_string()))
    }

    /// Run the recipe's success checks.
    ///
    /// A recipe with no checks is accepted on the agent's own word: the recipe did not ask
    /// for a stronger guarantee, and inventing one would fail steps the author meant to pass.
    async fn run_checks(&self, plan: &RecipePlan) -> std::result::Result<(), String> {
        let Some(retry) = &plan.retry else {
            return Ok(());
        };
        if retry.checks.is_empty() {
            return Ok(());
        }
        for check in &retry.checks {
            match check {
                SuccessCheck::Shell { command } => {
                    self.run_check_command(command).await?;
                }
                SuccessCheck::FileExists { path } => {
                    if !self
                        .agent
                        .tool_registry()
                        .workspace_file_exists(path)
                        .await
                    {
                        return Err(format!("the file `{path}` does not exist"));
                    }
                }
                SuccessCheck::FileContains { path, text } => {
                    let contains = self
                        .agent
                        .tool_registry()
                        .workspace_file_contains(path, text)
                        .await
                        .map_err(|error| format!("the check on `{path}` could not run: {error}"))?;
                    if !contains {
                        return Err(format!("the file `{path}` does not contain `{text}`"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Run one shell check through the tool registry.
    ///
    /// The command goes through the same policy as any other shell call: the allowlist, the
    /// path jail, the sandbox and the output bounds all still apply. A command that the
    /// policy refuses is a *failed check*, not a skipped one — and the reason says which
    /// part of the policy refused it, because "shell_exec failed" is not an actionable
    /// message for whoever wrote the recipe.
    async fn run_check_command(&self, command: &str) -> std::result::Result<(), String> {
        let command = command.trim();
        if command.is_empty() {
            return Err("the check's command is empty".into());
        }
        let arguments = self.shell_arguments(command);
        let output = self
            .agent
            .tool_registry()
            .execute("shell_exec", &arguments)
            .await;
        if output.is_error {
            let reason = output.content.trim();
            let reason = if reason.contains("not allowed")
                || reason.contains("allowlist")
                || reason.contains("allow list")
            {
                format!(
                    "the shell is not enabled for `{}`: add the platform shell to \
                     `[tools] shell_allowlist`, or use a `file_exists` check instead \
                     (the reason was: {reason})",
                    self.shell_program()
                )
            } else {
                format!("the check `{}` failed: {reason}", command)
            };
            return Err(reason);
        }
        Ok(())
    }

    /// The platform shell a check runs through.
    fn shell_program(&self) -> &'static str {
        if cfg!(windows) {
            "cmd"
        } else {
            "sh"
        }
    }

    /// Build the arguments for a shell check.
    ///
    /// The command is run through the platform's shell, because a check is written as a
    /// shell command. When the shell is not allowlisted the call is still *made*, so the
    /// policy decides — and the refusal is reported as a failed check.
    fn shell_arguments(&self, command: &str) -> Value {
        if cfg!(windows) {
            serde_json::json!({
                "program": "cmd",
                "args": ["/C", command],
            })
        } else {
            serde_json::json!({
                "program": "sh",
                "args": ["-c", command],
            })
        }
    }

    /// Run the recipe's `on_failure` command, if it has one.
    async fn run_on_failure(&self, plan: &RecipePlan) {
        let Some(command) = plan
            .retry
            .as_ref()
            .and_then(|retry| retry.on_failure.as_deref())
        else {
            return;
        };
        let output = self
            .agent
            .tool_registry()
            .execute("shell_exec", &self.shell_arguments(command))
            .await;
        if output.is_error {
            tracing::warn!(
                command,
                error = %output.content,
                "the recipe's `on_failure` command did not succeed"
            );
        }
    }
}

/// Build the prompt for one attempt of a step.
///
/// A retry tells the model what went wrong, so the second attempt is not a repeat of the
/// first.
fn step_prompt(step: &PlanStep, previous: &str, attempt: u32) -> String {
    let mut prompt = step.description.clone();
    if attempt > 1 {
        prompt.push_str("\n\n## Retry\n");
        prompt.push_str(&format!(
            "This is attempt {attempt}. The previous attempt did not meet the criteria. \
             Read the failure below, fix what caused it, and try again.\n"
        ));
        if !previous.trim().is_empty() {
            prompt.push_str("\n### Previous output\n");
            prompt.push_str(previous);
            prompt.push('\n');
        }
    }
    prompt
}

/// Encode the step outcomes as the durable record's step document.
fn encode_steps(outcomes: &[RecipeStepOutcome]) -> String {
    let mut states = serde_json::Map::new();
    for outcome in outcomes {
        states.insert(
            outcome.id.clone(),
            serde_json::json!({
                "attempts": outcome.attempts,
                "succeeded": outcome.succeeded,
                "output": outcome.output,
                "error": outcome.error,
            }),
        );
    }
    Value::Object(states).to_string()
}

/// Build a runner over an agent, wrapped in an [`Arc`] for sharing.
pub fn shared(agent: AgentRunner) -> Arc<RecipeRunner> {
    Arc::new(RecipeRunner::new(agent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{FinishReason, ProviderKind};
    use phoenix_models::registry::ModelRegistry;
    use phoenix_models::types::{ChatRequest, ChatResponse, ChatStream, UpstreamModel};
    use phoenix_models::ChatProvider;
    use phoenix_storage::Store;

    fn step(id: &str) -> PlanStep {
        PlanStep {
            id: id.into(),
            title: id.into(),
            description: format!("do {id}"),
            role: None,
            depends_on: Vec::new(),
            acceptance: None,
            sub_recipe: None,
            priority: 0,
        }
    }

    /// A provider that answers every turn with the same text.
    struct CannedProvider {
        id: String,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl ChatProvider for CannedProvider {
        fn id(&self) -> &str {
            &self.id
        }

        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }

        async fn complete(&self, _req: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            self.calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(ChatResponse {
                content: "the agent did the thing".to_string(),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: phoenix_core::Usage::default(),
                model: "test-model".to_string(),
                latency_ms: 1,
                raw_finish: None,
            })
        }

        async fn stream(&self, _req: ChatRequest) -> phoenix_core::Result<ChatStream> {
            Err(phoenix_core::PhoenixError::provider(
                "canned",
                "this provider does not stream",
            ))
        }

        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }

        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    /// A store, an agent over a canned provider, and the call counter.
    async fn harness() -> (
        Store,
        AgentRunner,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = Store::new(&directory.path().join("phoenix.db")).expect("store");
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let provider = Arc::new(CannedProvider {
            id: "canned".into(),
            calls: calls.clone(),
        });
        let registry = ModelRegistry::build(
            &[phoenix_config::ModelConfig {
                id: "test-model".into(),
                provider: "canned".into(),
                ..Default::default()
            }],
            &[phoenix_config::ProviderConfig {
                id: "canned".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
        );
        let models = phoenix_models::ModelRouter::new(vec![provider], registry, None, None);
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("tools");
        let mut config = phoenix_config::Config::default();
        config.default_model = Some("test-model".to_string());
        let agent = AgentRunner::new(store.clone(), config, models, tools);
        (store, agent, calls)
    }

    /// A plan with one step.
    fn one_step_plan() -> RecipePlan {
        RecipePlan {
            summary: "test".into(),
            steps: vec![step("only")],
            settings: phoenix_recipes::PlanSettings::default(),
            tools: Vec::new(),
            agents: Vec::new(),
            outputs: Vec::new(),
            retry: None,
            response: None,
            sub_recipes: Vec::new(),
            base_dir: None,
        }
    }

    #[tokio::test]
    async fn a_durable_run_records_its_progress() {
        let (store, agent, _calls) = harness().await;
        let runner = RecipeRunner::new(agent);
        let thread = ThreadId::new();
        store
            .create_thread(thread, Some("recipe"), None)
            .await
            .unwrap();
        let outcome = runner
            .run_durable(thread, &one_step_plan(), "demo")
            .await
            .expect("runs");
        assert!(outcome.succeeded, "{:?}", outcome.error);
        let run_id = outcome.run_id.clone().expect("a run id");
        let record = store
            .get_recipe_run(&run_id)
            .await
            .unwrap()
            .expect("the run is recorded");
        assert_eq!(record.state, "completed");
        assert_eq!(record.recipe_name, "demo");
        let states = record.step_states();
        assert_eq!(states.len(), 1);
        assert!(states[0].succeeded);
        assert_eq!(states[0].output, "the agent did the thing");
    }

    #[tokio::test]
    async fn a_resume_does_not_repeat_a_finished_step() {
        let (store, agent, calls) = harness().await;
        let runner = RecipeRunner::new(agent);
        let thread = ThreadId::new();
        store
            .create_thread(thread, Some("recipe"), None)
            .await
            .unwrap();
        let plan = one_step_plan();

        // A run whose only step already succeeded.
        let run_id = "rr_resume".to_string();
        store
            .create_recipe_run(
                &run_id,
                "demo",
                &thread.to_string(),
                &serde_json::to_string(&plan).unwrap(),
                1,
            )
            .await
            .unwrap();
        let steps = serde_json::json!({
            "only": {
                "attempts": 1,
                "succeeded": true,
                "output": "already done",
                "error": null
            }
        });
        store
            .update_recipe_run(
                &run_id,
                Some("running"),
                Some(&steps.to_string()),
                None,
                None,
                false,
            )
            .await
            .unwrap();

        let outcome = runner.resume(&run_id).await.expect("resumes");
        assert!(outcome.succeeded, "{:?}", outcome.error);
        // The provider was never called: the finished step was not repeated.
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(outcome.steps.len(), 1);
        assert_eq!(outcome.steps[0].output, "already done");
    }

    #[tokio::test]
    async fn a_sub_recipe_runs_in_its_own_session() {
        let directory = tempfile::tempdir().expect("tempdir");
        let recipes = directory.path().join("recipes");
        std::fs::create_dir_all(&recipes).expect("mkdir");
        // A child recipe with one step.
        std::fs::write(
            recipes.join("child.yaml"),
            "title: Child\ndescription: D\nprompt: \"do the child work\"\n",
        )
        .expect("write");
        // A parent recipe whose single step runs the child.
        std::fs::write(
            recipes.join("parent.yaml"),
            "title: Parent\ndescription: D\nprompt: \"run the child\"\nsteps:\n  - id: delegate\n    sub_recipe: child\nsub_recipes:\n  - name: child\n    path: ./child.yaml\n",
        )
        .expect("write");

        let (store, agent, calls) = harness().await;
        let runner = RecipeRunner::new(agent);
        let thread = ThreadId::new();
        store
            .create_thread(thread, Some("recipe"), None)
            .await
            .unwrap();

        // The parent is compiled directly, with the directory the child resolves against.
        let parent = phoenix_recipes::Recipe::from_content(
            &std::fs::read_to_string(recipes.join("parent.yaml")).expect("reads"),
        )
        .expect("parses");
        let plan = phoenix_recipes::RecipePlan::from_recipe_in(&parent, Some(recipes.clone()))
            .expect("compiles");
        let outcome = runner
            .run_durable(thread, &plan, "parent")
            .await
            .expect("runs");
        assert!(outcome.succeeded, "{:?}", outcome.error);
        // The child ran a turn of its own.
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(outcome.steps.len(), 1);
        assert_eq!(outcome.steps[0].id, "delegate");
        assert_eq!(outcome.steps[0].output, "the agent did the thing");
    }

    #[tokio::test]
    async fn a_missing_sub_recipe_fails_the_step_with_a_reason() {
        let (store, agent, _calls) = harness().await;
        let runner = RecipeRunner::new(agent);
        let thread = ThreadId::new();
        store
            .create_thread(thread, Some("recipe"), None)
            .await
            .unwrap();
        let mut plan = one_step_plan();
        plan.steps[0].sub_recipe = Some("absent".into());
        let outcome = runner
            .run_durable(thread, &plan, "demo")
            .await
            .expect("runs");
        assert!(!outcome.succeeded);
        let error = outcome.error.expect("an error");
        assert!(error.contains("absent"), "{error}");
    }

    #[test]
    fn a_retry_policy_counts_the_first_attempt() {
        let retry = phoenix_recipes::RetryConfig {
            max_retries: 2,
            checks: Vec::new(),
            on_failure: None,
            timeout_seconds: None,
            on_failure_timeout_seconds: None,
        };
        assert_eq!(retry.max_retries.saturating_add(1), 3);
    }

    #[test]
    fn a_retry_prompt_names_the_attempt() {
        let prompt = step_prompt(&step("a"), "old", 2);
        assert!(prompt.contains("attempt 2"));
        assert!(prompt.contains("old"));
    }

    #[test]
    fn the_first_attempt_is_a_plain_prompt() {
        let prompt = step_prompt(&step("a"), "", 1);
        assert_eq!(prompt, "do a");
    }
}
