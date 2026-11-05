//! `PhasedFanOutWorkflow` (`swarms/structs/phased_fan_out_workflow.py` port):
//! a lead agent emits a JSON `WorkflowPlan` (phases → steps, with `{step_id}`
//! and `{item}` placeholder prompts, `for_each` fan-out, optional
//! `output_schema`), the plan is validated and repaired, phases execute
//! concurrently with bounded parallelism, and the lead combines `return_steps`.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Plan step (`Step`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub agent: String,
    #[serde(default)]
    pub prompt: String,
    /// Fan-out source: `"<step_id>.<field>"` — one run per list item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_each: Option<String>,
    /// JSON schema forcing structured output for this step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
}

/// Plan phase — its steps run in parallel.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PlanPhase {
    pub title: String,
    pub steps: Vec<PlanStep>,
}

/// Full plan (`WorkflowPlan`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkflowPlan {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub inline_agents: Vec<InlineAgentSpec>,
    pub phases: Vec<PlanPhase>,
    #[serde(default)]
    pub return_steps: Vec<String>,
}

/// An agent invented by the lead for one run (`InlineAgentSpec`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct InlineAgentSpec {
    pub name: String,
    pub system_prompt: String,
}

/// Lead-planned fan-out workflow.
pub struct PhasedFanOutWorkflow {
    ctx: SwarmContext,
    name: String,
    lead: Arc<SwarmAgent>,
    agents: Vec<Arc<SwarmAgent>>,
    allow_inline_agents: bool,
    max_agents: usize,
    max_concurrent_agents: usize,
    max_retries: usize,
    max_plan_attempts: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
    last_plan: RwLock<Option<WorkflowPlan>>,
}

