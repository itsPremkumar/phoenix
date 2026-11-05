//! The autonomous agent (`swarms/structs/agent.py` port).
//!
//! [`SwarmAgent`] runs a task through a loop of LLM calls and tool executions:
//! task validation → optional RAG retrieval → optional planning → loop {
//! compression check → LLM call with fallback-model chain → tool execution with
//! retries → stopping-condition checks → dynamic temperature → interval } →
//! output formatting. Agents own their short-term [`Conversation`] and can join
//! shared swarms via [`SwarmAgent::run_shared`], where they read the shared
//! transcript as typed turns and contribute only their final answer.

use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest, LlmResponse, StreamCallback, SwarmLlm};
use crate::swarms::memory::{render_memory_context, SwarmsMemory};
use crate::swarms::store::{now_string, ConversationRecord, RunState, SwarmRunRecord, SwarmsStore};
use crate::swarms::tools::{DeferredCatalog, ToolRegistry};
use crate::swarms::types::{generate_id, OutputType, ToolCallRecord, TurnRole, UsageSnapshot};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Maximum consecutive `think` turns and per-subtask iterations in the autonomous loop.
const MAX_SUBTASK_LOOPS: usize = 20;

/// When the agent should stop looping (`stopping_condition` / `stopping_token`).
#[derive(Clone, Default)]
pub enum StoppingCondition {
    #[default]
    Never,
    /// Stop when the response contains this token (sent as a provider `stop` too).
    Token(String),
    /// Stop when any of these tokens appear.
    Any(Vec<String>),
    /// Custom predicate over the full response.
    Custom(Arc<dyn Fn(&str) -> bool + Send + Sync>),
}

impl std::fmt::Debug for StoppingCondition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Never => write!(f, "Never"),
            Self::Token(t) => write!(f, "Token({t})"),
            Self::Any(v) => write!(f, "Any({v:?})"),
            Self::Custom(_) => write!(f, "Custom"),
        }
    }
}

impl StoppingCondition {
    fn is_met(&self, response: &str) -> bool {
        match self {
            Self::Never => false,
            Self::Token(t) => response.contains(t.as_str()),
            Self::Any(v) => v.iter().any(|t| response.contains(t.as_str())),
            Self::Custom(f) => f(response),
        }
    }

    /// Provider `stop` sequences implied by this condition.
    fn stop_sequences(&self) -> Vec<String> {
        match self {
            Self::Token(t) => vec![t.clone()],
            _ => Vec::new(),
        }
    }
}

/// Registry of agents reachable through the `handoff_task` tool.
#[derive(Clone, Default)]
pub struct HandoffRegistry {
    agents: std::sync::Arc<parking_lot::RwLock<BTreeMap<String, Arc<SwarmAgent>>>>,
}

impl HandoffRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, agent: Arc<SwarmAgent>) {
        self.agents.write().insert(agent.name.clone(), agent);
    }

    pub fn get(&self, name: &str) -> Option<Arc<SwarmAgent>> {
        self.agents.read().get(name).cloned()
    }

    pub fn names(&self) -> Vec<String> {
        self.agents.read().keys().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.agents.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Prompt roster of handoff-able specialists (`get_handoffs_prompt`).
    pub fn roster_prompt(&self) -> String {
        let entries: Vec<String> = self
            .agents
            .read()
            .values()
            .map(|a| {
                format!(
                    "- {}: {}",
                    a.name,
                    if a.description.is_empty() {
                        "specialist agent".to_owned()
                    } else {
                        a.description.clone()
                    }
                )
            })
            .collect();
        format!(
            "You can delegate work to these specialists using the `handoff_task` tool:\n{}",
            entries.join("\n")
        )
    }
}

/// The `handoff_task` tool: delegate one or more tasks to named specialists.
pub struct HandoffTool {
    registry: HandoffRegistry,
}

impl HandoffTool {
    pub fn new(registry: HandoffRegistry) -> Self {
        Self { registry }
    }
}

#[async_trait]
impl crate::swarms::tools::SwarmTool for HandoffTool {
    fn name(&self) -> &str {
        "handoff_task"
    }

    fn description(&self) -> &str {
        "Delegate tasks to available specialist agents. Each handoff names an agent, \
         the task for it, and why it is the right specialist."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "properties": {
                "handoffs": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "agent_name": {"type": "string"},
                            "task": {"type": "string"},
                            "reasoning": {"type": "string"}
                        },
                        "required": ["agent_name", "task", "reasoning"]
                    }
                }
            },
            "required": ["handoffs"]
        })
    }

    async fn execute(&self, args: &Value) -> Result<String> {
        let handoffs = args
            .get("handoffs")
            .and_then(|h| h.as_array())
            .cloned()
            .unwrap_or_default();
        if handoffs.is_empty() {
            return Err(SwarmsError::invalid(
                "handoff_task requires at least one handoff",
            ));
        }
        let mut results = Vec::new();
        for handoff in handoffs {
            let agent_name = handoff
                .get("agent_name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let task = handoff
                .get("task")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let agent = self.registry.get(agent_name).ok_or_else(|| {
                SwarmsError::invalid(format!(
                    "handoff target '{agent_name}' is not registered (available: {:?})",
                    self.registry.names()
                ))
            })?;
            let output = agent.run(task).await?;
            results.push(format!("## {agent_name}\n{output}"));
        }
        Ok(results.join("\n\n"))
    }
}

