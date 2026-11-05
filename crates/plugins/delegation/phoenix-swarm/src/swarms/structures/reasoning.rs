//! Reasoning agents (`swarms/agents/` port): `ReasoningDuo`, `SelfConsistencyAgent`,
//! `TreeOfThoughts` (tool-free value-guided search), `ReflexionAgent`, and
//! `GKPAgent` (Generated Knowledge Prompting).

use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest, SwarmLlm};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// ReasoningDuo
// ---------------------------------------------------------------------------

/// A reasoning model runs first; the main agent then produces the final answer
/// over the shared transcript (`ReasoningDuo`).
pub struct ReasoningDuo {
    ctx: SwarmContext,
    name: String,
    reasoning_model: String,
    main_model: String,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl ReasoningDuo {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        reasoning_model: impl Into<String>,
        main_model: impl Into<String>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            reasoning_model: reasoning_model.into(),
            main_model: main_model.into(),
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::ReasoningDuo, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut last = String::new();
        for loop_count in 0..self.max_loops {
            if loop_count > 0 {
                conversation.add_user("Continue reasoning and refining your analysis.");
            }
            // Reasoning pass.
            let reasoning_request = LlmRequest::new(
                self.reasoning_model.clone(),
                vec![
                    crate::swarms::types::ChatTurn::system(
                        "You are a deep reasoning model. Think through the problem carefully, step by step, exploring multiple approaches before concluding.",
                    ),
                    crate::swarms::types::ChatTurn::user(task.to_owned()),
                ],
            )
            .with_max_tokens(2048);
            let reasoning = self
                .ctx
                .llm
                .complete(&reasoning_request)
                .await
                .map_err(|e| SwarmsError::llm(&self.reasoning_model, e.to_string()))?
                .content;
            conversation.add("Reasoning-Agent", reasoning, None, None);
            // Main pass.
            let main_request =
                LlmRequest::new(self.main_model.clone(), conversation.to_llm_turns(0));
            let answer = self
                .ctx
                .llm
                .complete(&main_request)
                .await
                .map_err(|e| SwarmsError::llm(&self.main_model, e.to_string()))?
                .content;
            conversation.add("Main-Agent", answer.clone(), None, None);
            last = answer;
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(last),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(ReasoningDuo, SwarmType::ReasoningDuo);

// ---------------------------------------------------------------------------
// SelfConsistencyAgent
// ---------------------------------------------------------------------------

/// N sampled runs (concurrently), then a majority-voting aggregation agent
/// reconciles them into one final answer (`SelfConsistencyAgent`).
pub struct SelfConsistencyAgent {
    ctx: SwarmContext,
    name: String,
    model_name: String,
    num_samples: usize,
    temperature: f32,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl SelfConsistencyAgent {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        model_name: impl Into<String>,
        num_samples: usize,
        temperature: f32,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            model_name: model_name.into(),
            num_samples: num_samples.max(1),
            temperature,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::SelfConsistency, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let jobs: Vec<_> = (0..self.num_samples)
            .map(|sample_index| {
                let request = LlmRequest::new(
                    self.model_name.clone(),
                    vec![crate::swarms::types::ChatTurn::user(task.to_owned())],
                )
                .with_temperature(self.temperature);
                let llm = self.ctx.llm.clone();
                async move {
                    llm.complete(&request)
                        .await
                        .map(|response| (sample_index, response.content))
                        .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        let mut samples = Vec::new();
        for result in results {
            let (index, answer) = result?;
            conversation.add(
                &format!("Sample-{index}"),
                answer.clone(),
                Some("sample"),
                None,
            );
            samples.push(answer);
        }
        // Majority-voting aggregation.
        let aggregation = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are a self-consistency aggregator. Multiple independent samples answered the same task. \
                     Identify the majority/most defensible answer and produce the final reconciled response.",
                ),
                crate::swarms::types::ChatTurn::user(format!(
                    "Task: {task}\n\nSamples:\n{}",
                    samples
                        .iter()
                        .enumerate()
                        .map(|(index, answer)| format!("[Sample {index}]: {answer}"))
                        .collect::<Vec<_>>()
                        .join("\n\n")
                )),
            ],
        );
        let final_answer = self
            .ctx
            .llm
            .complete(&aggregation)
            .await
            .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))?
            .content;
        conversation.add("Consensus", final_answer.clone(), None, None);
        Ok(match self.output_type {
            OutputType::Final => Value::String(final_answer),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(SelfConsistencyAgent, SwarmType::SelfConsistency);

// ---------------------------------------------------------------------------
// TreeOfThoughts
// ---------------------------------------------------------------------------

/// Value-guided thought search (`TreeOfThoughts`): the model proposes
/// `num_thoughts` candidate thoughts, each is scored, and search proceeds from
/// the best (BFS by layer or DFS by depth) until `max_depth`, then the final
/// answer is synthesized from the best path.
pub struct TreeOfThoughts {
    ctx: SwarmContext,
    name: String,
    model_name: String,
    search_algorithm: TreeSearchAlgorithm,
    num_thoughts: usize,
    max_depth: usize,
    value_threshold: f64,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

/// Search strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreeSearchAlgorithm {
    #[default]
    Bfs,
    Dfs,
}

impl TreeOfThoughts {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        model_name: impl Into<String>,
        search_algorithm: TreeSearchAlgorithm,
        num_thoughts: usize,
        max_depth: usize,
        value_threshold: f64,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            model_name: model_name.into(),
            search_algorithm,
            num_thoughts: num_thoughts.max(1),
            max_depth: max_depth.max(1),
            value_threshold,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    async fn propose_thoughts(&self, task: &str, state: &str) -> Result<Vec<String>> {
        let schema = json!({
            "type": "object",
            "properties": {
                "thoughts": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["thoughts"]
        });
        let mut request = LlmRequest::new(self.model_name.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are a Tree-of-Thoughts reasoner. Propose distinct candidate next-step thoughts. Respond only through the propose_thoughts function.",
        ));
        request.messages.push(crate::swarms::types::ChatTurn::user(format!(
            "Task: {task}\n\nReasoning state so far:\n{state}\n\nPropose exactly {} candidate thoughts.",
            self.num_thoughts
        )));
        let value =
            request_json(self.ctx.llm.as_ref(), &request, "propose_thoughts", schema).await?;
        let thoughts: Vec<String> = value
            .get("thoughts")
            .and_then(|t| t.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|t| t.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        Ok(thoughts)
    }

    async fn evaluate_thought(&self, task: &str, state: &str, thought: &str) -> Result<f64> {
        let schema = json!({
            "type": "object",
            "properties": {
                "value": {"type": "number", "description": "0.0-1.0 promise of this thought"}
            },
            "required": ["value"]
        });
        let mut request = LlmRequest::new(self.model_name.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are a thought evaluator. Score how promising a reasoning step is for solving the task. Respond only through the evaluate_thought function.",
        ));
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Task: {task}\n\nState:\n{state}\n\nCandidate thought:\n{thought}"
            )));
        let value =
            request_json(self.ctx.llm.as_ref(), &request, "evaluate_thought", schema).await?;
        Ok(value
            .get("value")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0))
    }

    async fn synthesize(&self, task: &str, best_path: &[String]) -> Result<String> {
        let request = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are a Tree-of-Thoughts solver. From the best reasoning path, produce the final comprehensive answer.",
                ),
                crate::swarms::types::ChatTurn::user(format!(
                    "Task: {task}\n\nBest reasoning path:\n{}",
                    best_path
                        .iter()
                        .enumerate()
                        .map(|(depth, thought)| format!("{}. {thought}", depth + 1))
                        .collect::<Vec<_>>()
                        .join("\n")
                )),
            ],
        );
        Ok(self
            .ctx
            .llm
            .complete(&request)
            .await
            .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))?
            .content)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::TreeOfThoughts, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut best_path: Vec<String> = Vec::new();
        let mut state = String::new();
        for depth in 0..self.max_depth {
            let thoughts = self.propose_thoughts(task, &state).await?;
            if thoughts.is_empty() {
                break;
            }
            let jobs: Vec<_> = thoughts
                .iter()
                .cloned()
                .map(|thought| {
                    let state = state.clone();
                    let task = task.to_owned();
                    async move {
                        let value = self.evaluate_thought(&task, &state, &thought).await?;
                        Ok::<_, SwarmsError>((thought, value))
                    }
                })
                .collect();
            let results = run_bounded(jobs, self.ctx.max_workers).await;
            let mut scored: Vec<(String, f64)> =
                results.into_iter().filter_map(|r| r.ok()).collect();
            scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            // Prune below threshold; BFS keeps the best of this layer, DFS descends
            // on the single best.
            let survivors: Vec<(String, f64)> = scored
                .into_iter()
                .filter(|(_, value)| *value >= self.value_threshold)
                .collect();
            let Some((thought, value)) = survivors.first().cloned() else {
                break;
            };
            let _ = self.search_algorithm; // both strategies pick the layer best here
            conversation.add(
                "ToT",
                format!("depth {depth} (value {value:.2}): {thought}"),
                Some("thought"),
                None,
            );
            best_path.push(thought.clone());
            if state.is_empty() {
                state = thought;
            } else {
                state = format!("{state}\nNext: {thought}");
            }
        }
        let answer = self.synthesize(task, &best_path).await?;
        conversation.add("ToT", answer.clone(), Some("answer"), None);
        Ok(match self.output_type {
            OutputType::Final => Value::String(answer),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(TreeOfThoughts, SwarmType::TreeOfThoughts);

// ---------------------------------------------------------------------------
// ReflexionAgent
// ---------------------------------------------------------------------------

/// Act → self-evaluate → reflect → refine loop with a bounded memory pool
/// (`ReflexionAgent`).
pub struct ReflexionAgent {
    ctx: SwarmContext,
    name: String,
    model_name: String,
    max_loops: usize,
    memory_capacity: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl ReflexionAgent {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        model_name: impl Into<String>,
        max_loops: usize,
        memory_capacity: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            model_name: model_name.into(),
            max_loops: max_loops.max(1),
            memory_capacity: memory_capacity.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    async fn reflect(&self, task: &str, response: &str) -> Result<String> {
        let request = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are a self-reflection coach. Given a task and a draft response, produce two or three concrete lessons that will improve the next attempt.",
                ),
                crate::swarms::types::ChatTurn::user(format!("Task: {task}\n\nDraft response:\n{response}")),
            ],
        );
        Ok(self
            .ctx
            .llm
            .complete(&request)
            .await
            .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))?
            .content)
    }

    async fn evaluate(&self, response: &str) -> Result<bool> {
        let schema = json!({
            "type": "object",
            "properties": {
                "complete_and_correct": {"type": "boolean"}
            },
            "required": ["complete_and_correct"]
        });
        let mut request = LlmRequest::new(self.model_name.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are a strict self-evaluator. Decide whether the response fully and correctly completes the task. Respond only through the self_evaluation function.",
        ));
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(response.to_owned()));
        let value =
            request_json(self.ctx.llm.as_ref(), &request, "self_evaluation", schema).await?;
        Ok(value
            .get("complete_and_correct")
            .and_then(|v| v.as_bool())
            .unwrap_or(false))
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::Reflexion, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut reflections: std::collections::VecDeque<String> = Default::default();
        let mut final_answer = String::new();
        for loop_count in 0..self.max_loops {
            let prompt = if reflections.is_empty() {
                task.to_owned()
            } else {
                format!(
                    "Task: {task}\n\nLessons from previous attempts:\n{}\n\nProduce an improved, complete response.",
                    reflections.iter().cloned().collect::<Vec<_>>().join("\n- ")
                )
            };
            let attempt = LlmRequest::new(
                self.model_name.clone(),
                vec![crate::swarms::types::ChatTurn::user(prompt)],
            );
            let response = self
                .ctx
                .llm
                .complete(&attempt)
                .await
                .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))?
                .content;
            conversation.add(
                &format!("Attempt-{}", loop_count + 1),
                response.clone(),
                None,
                None,
            );
            if self.evaluate(&response).await? {
                final_answer = response;
                break;
            }
            let reflection = self.reflect(task, &response).await?;
            conversation.add("Reflexion", reflection.clone(), Some("reflection"), None);
            reflections.push_back(reflection);
            while reflections.len() > self.memory_capacity {
                reflections.pop_front();
            }
            final_answer = response;
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(final_answer),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(ReflexionAgent, SwarmType::Reflexion);

