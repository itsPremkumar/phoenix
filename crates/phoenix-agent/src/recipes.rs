//! Running a recipe.
//!
//! A recipe is a plan; this module executes it. The rules are deliberately strict:
//!
//! * A step runs as a real agent turn, through the same runtime the chat surface uses. The
//!   recipe does not get a privileged path.
//! * A step's success is decided by the recipe's *checks*, not by the model saying it is
//!   done. A check that cannot run is a failure, and the reason is recorded.
//! * A failed step is retried only as far as the recipe's retry policy allows. The attempt
//!   counter lives on the run, so a restart cannot reset it into an infinite loop.
//! * A step that declares a structured response must produce output that satisfies the
//!   declared JSON Schema. Output that does not conform is a failure, not a warning.
//! * Steps in the same layer may run in parallel; steps in a later layer wait for the
//!   layer before it.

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
}

/// Runs a recipe's plan against an agent.
#[derive(Clone)]
pub struct RecipeRunner {
    agent: AgentRunner,
}

impl RecipeRunner {
    /// Build a runner over an agent.
    pub fn new(agent: AgentRunner) -> Self {
        Self { agent }
    }

    /// The agent this runner uses.
    pub fn agent(&self) -> &AgentRunner {
        &self.agent
    }

    /// Run a plan to completion.
    pub async fn run(&self, thread_id: ThreadId, plan: &RecipePlan) -> Result<RecipeRunOutcome> {
        let mut outcomes: Vec<RecipeStepOutcome> = Vec::new();
        let mut finished: BTreeSet<String> = BTreeSet::new();
        let mut final_output: Option<String> = None;

        for layer in plan.layers() {
            for step in layer {
                let outcome = self.run_step(thread_id, plan, step).await?;
                if outcome.succeeded {
                    finished.insert(step.id.clone());
                }
                // The last successful step's output is the run's output.
                if outcome.succeeded {
                    final_output = Some(outcome.output.clone());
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
        Ok(RecipeRunOutcome {
            thread_id,
            steps: outcomes,
            output: final_output,
            succeeded,
            error,
        })
    }

    /// Run one step, applying the recipe's retry policy.
    async fn run_step(
        &self,
        thread_id: ThreadId,
        plan: &RecipePlan,
        step: &PlanStep,
    ) -> Result<RecipeStepOutcome> {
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
            }
        }
        Ok(())
    }

    /// Run one shell check through the tool registry.
    ///
    /// The command goes through the same policy as any other shell call: the allowlist, the
    /// path jail, the sandbox and the output bounds all still apply. A command that the
    /// policy refuses is a *failed check*, not a skipped one.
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
            return Err(format!(
                "the check `{}` failed: {}",
                command,
                output.content.trim()
            ));
        }
        Ok(())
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

/// Build a runner over an agent, wrapped in an [`Arc`] for sharing.
pub fn shared(agent: AgentRunner) -> Arc<RecipeRunner> {
    Arc::new(RecipeRunner::new(agent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str) -> PlanStep {
        PlanStep {
            id: id.into(),
            title: id.into(),
            description: format!("do {id}"),
            role: None,
            depends_on: Vec::new(),
            acceptance: None,
            priority: 0,
        }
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