/// The autonomous multi-loop agent.
pub struct SwarmAgent {
    pub id: String,
    pub name: String,
    pub description: String,
    pub role: String,
    pub model_name: String,
    pub fallback_models: Vec<String>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub max_tokens: Option<u32>,
    /// 0 = autonomous plan-execute-summarize loop (`max_loops="auto"`).
    pub max_loops: usize,
    pub output_type: OutputType,
    pub retry_attempts: u32,
    pub tool_retry_attempts: u32,
    pub loop_interval_ms: u64,
    pub rules: Option<String>,
    pub plan_enabled: bool,
    pub dynamic_temperature: bool,
    pub verbose: bool,
    pub autosave: bool,
    pub stopping: StoppingCondition,
    pub context_window_tokens: u64,
    /// Compress history when usage ratio crosses this (0 disables).
    pub compression_threshold: f64,
    pub memory_k: usize,
    pub tags: Vec<String>,

    pub(crate) llm: Arc<dyn SwarmLlm>,
    pub(crate) tools: Arc<ToolRegistry>,
    pub(crate) deferred: Option<Arc<DeferredCatalog>>,
    pub(crate) handoffs: parking_lot::RwLock<Option<HandoffRegistry>>,
    pub(crate) long_term_memory: Option<Arc<dyn SwarmsMemory>>,
    pub(crate) conversation: Arc<Conversation>,
    pub(crate) usage: parking_lot::Mutex<UsageSnapshot>,
    pub(crate) store: Option<Arc<dyn SwarmsStore>>,
    pub(crate) stream_callback: parking_lot::RwLock<Option<StreamCallback>>,
    pub(crate) calls: AtomicU64,
}

impl std::fmt::Debug for SwarmAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SwarmAgent")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("model_name", &self.model_name)
            .field("max_loops", &self.max_loops)
            .field("tools", &self.tools.names())
            .finish()
    }
}

impl SwarmAgent {
    /// Quick constructor with library defaults (max_loops = 1).
    pub fn new(name: impl Into<String>, llm: Arc<dyn SwarmLlm>) -> Self {
        Self::builder(name, llm).build()
    }

    pub fn builder(name: impl Into<String>, llm: Arc<dyn SwarmLlm>) -> SwarmAgentBuilder {
        SwarmAgentBuilder::new(name, llm)
    }

    // -- configuration -------------------------------------------------------

    pub fn update_system_prompt(&self, prompt: impl Into<String>) {
        self.conversation.clear();
        self.conversation.add_system(prompt);
        if let Some(rules) = &self.rules {
            self.conversation.add_user(rules);
        }
    }

    pub fn add_tool(&self, tool: Arc<dyn crate::swarms::tools::SwarmTool>) {
        self.tools.register(tool);
    }

    pub fn remove_tool(&self, name: &str) -> bool {
        self.tools.remove(name)
    }

    pub fn tool_names(&self) -> Vec<String> {
        self.tools.names()
    }

    pub fn set_handoffs(&self, registry: HandoffRegistry) {
        *self.handoffs.write() = Some(registry);
    }

    pub fn set_stream_callback(&self, callback: Option<StreamCallback>) {
        *self.stream_callback.write() = callback;
    }

    pub fn conversation(&self) -> Arc<Conversation> {
        self.conversation.clone()
    }

    /// Lifetime provider-reported usage.
    pub fn usage(&self) -> UsageSnapshot {
        *self.usage.lock()
    }

    pub fn total_llm_calls(&self) -> u64 {
        self.calls.load(Ordering::Relaxed)
    }

    /// Add a long-term memory row (`add_memory`).
    pub async fn add_memory(&self, text: &str) -> Result<()> {
        if let Some(memory) = &self.long_term_memory {
            memory.add(text, None).await?;
        }
        Ok(())
    }

    /// Wipe short-term memory (`reset` keeps configuration and usage).
    pub fn reset(&self) {
        self.conversation.clear();
        self.ensure_preamble();
    }

    /// Full config snapshot (`to_dict`).
    pub fn to_config(&self) -> Value {
        json!({
            "id": self.id,
            "agent_name": self.name,
            "description": self.description,
            "role": self.role,
            "model_name": self.model_name,
            "fallback_models": self.fallback_models,
            "temperature": self.temperature,
            "top_p": self.top_p,
            "max_tokens": self.max_tokens,
            "max_loops": self.max_loops,
            "output_type": self.output_type.as_str(),
            "retry_attempts": self.retry_attempts,
            "loop_interval_ms": self.loop_interval_ms,
            "rules": self.rules,
            "plan_enabled": self.plan_enabled,
            "dynamic_temperature": self.dynamic_temperature,
            "autosave": self.autosave,
            "tags": self.tags,
            "tools": self.tool_names(),
            "usage": serde_json::to_value(*self.usage.lock()).unwrap_or(Value::Null),
        })
    }