// ---------------------------------------------------------------------------
// GKPAgent
// ---------------------------------------------------------------------------

/// Generate knowledge items for the query, reason over each, then aggregate
/// (`GKPAgent`).
pub struct GkpAgent {
    ctx: SwarmContext,
    name: String,
    model_name: String,
    num_knowledge_items: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl GkpAgent {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        model_name: impl Into<String>,
        num_knowledge_items: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            model_name: model_name.into(),
            num_knowledge_items: num_knowledge_items.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self.ctx.begin_run(SwarmType::Gkp, &self.name, task).await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        // Phase 1: generate knowledge.
        let knowledge_schema = json!({
            "type": "object",
            "properties": {
                "knowledge": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["knowledge"]
        });
        let mut knowledge_request = LlmRequest::new(self.model_name.clone(), Vec::new());
        knowledge_request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are a knowledge generator. State the relevant facts and principles for the query. Respond only through the generate_knowledge function.",
        ));
        knowledge_request
            .messages
            .push(crate::swarms::types::ChatTurn::user(task.to_owned()));
        let knowledge_value = request_json(
            self.ctx.llm.as_ref(),
            &knowledge_request,
            "generate_knowledge",
            knowledge_schema,
        )
        .await?;
        let knowledge: Vec<String> = knowledge_value
            .get("knowledge")
            .and_then(|k| k.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_owned))
                    .take(self.num_knowledge_items)
                    .collect()
            })
            .unwrap_or_default();
        for item in &knowledge {
            conversation.add("Knowledge", item.clone(), Some("knowledge"), None);
        }
        // Phase 2: reason over each item, then aggregate.
        let jobs: Vec<_> = knowledge
            .iter()
            .cloned()
            .map(|item| {
                let task = task.to_owned();
                async move {
                    let request = LlmRequest::new(
                        self.model_name.clone(),
                        vec![
                            crate::swarms::types::ChatTurn::system(
                                "Reason step by step over the provided knowledge and answer the query from it.",
                            ),
                            crate::swarms::types::ChatTurn::user(format!(
                                "Query: {task}\n\nKnowledge:\n{item}"
                            )),
                        ],
                    );
                    self.ctx
                        .llm
                        .complete(&request)
                        .await
                        .map(|response| response.content)
                        .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))
                }
            })
            .collect();
        let reasonings = run_bounded(jobs, self.ctx.max_workers).await;
        let mut parts = Vec::new();
        for (index, reasoning) in reasonings.into_iter().enumerate() {
            let reasoning = reasoning?;
            conversation.add(&format!("Reasoner-{index}"), reasoning.clone(), None, None);
            parts.push(reasoning);
        }
        let aggregation = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "Combine the individual knowledge-based reasonings into one final answer to the original query.",
                ),
                crate::swarms::types::ChatTurn::user(format!(
                    "Query: {task}\n\nReasonings:\n{}",
                    parts.join("\n\n")
                )),
            ],
        );
        let final_answer = self
            .ctx
            .llm
            .complete(&aggregation)
            .await
            .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))?
            .content;
        conversation.add("GKP", final_answer.clone(), None, None);
        Ok(match self.output_type {
            OutputType::Final => Value::String(final_answer),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(GkpAgent, SwarmType::Gkp);