impl PhasedFanOutWorkflow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        lead: Option<Arc<SwarmAgent>>,
        agents: Vec<Arc<SwarmAgent>>,
        allow_inline_agents: bool,
        max_agents: usize,
        max_concurrent_agents: usize,
        max_retries: usize,
        max_plan_attempts: usize,
        output_type: OutputType,
    ) -> Self {
        let lead = lead.unwrap_or_else(|| {
            Arc::new(
                SwarmAgent::builder("Lead", ctx.llm.clone())
                    .description("Plans phased fan-out workflows")
                    .build(),
            )
        });
        Self {
            ctx,
            name: name.into(),
            lead,
            agents,
            allow_inline_agents,
            max_agents: max_agents.max(1),
            max_concurrent_agents: max_concurrent_agents.max(1),
            max_retries: max_retries.max(1),
            max_plan_attempts: max_plan_attempts.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
            last_plan: RwLock::new(None),
        }
    }

    /// Ask the lead for a plan, validating and repairing up to
    /// `max_plan_attempts` (`plan` + `validate_plan`).
    pub async fn plan(&self, task: &str) -> Result<WorkflowPlan> {
        let known: Vec<String> = self.agents.iter().map(|a| a.name.clone()).collect();
        let schema = json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "description": {"type": "string"},
                "inline_agents": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string"},
                            "system_prompt": {"type": "string"}
                        },
                        "required": ["name", "system_prompt"]
                    }
                },
                "phases": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": {"type": "string"},
                            "steps": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "id": {"type": "string"},
                                        "agent": {"type": "string"},
                                        "prompt": {"type": "string"},
                                        "for_each": {"type": "string"},
                                        "output_schema": {"type": "object"}
                                    },
                                    "required": ["id", "agent", "prompt"]
                                }
                            }
                        },
                        "required": ["title", "steps"]
                    }
                },
                "return_steps": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["phases"]
        });
        let mut last_error = String::new();
        for _attempt in 0..self.max_plan_attempts {
            let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
            request.messages.push(crate::swarms::types::ChatTurn::system(
                "You are a workflow planning lead. Emit a phased plan whose steps reference the available agents by name. \
                 Prompts may contain {step_id} placeholders referencing other step outputs and {item} for for_each fan-out. \
                 Respond only through the emit_plan function.",
            ));
            let mut user = format!(
                "Task: {task}\n\nAvailable agents: {} (inline agents {}allowed, max {})",
                known.join(", "),
                if self.allow_inline_agents { "" } else { "not " },
                self.max_agents
            );
            if !last_error.is_empty() {
                user.push_str(&format!("\n\nThe previous plan was invalid: {last_error}. Fix it and emit the plan again."));
            }
            request
                .messages
                .push(crate::swarms::types::ChatTurn::user(user));
            match request_json(self.ctx.llm.as_ref(), &request, "emit_plan", schema.clone()).await {
                Ok(value) => {
                    let plan: WorkflowPlan = serde_json::from_value(value)
                        .map_err(|e| SwarmsError::Parse(e.to_string()))?;
                    match self.validate_plan(&plan) {
                        Ok(()) => {
                            *self.last_plan.write() = Some(plan.clone());
                            return Ok(plan);
                        }
                        Err(e) => last_error = e.to_string(),
                    }
                }
                Err(e) => last_error = e.to_string(),
            }
        }
        Err(SwarmsError::Parse(format!(
            "lead failed to produce a valid plan after {} attempts: {last_error}",
            self.max_plan_attempts
        )))
    }

    fn validate_plan(&self, plan: &WorkflowPlan) -> Result<()> {
        let mut known: Vec<String> = self.agents.iter().map(|a| a.name.clone()).collect();
        for inline in &plan.inline_agents {
            if !self.allow_inline_agents {
                return Err(SwarmsError::invalid(
                    "plan uses inline agents but they are not allowed",
                ));
            }
            known.push(inline.name.clone());
        }
        if known.len() > self.max_agents {
            return Err(SwarmsError::invalid(format!(
                "plan references {} agents (max {})",
                known.len(),
                self.max_agents
            )));
        }
        let mut step_ids: Vec<String> = Vec::new();
        for phase in &plan.phases {
            for step in &phase.steps {
                if step.id.is_empty() {
                    return Err(SwarmsError::invalid("plan step has empty id"));
                }
                if !known.contains(&step.agent) {
                    return Err(SwarmsError::invalid(format!(
                        "plan step '{}' references unknown agent '{}'",
                        step.id, step.agent
                    )));
                }
                if let Some(source) = &step.for_each {
                    let source_id = source.split('.').next().unwrap_or_default();
                    if !step_ids.contains(&source_id.to_owned()) {
                        return Err(SwarmsError::invalid(format!(
                            "for_each source '{source_id}' is not an earlier step"
                        )));
                    }
                }
                step_ids.push(step.id.clone());
            }
        }
        Ok(())
    }

    fn worker_for(&self, plan: &WorkflowPlan, name: &str) -> Option<Arc<SwarmAgent>> {
        if let Some(agent) = self.agents.iter().find(|a| a.name == name) {
            return Some(agent.clone());
        }
        plan.inline_agents
            .iter()
            .find(|inline| inline.name == name)
            .map(|inline| {
                Arc::new(
                    SwarmAgent::builder(&inline.name, self.ctx.llm.clone())
                        .system_prompt(inline.system_prompt.clone())
                        .build(),
                )
            })
    }

    async fn run_step(
        &self,
        plan: &WorkflowPlan,
        step: &PlanStep,
        outputs: &BTreeMap<String, Value>,
        conversation: &Arc<Conversation>,
    ) -> Result<Value> {
        let agent = self
            .worker_for(plan, &step.agent)
            .ok_or_else(|| SwarmsError::invalid(format!("unknown agent '{}'", step.agent)))?;
        // Fill placeholders from prior outputs.
        let mut prompt = step.prompt.clone();
        for (id, value) in outputs {
            prompt = prompt.replace(&format!("{{{id}}}"), &value.to_string());
        }
        let mut last_err = None;
        for _ in 0..self.max_retries {
            let result = match &step.output_schema {
                Some(schema) => {
                    agent
                        .run_structured(
                            &prompt,
                            &format!("emit_{}", step.id.replace('-', "_")),
                            schema.clone(),
                        )
                        .await
                }
                None => agent
                    .run_shared(conversation, Some(&prompt), None)
                    .await
                    .map(Value::String),
            };
            match result {
                Ok(value) => return Ok(value),
                Err(e) => {
                    last_err = Some(SwarmsError::Agent {
                        agent: step.agent.clone(),
                        message: e.to_string(),
                    });
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SwarmsError::invalid("step failed")))
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::PhasedFanOutWorkflow, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let plan = self.plan(task).await?;
        conversation.add_system(format!(
            "Plan: {} ({} phase(s))",
            plan.name,
            plan.phases.len()
        ));
        let mut outputs: BTreeMap<String, Value> = BTreeMap::new();
        for phase in &plan.phases {
            // Expand for_each fan-out into one concrete step per item.
            let mut expanded_steps: Vec<PlanStep> = Vec::new();
            for step in &phase.steps {
                let items: Vec<Option<Value>> = match &step.for_each {
                    Some(source) => {
                        let field = source
                            .split_once('.')
                            .map(|x| x.1)
                            .unwrap_or_default()
                            .to_owned();
                        let source_id = source.split('.').next().unwrap_or_default();
                        let source_value = outputs.get(source_id).cloned().unwrap_or(Value::Null);
                        match (field.is_empty(), source_value) {
                            (true, Value::Array(items)) => items.into_iter().map(Some).collect(),
                            (false, Value::Array(items)) => items
                                .into_iter()
                                .map(|item| item.get(&field).cloned())
                                .collect(),
                            _ => vec![None],
                        }
                    }
                    None => vec![None],
                };
                if items.is_empty() {
                    continue;
                }
                for (index, item) in items.into_iter().enumerate() {
                    let mut concrete = step.clone();
                    if let Some(item) = &item {
                        concrete.prompt = concrete.prompt.replace("{item}", &item.to_string());
                        concrete.id = format!("{}[{}]", step.id, index);
                    }
                    expanded_steps.push(concrete);
                }
            }
            // Run the phase's steps with bounded concurrency.
            let jobs: Vec<_> = expanded_steps
                .iter()
                .cloned()
                .map(|step| {
                    let conversation = conversation.clone();
                    let outputs = outputs.clone();
                    let plan = plan.clone();
                    async move {
                        self.run_step(&plan, &step, &outputs, &conversation)
                            .await
                            .map(|v| (step.id.clone(), v))
                    }
                })
                .collect();
            let results = run_bounded(jobs, self.max_concurrent_agents).await;
            for result in results {
                let (id, value) = result?;
                let base_id =
                    id.trim_end_matches(|c: char| c.is_ascii_digit() || c == '[' || c == ']');
                let speaker = plan
                    .phases
                    .iter()
                    .flat_map(|p| p.steps.iter())
                    .find(|s| s.id == base_id)
                    .map(|s| s.agent.clone())
                    .unwrap_or_else(|| id.clone());
                conversation.add(&speaker, value.to_string(), None, None);
                outputs.insert(id, value);
            }
        }
        // Combine return steps through the lead.
        let combined: Vec<String> = plan
            .return_steps
            .iter()
            .filter_map(|id| outputs.get(id).map(|v| format!("{id}: {v}")))
            .collect();
        let combine_prompt = format!(
            "Original task: {task}\n\nStep outputs:\n{}\n\nProduce the final answer to the original task from these step outputs.",
            if combined.is_empty() {
                outputs
                    .iter()
                    .map(|(id, v)| format!("{id}: {v}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                combined.join("\n")
            }
        );
        let final_answer = self
            .lead
            .run_shared(&conversation, Some(&combine_prompt), None)
            .await?;
        conversation.add(&self.lead.name, final_answer.clone(), None, None);
        Ok(match self.output_type {
            OutputType::Final => Value::String(final_answer),
            _ => {
                let mut map = serde_json::Map::new();
                for (id, value) in &outputs {
                    map.insert(id.clone(), value.clone());
                }
                map.insert("final".to_owned(), Value::String(final_answer));
                map.insert(
                    "plan".to_owned(),
                    serde_json::to_value(&plan).unwrap_or(Value::Null),
                );
                Value::Object(map)
            }
        })
    }

    /// The plan from the most recent run (`last_plan`).
    pub fn last_plan(&self) -> Option<WorkflowPlan> {
        self.last_plan.read().clone()
    }
}

impl_structure!(PhasedFanOutWorkflow, SwarmType::PhasedFanOutWorkflow);