    // -- prompts -------------------------------------------------------------

    fn ensure_preamble(&self) {
        if self.conversation.is_empty() {
            if let Some(prompt) = &self.assembled_system_prompt_rendered() {
                self.conversation.add_system(prompt);
            }
            if let Some(rules) = &self.rules {
                self.conversation
                    .add(self.conversation.user_name(), rules, None, None);
            }
        }
    }

    /// Compose the effective system prompt: identity line + configured prompt
    /// (the first System row of the conversation) + loop guidance + handoff roster.
    fn assembled_system_prompt_rendered(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if !self.description.is_empty() {
            parts.push(format!("You are {}. {}", self.name, self.description));
        }
        if let Some(sp) = self
            .conversation
            .messages()
            .into_iter()
            .find(|m| m.role == "System")
            .map(|m| m.content)
        {
            parts.push(sp);
        }
        if self.max_loops != 0 && self.max_loops >= 2 {
            parts.push(
                "Think step by step. On your final loop, produce a complete, definitive answer."
                    .to_owned(),
            );
        }
        let handoffs = self.handoffs.read();
        if let Some(registry) = handoffs.as_ref() {
            if !registry.is_empty() {
                parts.push(registry.roster_prompt());
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\n\n"))
        }
    }

    // -- execution -----------------------------------------------------------

    /// Run the agent on a task using its own (persistent) conversation.
    pub async fn run(&self, task: &str) -> Result<String> {
        self.run_internal(task, None).await
    }

    /// Run inside a shared swarm conversation: seed from `shared` (typed turns),
    /// run the tool loop in a fresh local memory, and return only the final
    /// answer (the caller records it into `shared`).
    pub async fn run_shared(
        &self,
        shared: &Conversation,
        extra_task: Option<&str>,
        preamble: Option<&str>,
    ) -> Result<String> {
        let local = Arc::new(Conversation::new(
            None,
            self.assembled_system_prompt_rendered().as_deref(),
            None,
            self.conversation.user_name(),
            self.context_window_tokens,
        ));
        if let Some(rules) = &self.rules {
            local.add_system(rules.clone());
        }
        if let Some(pre) = preamble {
            local.add_system(pre);
        }
        let turns = shared.messages_for(&self.name, 0);
        self.loop_with_seed(&local, turns, extra_task.map(str::to_owned))
            .await
    }

    /// One-shot structured run: returns a JSON object validated against `schema`.
    pub async fn run_structured(
        &self,
        task: &str,
        schema_name: &str,
        schema: Value,
    ) -> Result<Value> {
        let mut request = LlmRequest::new(self.model_name.clone(), Vec::new());
        if let Some(prompt) = self.assembled_system_prompt_rendered() {
            request
                .messages
                .push(crate::swarms::types::ChatTurn::system(prompt));
        }
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(task.to_owned()));
        request.temperature = self.temperature;
        request.max_tokens = self.max_tokens;
        let value = request_json(self.llm.as_ref(), &request, schema_name, schema).await?;
        Ok(value)
    }

    async fn run_internal(
        &self,
        task: &str,
        seed_turns: Option<Vec<crate::swarms::types::ChatTurn>>,
    ) -> Result<String> {
        if task.trim().is_empty() && seed_turns.is_none() {
            return Err(SwarmsError::invalid("task cannot be empty"));
        }
        self.ensure_preamble();
        if let Some(memory) = &self.long_term_memory {
            if let Ok(hits) = memory.search(task, self.memory_k).await {
                if let Some(context) = render_memory_context(&hits) {
                    self.conversation.add_system(context);
                }
            }
        }
        let answer = self
            .loop_with_seed(
                &self.conversation,
                seed_turns.unwrap_or_default(),
                Some(task.to_owned()),
            )
            .await?;
        self.autosave_snapshot().await;
        Ok(answer)
    }

    /// The main loop. Seed turns (typed shared context) and the task are recorded
    /// into the conversation first; each iteration is one LLM call + tool handling.
    async fn loop_with_seed(
        &self,
        conversation: &Arc<Conversation>,
        seed_turns: Vec<crate::swarms::types::ChatTurn>,
        task: Option<String>,
    ) -> Result<String> {
        for turn in &seed_turns {
            let speaker = turn.name.clone().unwrap_or_else(|| self.name.clone());
            match turn.role {
                TurnRole::System => conversation.add_system(turn.content.clone()),
                TurnRole::User => conversation.add_user(turn.content.clone()),
                TurnRole::Assistant => {
                    conversation.record_assistant(&speaker, &turn.content, Vec::new());
                }
                TurnRole::Tool => conversation.add_tool_executor(turn.content.clone()),
            }
        }
        if let Some(task) = &task {
            conversation.add_user(task.clone());
        }
        if self.plan_enabled {
            if let Some(task) = &task {
                let plan = self.plan(task).await?;
                conversation.add(&self.name, format!("Plan:\n{plan}"), None, None);
            }
        }
        let mut last_answer = String::new();
        let mut temperature = self.temperature;
        if self.max_loops == 0 {
            last_answer = self.autonomous_loop(conversation, &mut temperature).await?;
        } else {
            for _loop_count in 0..self.max_loops {
                self.maybe_compress(conversation).await;
                if self.dynamic_temperature {
                    let t: f32 = rand::Rng::gen_range(&mut rand::thread_rng(), 0.0..1.0);
                    temperature = Some(t);
                }
                let request = self.build_request(conversation, temperature);
                let response = self.call_with_fallback(&request).await?;
                let check = self
                    .handle_response(conversation, response, &mut last_answer)
                    .await?;
                if check.stopping_met {
                    break;
                }
                if self.loop_interval_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(self.loop_interval_ms))
                        .await;
                }
            }
        }
        if last_answer.is_empty() {
            last_answer = conversation.last_agent_content().unwrap_or_default();
        }
        Ok(last_answer)
    }

    async fn plan(&self, task: &str) -> Result<String> {
        let request = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are an expert planner. Produce clear, actionable step-by-step plans.",
                ),
                crate::swarms::types::ChatTurn::user(format!(
                    "Create a comprehensive step-by-step plan to complete the following task:\n\n{task}"
                )),
            ],
        );
        let response = self.call_with_fallback(&request).await?;
        Ok(response.content)
    }

    fn build_request(&self, conversation: &Conversation, temperature: Option<f32>) -> LlmRequest {
        let mut request = LlmRequest::new(self.model_name.clone(), conversation.to_llm_turns(0));
        request.temperature = temperature;
        request.top_p = self.top_p;
        request.max_tokens = self.max_tokens;
        request.stop = self.stopping.stop_sequences();
        let mut schemas = self.tools.schemas();
        if let Some(deferred) = &self.deferred {
            schemas.extend(deferred.schemas());
        }
        let handoffs = self.handoffs.read();
        if let Some(registry) = handoffs.as_ref() {
            if !registry.is_empty() {
                schemas.push(crate::swarms::tools::SwarmTool::schema(&HandoffTool::new(
                    registry.clone(),
                )));
            }
        }
        if !schemas.is_empty() {
            request.tools = schemas;
            request.tool_choice = Some("auto".to_owned());
        }
        request
    }

    /// LLM call with the fallback-model chain and per-model retries.
    pub(crate) async fn call_with_fallback(&self, request: &LlmRequest) -> Result<LlmResponse> {
        let models: Vec<String> = std::iter::once(self.model_name.clone())
            .chain(self.fallback_models.iter().cloned())
            .collect();
        let mut last_err: Option<SwarmsError> = None;
        for model in &models {
            for attempt in 1..=self.retry_attempts.max(1) {
                let mut model_request = request.clone();
                model_request.model = model.clone();
                let callback = self.stream_callback.read().clone();
                self.calls.fetch_add(1, Ordering::Relaxed);
                let result = match callback {
                    Some(cb) => {
                        let cb2 = cb.clone();
                        self.llm
                            .stream(&model_request, Arc::new(move |chunk: &str| cb2(chunk)))
                            .await
                    }
                    None => self.llm.complete(&model_request).await,
                };
                match result {
                    Ok(response) => {
                        self.accumulate_usage(&response.usage);
                        return Ok(response);
                    }
                    Err(e) => {
                        tracing::debug!(agent = %self.name, model = %model, attempt, error = %e, "llm call failed");
                        last_err = Some(e);
                        if attempt < self.retry_attempts.max(1) {
                            tokio::time::sleep(std::time::Duration::from_millis(
                                200 * attempt as u64,
                            ))
                            .await;
                        }
                    }
                }
            }
        }
        Err(last_err
            .unwrap_or_else(|| SwarmsError::llm(self.model_name.clone(), "no models configured")))
    }

    fn accumulate_usage(&self, usage: &UsageSnapshot) {
        self.usage.lock().accumulate(usage);
    }

    /// Record the assistant turn, execute any tool calls, and evaluate stopping.
    /// Returns whether the stopping condition was met.
    async fn handle_response(
        &self,
        conversation: &Arc<Conversation>,
        response: LlmResponse,
        last_answer: &mut String,
    ) -> Result<StopCheck> {
        if response.tool_calls.is_empty() {
            conversation.record_assistant(&self.name, &response.content, Vec::new());
            if !response.content.trim().is_empty() {
                *last_answer = response.content.clone();
                if let Some(memory) = &self.long_term_memory {
                    let _ = memory.add(&response.content, None).await;
                }
            }
            if self.verbose {
                tracing::info!(agent = %self.name, "loop response: {}", truncate_for_log(&response.content));
            }
            return Ok(StopCheck {
                stopping_met: self.stopping.is_met(&response.content),
            });
        }
        let calls: Vec<ToolCallRecord> = response
            .tool_calls
            .iter()
            .map(|c| ToolCallRecord {
                id: c.id.clone(),
                name: c.name.clone(),
                arguments: c.arguments.clone(),
            })
            .collect();
        let recorded = conversation.record_assistant(&self.name, &response.content, calls.clone());
        let _ = recorded;
        let mut results: BTreeMap<String, String> = BTreeMap::new();
        for call in &calls {
            let outcome = if let Some(deferred) = &self.deferred {
                deferred
                    .execute(
                        &self.tools,
                        &call.name,
                        &call.arguments,
                        self.tool_retry_attempts,
                    )
                    .await
            } else {
                self.tools
                    .execute(&call.name, &call.arguments, self.tool_retry_attempts)
                    .await
            };
            match outcome {
                Ok(output) => {
                    results.insert(call.id.clone(), output);
                }
                Err(e) => {
                    results.insert(call.id.clone(), format!("Tool execution failed: {e}"));
                    conversation.add_tool_executor(format!(
                        "Tool '{}' failed after {} attempt(s): {}",
                        call.name, self.tool_retry_attempts, e
                    ));
                }
            }
        }
        conversation.attach_tool_results(results);
        Ok(StopCheck {
            stopping_met: false,
        })
    }

    async fn maybe_compress(&self, conversation: &Arc<Conversation>) {
        if self.compression_threshold <= 0.0 || self.context_window_tokens == 0 {
            return;
        }
        let ratio = conversation.estimated_tokens() as f64 / self.context_window_tokens as f64;
        if ratio < self.compression_threshold {
            return;
        }
        let request = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "Summarize the conversation so far, preserving all key facts, decisions, and open questions. Be concise but complete.",
                ),
                crate::swarms::types::ChatTurn::user(conversation.history_string()),
            ],
        );
        if let Ok(summary) = self.call_with_fallback(&request).await {
            conversation.compact(&format!("[Compressed Memory Summary] {}", summary.content));
        }
    }

    /// `max_loops = "auto"`: plan → execute subtasks (tool loop per subtask) → summary.
    async fn autonomous_loop(
        &self,
        conversation: &Arc<Conversation>,
        temperature: &mut Option<f32>,
    ) -> Result<String> {
        let task = conversation
            .messages()
            .iter()
            .rev()
            .find(|m| m.role == conversation.user_name())
            .map(|m| m.content.clone())
            .unwrap_or_default();
        // Phase 1: plan.
        let plan_schema = json!({
            "type": "object",
            "properties": {
                "plan": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "step_id": {"type": "integer"},
                            "description": {"type": "string"},
                            "priority": {"type": "integer"}
                        },
                        "required": ["step_id", "description"]
                    }
                }
            },
            "required": ["plan"]
        });
        let mut request = self.build_request(conversation, *temperature);
        request.messages.push(crate::swarms::types::ChatTurn::user(format!(
            "Create a comprehensive step-by-step plan to complete the following task:\n\n{task}\n\nCall the create_plan function."
        )));
        let plan = match request_json(self.llm.as_ref(), &request, "create_plan", plan_schema).await
        {
            Ok(value) => value,
            Err(_) => {
                // Unstructured fallback: a plain planning turn.
                let response = self.call_with_fallback(&request).await?;
                conversation.record_assistant(&self.name, &response.content, Vec::new());
                return Ok(response.content);
            }
        };
        let steps = plan
            .get("plan")
            .and_then(|p| p.as_array())
            .cloned()
            .unwrap_or_default();
        conversation.add(
            &self.name,
            format!(
                "Plan:\n{}",
                serde_json::to_string_pretty(&plan).unwrap_or_default()
            ),
            None,
            None,
        );
        // Phase 2: execute subtasks.
        let mut outcomes: Vec<String> = Vec::new();
        for step in &steps {
            let description = step
                .get("description")
                .and_then(|d| d.as_str())
                .unwrap_or_default()
                .to_owned();
            if description.is_empty() {
                continue;
            }
            for _ in 0..MAX_SUBTASK_LOOPS {
                self.maybe_compress(conversation).await;
                let mut sub_request = self.build_request(conversation, *temperature);
                sub_request.messages.push(crate::swarms::types::ChatTurn::user(format!(
                    "Execute the next subtask now. Subtask: {description}\nWhen the subtask is complete, respond with the result as your final answer (no tool calls)."
                )));
                let response = self.call_with_fallback(&sub_request).await?;
                if response.tool_calls.is_empty() {
                    conversation.record_assistant(&self.name, &response.content, Vec::new());
                    outcomes.push(format!("- {}: {}", description, response.content));
                    break;
                }
                self.handle_response(conversation, response, &mut String::new())
                    .await?;
            }
        }
        // Phase 3: summary.
        let mut summary_request = self.build_request(conversation, *temperature);
        summary_request.messages.push(crate::swarms::types::ChatTurn::user(format!(
            "All subtasks are complete. Subtask outcomes:\n{}\n\nProduce the final comprehensive answer to the original task.",
            outcomes.join("\n")
        )));
        let summary = self.call_with_fallback(&summary_request).await?;
        conversation.record_assistant(&self.name, &summary.content, Vec::new());
        Ok(summary.content)
    }

    async fn autosave_snapshot(&self) {
        if !self.autosave {
            return;
        }
        if let Some(store) = &self.store {
            let record = ConversationRecord {
                conversation_id: self.conversation.id().to_owned(),
                name: self.conversation.name().to_owned(),
                swarm_type: None,
                run_id: None,
                messages: match self.conversation.to_value() {
                    serde_json::Value::Array(items) => items,
                    _ => Vec::new(),
                },
                created_at: now_string(),
                updated_at: now_string(),
            };
            if let Err(e) = store.put_conversation(&record).await {
                tracing::debug!(agent = %self.name, error = %e, "autosave failed");
            }
        }
    }

    /// Execute a raw LLM request through this agent's fallback-model chain
    /// (used by structures like GroupChat for bid collection).
    pub async fn conversation_request(&self, request: &LlmRequest) -> Result<LlmResponse> {
        self.call_with_fallback(request).await
    }

    /// OpenAI tool schemas this agent exposes (used by structures building rosters).
    pub fn tool_schemas(&self) -> Vec<Value> {
        self.tools.schemas()
    }

    /// LLM request construction exposed for structures that run agents manually.
    pub fn request_for(&self, conversation: &Conversation, task: &str) -> LlmRequest {
        let mut request = self.build_request(conversation, self.temperature);
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(task.to_owned()));
        request
    }

    /// Execute a tool call on this agent's registry (used by structures).
    pub async fn execute_tool(&self, name: &str, args: &Value) -> Result<String> {
        self.tools
            .execute(name, args, self.tool_retry_attempts)
            .await
    }
}

struct StopCheck {
    stopping_met: bool,
}

fn truncate_for_log(text: &str) -> String {
    let chars: Vec<char> = text.chars().take(400).collect();
    let mut s: String = chars.into_iter().collect();
    if text.chars().count() > 400 {
        s.push('…');
    }
    s
}

// ---------------------------------------------------------------------------
// Builder
// ---------------------------------------------------------------------------

/// Builder for [`SwarmAgent`] — one fluent method per swarms constructor param group.
pub struct SwarmAgentBuilder {
    name: String,
    description: String,
    role: String,
    system_prompt: Option<String>,
    model_name: String,
    fallback_models: Vec<String>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    max_tokens: Option<u32>,
    max_loops: usize,
    output_type: OutputType,
    retry_attempts: u32,
    tool_retry_attempts: u32,
    loop_interval_ms: u64,
    rules: Option<String>,
    plan_enabled: bool,
    dynamic_temperature: bool,
    verbose: bool,
    autosave: bool,
    stopping: StoppingCondition,
    context_window_tokens: u64,
    compression_threshold: f64,
    memory_k: usize,
    tags: Vec<String>,
    llm: Arc<dyn SwarmLlm>,
    tools: Arc<ToolRegistry>,
    deferred: Option<Arc<DeferredCatalog>>,
    long_term_memory: Option<Arc<dyn SwarmsMemory>>,
    store: Option<Arc<dyn SwarmsStore>>,
    stream_callback: Option<StreamCallback>,
    conversation_name: Option<String>,
    context_seed: Vec<crate::swarms::types::ChatTurn>,
}

impl SwarmAgentBuilder {
    pub fn new(name: impl Into<String>, llm: Arc<dyn SwarmLlm>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            role: "worker".to_owned(),
            system_prompt: None,
            model_name: "gpt-5.4".to_owned(),
            fallback_models: Vec::new(),
            temperature: None,
            top_p: None,
            max_tokens: None,
            max_loops: 1,
            output_type: OutputType::StrAllExceptFirst,
            retry_attempts: 3,
            tool_retry_attempts: 3,
            loop_interval_ms: 0,
            rules: None,
            plan_enabled: false,
            dynamic_temperature: false,
            verbose: false,
            autosave: false,
            stopping: StoppingCondition::Never,
            context_window_tokens: 8192,
            compression_threshold: 0.9,
            memory_k: 5,
            tags: Vec::new(),
            llm,
            tools: Arc::new(ToolRegistry::new()),
            deferred: None,
            long_term_memory: None,
            store: None,
            stream_callback: None,
            conversation_name: None,
            context_seed: Vec::new(),
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.role = role.into();
        self
    }

    pub fn system_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.system_prompt = Some(prompt.into());
        self
    }

    pub fn model_name(mut self, model: impl Into<String>) -> Self {
        self.model_name = model.into();
        self
    }

    pub fn fallback_models(mut self, models: Vec<String>) -> Self {
        self.fallback_models = models;
        self
    }

    pub fn temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    pub fn top_p(mut self, top_p: f32) -> Self {
        self.top_p = Some(top_p);
        self
    }

    pub fn max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    /// `0` enables the autonomous plan-execute-summarize loop (`max_loops="auto"`).
    pub fn max_loops(mut self, max_loops: usize) -> Self {
        self.max_loops = max_loops;
        self
    }

    pub fn output_type(mut self, output_type: OutputType) -> Self {
        self.output_type = output_type;
        self
    }

    pub fn retry_attempts(mut self, attempts: u32) -> Self {
        self.retry_attempts = attempts;
        self
    }

    pub fn tool_retry_attempts(mut self, attempts: u32) -> Self {
        self.tool_retry_attempts = attempts;
        self
    }

    pub fn loop_interval_ms(mut self, ms: u64) -> Self {
        self.loop_interval_ms = ms;
        self
    }

    pub fn rules(mut self, rules: impl Into<String>) -> Self {
        self.rules = Some(rules.into());
        self
    }

    pub fn plan_enabled(mut self, enabled: bool) -> Self {
        self.plan_enabled = enabled;
        self
    }

    pub fn dynamic_temperature(mut self, enabled: bool) -> Self {
        self.dynamic_temperature = enabled;
        self
    }

    pub fn verbose(mut self, verbose: bool) -> Self {
        self.verbose = verbose;
        self
    }

    pub fn autosave(mut self, autosave: bool) -> Self {
        self.autosave = autosave;
        self
    }

    pub fn stopping_condition(mut self, condition: StoppingCondition) -> Self {
        self.stopping = condition;
        self
    }

    pub fn stopping_token(mut self, token: impl Into<String>) -> Self {
        self.stopping = StoppingCondition::Token(token.into());
        self
    }

    pub fn context_window_tokens(mut self, tokens: u64) -> Self {
        self.context_window_tokens = tokens;
        self
    }

    pub fn compression_threshold(mut self, threshold: f64) -> Self {
        self.compression_threshold = threshold;
        self
    }

    pub fn memory_k(mut self, k: usize) -> Self {
        self.memory_k = k;
        self
    }

    pub fn tags(mut self, tags: Vec<String>) -> Self {
        self.tags = tags;
        self
    }

    pub fn tools(mut self, tools: Arc<ToolRegistry>) -> Self {
        self.tools = tools;
        self
    }

    pub fn register_tool(self, tool: Arc<dyn crate::swarms::tools::SwarmTool>) -> Self {
        self.tools.register(tool);
        self
    }

    pub fn deferred_tools(mut self, catalog: Arc<DeferredCatalog>) -> Self {
        self.deferred = Some(catalog);
        self
    }

    pub fn long_term_memory(mut self, memory: Arc<dyn SwarmsMemory>) -> Self {
        self.long_term_memory = Some(memory);
        self
    }

    pub fn store(mut self, store: Arc<dyn SwarmsStore>) -> Self {
        self.store = Some(store);
        self
    }

    pub fn stream_callback(mut self, callback: StreamCallback) -> Self {
        self.stream_callback = Some(callback);
        self
    }

    pub fn conversation_name(mut self, name: impl Into<String>) -> Self {
        self.conversation_name = Some(name.into());
        self
    }

    /// Prior chat turns seeded into short memory (`messages` param).
    pub fn context_seed(mut self, messages: Vec<crate::swarms::types::ChatTurn>) -> Self {
        self.context_seed = messages;
        self
    }

    pub fn build(self) -> SwarmAgent {
        let id = generate_id("agent");
        let conversation = Arc::new(Conversation::new(
            self.conversation_name.as_deref(),
            self.system_prompt.as_deref(),
            None,
            "Human",
            self.context_window_tokens,
        ));
        for turn in &self.context_seed {
            let role = match turn.role {
                TurnRole::System => "System",
                TurnRole::User => "Human",
                TurnRole::Assistant => self.name.as_str(),
                TurnRole::Tool => "Tool Executor",
            };
            conversation.add(role, turn.content.clone(), None, None);
        }
        SwarmAgent {
            id,
            name: self.name,
            description: self.description,
            role: self.role,
            model_name: self.model_name,
            fallback_models: self.fallback_models,
            temperature: self.temperature,
            top_p: self.top_p,
            max_tokens: self.max_tokens,
            max_loops: self.max_loops,
            output_type: self.output_type,
            retry_attempts: self.retry_attempts,
            tool_retry_attempts: self.tool_retry_attempts,
            loop_interval_ms: self.loop_interval_ms,
            rules: self.rules,
            plan_enabled: self.plan_enabled,
            dynamic_temperature: self.dynamic_temperature,
            verbose: self.verbose,
            autosave: self.autosave,
            stopping: self.stopping,
            context_window_tokens: self.context_window_tokens,
            compression_threshold: self.compression_threshold,
            memory_k: self.memory_k,
            tags: self.tags,
            llm: self.llm,
            tools: self.tools,
            deferred: self.deferred,
            handoffs: parking_lot::RwLock::new(None),
            long_term_memory: self.long_term_memory,
            conversation,
            usage: parking_lot::Mutex::new(UsageSnapshot::default()),
            store: self.store,
            stream_callback: parking_lot::RwLock::new(self.stream_callback),
            calls: AtomicU64::new(0),
        }
    }
}

/// Run many agents concurrently on the same task (`run_agents_concurrently`);
/// returns results in input order with per-slot errors captured.
pub async fn run_agents_concurrently(
    agents: &[Arc<SwarmAgent>],
    task: &str,
    max_workers: usize,
) -> Vec<std::result::Result<String, SwarmsError>> {
    use futures_util::stream;
    use futures_util::StreamExt;
    stream::iter(agents.iter().cloned())
        .map(|agent| {
            let task = task.to_owned();
            async move { agent.run(&task).await }
        })
        .buffer_unordered(max_workers.max(1))
        .collect::<Vec<_>>()
        .await
}

/// Persist a swarm run record (used by structures to track runs durably).
pub async fn persist_run_start(
    store: &Arc<dyn SwarmsStore>,
    swarm_type: &str,
    swarm_name: &str,
    task: &str,
) -> Result<String> {
    let run_id = generate_id("run");
    store
        .put_run(&SwarmRunRecord {
            run_id: run_id.clone(),
            swarm_type: swarm_type.to_owned(),
            swarm_name: swarm_name.to_owned(),
            task: task.to_owned(),
            state: RunState::Running,
            output: None,
            error: None,
            usage: Value::Null,
            created_at: now_string(),
            updated_at: now_string(),
            finished_at: None,
        })
        .await?;
    Ok(run_id)
}

/// Close a persisted run record.
pub async fn persist_run_finish(
    store: &Arc<dyn SwarmsStore>,
    run_id: &str,
    result: std::result::Result<&str, &SwarmsError>,
) {
    let (state, output, error) = match result {
        Ok(output) => (RunState::Completed, Some(output), None),
        Err(e) => (RunState::Failed, None, Some(e.to_string())),
    };
    let error_ref = error.as_deref();
    let _ = store
        .update_run(run_id, state, output, error_ref, None)
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;

    #[tokio::test]
    async fn single_loop_run_returns_answer() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec!["the answer"]));
        let agent = SwarmAgent::builder("worker", llm)
            .description("a test agent")
            .build();
        let answer = agent.run("hello").await.unwrap();
        assert_eq!(answer, "the answer");
        // System preamble + user task + assistant answer.
        assert_eq!(agent.conversation().len(), 3);
        assert_eq!(agent.total_llm_calls(), 1);
    }

    #[tokio::test]
    async fn fallback_chain_used_on_llm_failure() {
        #[derive(Debug)]
        struct ModelAwareLlm {
            ok_model: String,
        }
        #[async_trait]
        impl crate::swarms::llm::SwarmLlm for ModelAwareLlm {
            async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse> {
                if request.model == self.ok_model {
                    Ok(LlmResponse::text("fallback answer"))
                } else {
                    Err(SwarmsError::llm(&request.model, "simulated outage"))
                }
            }
        }
        let agent = SwarmAgent::builder(
            "worker",
            Arc::new(ModelAwareLlm {
                ok_model: "backup-model".into(),
            }),
        )
        .model_name("primary-model")
        .fallback_models(vec!["backup-model".to_owned()])
        .retry_attempts(1)
        .build();
        let answer = agent.run("hello").await.unwrap();
        assert_eq!(answer, "fallback answer");
    }

    #[tokio::test]
    async fn stopping_token_breaks_loop() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec!["done<DONE>", "second loop"]));
        let agent = SwarmAgent::builder("worker", llm)
            .max_loops(2)
            .stopping_token("<DONE>")
            .build();
        let answer = agent.run("hello").await.unwrap();
        assert_eq!(answer, "done<DONE>");
        assert_eq!(agent.total_llm_calls(), 1);
    }

    #[tokio::test]
    async fn tool_calls_execute_then_answer() {
        use crate::swarms::tools::ToolRegistry;
        let llm = Arc::new(ScriptedLlm::new(vec![
            LlmResponse {
                content: String::new(),
                tool_calls: vec![crate::swarms::llm::LlmToolCall {
                    id: "call_1".into(),
                    name: "lookup".into(),
                    arguments: json!({"q": "phoenix"}),
                }],
                usage: UsageSnapshot::default(),
                finish_reason: "tool_calls".into(),
                model: "test".into(),
            },
            LlmResponse::text("found it: 42"),
        ]));
        let tools = Arc::new(ToolRegistry::new());
        tools.register_fn(
            "lookup",
            "looks things up",
            json!({"properties": {"q": {"type": "string"}}, "required": ["q"]}),
            |args| {
                let q = args.get("q").and_then(|v| v.as_str()).unwrap_or("");
                Ok(format!("result for {q}"))
            },
        );
        let agent = SwarmAgent::builder("worker", llm)
            .tools(tools)
            .max_loops(3)
            .build();
        let answer = agent.run("use the tool").await.unwrap();
        assert_eq!(answer, "found it: 42");
    }

    #[tokio::test]
    async fn shared_run_extracts_final_answer() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec!["beta's verdict"]));
        let agent = Arc::new(SwarmAgent::builder("beta", llm).build());
        let shared = Conversation::new(Some("t"), None, None, "User", 8192);
        shared.add_user("evaluate this");
        shared.add("alpha", "alpha's findings", None, None);
        let answer = agent.run_shared(&shared, None, None).await.unwrap();
        assert_eq!(answer, "beta's verdict");
    }
}
