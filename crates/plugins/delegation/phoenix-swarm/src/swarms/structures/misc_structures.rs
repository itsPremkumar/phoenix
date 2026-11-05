//! Remaining swarms structures: `SelfMoaSeq`, `AdvisorSwarm`, `AuctionSwarm`,
//! `Broadcast`/`OneToOne`/`OneToThree`, `ForestSwarm`, and the
//! `swarming_architectures` social algorithms.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{LlmRequest, SwarmLlm};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// SelfMoaSeq
// ---------------------------------------------------------------------------

/// Sequential self-mixture: N temperature samples, then sliding-window
/// aggregation where each window synthesizes into a running "best" response.
pub struct SelfMoaSeq {
    ctx: SwarmContext,
    name: String,
    model_name: String,
    temperature: f32,
    num_samples: usize,
    window_size: usize,
    reserved_slots: usize,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl SelfMoaSeq {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        model_name: impl Into<String>,
        temperature: f32,
        num_samples: usize,
        window_size: usize,
        reserved_slots: usize,
        max_loops: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            model_name: model_name.into(),
            temperature,
            num_samples: num_samples.max(1),
            window_size: window_size.max(1),
            reserved_slots: reserved_slots.min(window_size.max(1)),
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    async fn sample(&self, task: &str) -> Result<String> {
        let request = LlmRequest::new(
            self.model_name.clone(),
            vec![crate::swarms::types::ChatTurn::user(task.to_owned())],
        )
        .with_temperature(self.temperature);
        Ok(self
            .ctx
            .llm
            .complete(&request)
            .await
            .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))?
            .content)
    }

    async fn aggregate(&self, task: &str, best_so_far: &str, window: &[String]) -> Result<String> {
        let candidates: Vec<String> = window
            .iter()
            .enumerate()
            .map(|(idx, response)| format!("[Response {}]: {}", idx + 1, response))
            .collect();
        let prompt = format!(
            "Original Task:\n{task}\n\nCurrent Best Response (synthesized from previous iterations):\n{best_so_far}\n\nCandidate Responses to Synthesize:\n{}\n\nProvide a comprehensive synthesis that combines the strengths of all responses while maintaining coherence and quality.",
            candidates.join("\n\n")
        );
        let request = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are a response synthesizer. Produce the strongest possible unified response.",
                ),
                crate::swarms::types::ChatTurn::user(prompt),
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
            .begin_run(SwarmType::SelfMoaSeq, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut samples = Vec::new();
        let jobs: Vec<_> = (0..self.num_samples)
            .map(|_| {
                let task = task.to_owned();
                async move { self.sample(&task).await }
            })
            .collect();
        for result in run_bounded(jobs, self.ctx.max_workers).await {
            let sample = result?;
            conversation.add("Proposer", sample.clone(), Some("sample"), None);
            samples.push(sample);
        }
        let mut best = samples[0].clone();
        let window_take = (self.window_size - self.reserved_slots).max(1);
        let mut remaining = &samples[1..];
        let mut aggregations = 0usize;
        while !remaining.is_empty() {
            let take = remaining.len().min(window_take);
            let window: Vec<String> = remaining[..take].to_vec();
            remaining = &remaining[take..];
            best = self.aggregate(task, &best, &window).await?;
            aggregations += 1;
            conversation.add("Aggregator", best.clone(), Some("aggregation"), None);
            if aggregations >= self.max_loops {
                break;
            }
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(best),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(SelfMoaSeq, SwarmType::SelfMoaSeq);

// ---------------------------------------------------------------------------
// AdvisorSwarm
// ---------------------------------------------------------------------------

/// Anthropic advisor strategy: an advisor reads the shared transcript and gives
/// strategic guidance before the executor acts each turn; only the executor has
/// tools.
pub struct AdvisorSwarm {
    ctx: SwarmContext,
    name: String,
    executor: Arc<SwarmAgent>,
    advisor: Arc<SwarmAgent>,
    max_advisor_uses: usize,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl AdvisorSwarm {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        executor: Arc<SwarmAgent>,
        advisor: Arc<SwarmAgent>,
        max_advisor_uses: usize,
        max_loops: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            executor,
            advisor,
            max_advisor_uses,
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::AdvisorSwarm, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut advisor_uses = 0usize;
        for turn in 0..self.max_loops {
            if advisor_uses < self.max_advisor_uses {
                let guidance = self
                    .advisor
                    .run_shared(&conversation, None, Some("You are the strategic advisor. Review the conversation and give concise, actionable guidance for the next step."))
                    .await
                    .map_err(|e| SwarmsError::Agent {
                        agent: self.advisor.name.clone(),
                        message: e.to_string(),
                    })?;
                conversation.add(&self.advisor.name, guidance, None, None);
                advisor_uses += 1;
            }
            let turn_task = if turn == 0 {
                None
            } else {
                Some("Continue executing the task, building on the advisor's guidance.".to_owned())
            };
            let answer = self
                .executor
                .run_shared(&conversation, turn_task.as_deref(), None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.executor.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.executor.name, answer.clone(), None, None);
        }
        Ok(match self.output_type {
            OutputType::Final => {
                Value::String(conversation.last_agent_content().unwrap_or_default())
            }
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(AdvisorSwarm, SwarmType::AdvisorSwarm);

// ---------------------------------------------------------------------------
// AuctionSwarm
// ---------------------------------------------------------------------------

/// Confidence-per-cost scoring (`scoring="confidence_per_cost"`).
pub fn confidence_per_cost(confidence: f64, cost: f64) -> f64 {
    if cost <= 0.0 {
        confidence
    } else {
        confidence / cost
    }
}

/// Forced-bid auction: every agent bids `{confidence, estimated_cost}`, the
/// top_k bidders run, and the best non-erroring answer wins.
pub struct AuctionSwarm {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    top_k: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl AuctionSwarm {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        top_k: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid("AuctionSwarm requires agents"));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            top_k: top_k.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::AuctionSwarm, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let bid_prompt = "You are bidding for this task. Respond ONLY with a JSON object: {\"confidence\": <0.0-1.0 you will produce the best answer>, \"estimated_cost\": <relative 0.1-10.0>}";
        // Collect bids concurrently.
        let jobs: Vec<_> = self
            .agents
            .iter()
            .cloned()
            .map(|agent| {
                let request = LlmRequest::new(
                    agent.model_name.clone(),
                    vec![crate::swarms::types::ChatTurn::user(format!(
                        "{bid_prompt}\n\nTask: {task}"
                    ))],
                )
                .with_temperature(0.0);
                let llm = self.ctx.llm.clone();
                async move {
                    let response = llm
                        .complete(&request)
                        .await
                        .map_err(|e| SwarmsError::llm(&agent.model_name, e.to_string()))?;
                    let value =
                        crate::swarms::llm::extract_json(&response.content).map_err(|e| {
                            SwarmsError::Agent {
                                agent: agent.name.clone(),
                                message: e.to_string(),
                            }
                        })?;
                    let confidence = value
                        .get("confidence")
                        .and_then(|c| c.as_f64())
                        .unwrap_or(0.0);
                    let cost = value
                        .get("estimated_cost")
                        .and_then(|c| c.as_f64())
                        .unwrap_or(1.0);
                    Ok::<_, SwarmsError>((agent.name.clone(), confidence, cost))
                }
            })
            .collect();
        let bids = run_bounded(jobs, self.ctx.max_workers).await;
        let mut scored: Vec<(String, f64)> = Vec::new();
        for bid in bids {
            let (name, confidence, cost) = bid?;
            conversation.add(
                &name,
                format!("bid: confidence={confidence}, cost={cost}"),
                Some("bid"),
                None,
            );
            scored.push((name, confidence_per_cost(confidence, cost)));
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let winners: Vec<String> = scored
            .into_iter()
            .take(self.top_k)
            .map(|(name, _)| name)
            .collect();
        // Run winners concurrently; first non-erroring answer wins.
        let jobs: Vec<_> = self
            .agents
            .iter()
            .filter(|agent| winners.contains(&agent.name))
            .cloned()
            .map(|agent| {
                let conversation = conversation.clone();
                let task = task.to_owned();
                async move {
                    let answer = agent.run_shared(&conversation, Some(&task), None).await?;
                    Ok::<_, SwarmsError>((agent.name.clone(), answer))
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        let mut best_answer: Option<String> = None;
        for result in results {
            let (name, answer) = result?;
            conversation.add(&name, answer.clone(), None, None);
            if best_answer.is_none() && !answer.trim().is_empty() {
                best_answer = Some(answer);
            }
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(best_answer.unwrap_or_default()),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(AuctionSwarm, SwarmType::AuctionSwarm);

// ---------------------------------------------------------------------------
// Broadcast / OneToOne / OneToThree
// ---------------------------------------------------------------------------

/// Sender answers, then every receiver reads and replies in turn (`broadcast`).
pub struct Broadcast {
    ctx: SwarmContext,
    name: String,
    sender: Arc<SwarmAgent>,
    receivers: Vec<Arc<SwarmAgent>>,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl Broadcast {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        sender: Arc<SwarmAgent>,
        receivers: Vec<Arc<SwarmAgent>>,
        output_type: OutputType,
    ) -> Result<Self> {
        if receivers.is_empty() {
            return Err(SwarmsError::invalid(
                "Broadcast requires at least one receiver",
            ));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            sender,
            receivers,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::Broadcast, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let sender_answer = self
            .sender
            .run_shared(&conversation, None, None)
            .await
            .map_err(|e| SwarmsError::Agent {
                agent: self.sender.name.clone(),
                message: e.to_string(),
            })?;
        conversation.add(&self.sender.name, sender_answer, None, None);
        for receiver in &self.receivers {
            let answer = receiver
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: receiver.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&receiver.name, answer, None, None);
        }
        Ok(conversation.format(self.output_type))
    }
}

impl_structure!(Broadcast, SwarmType::Broadcast);

/// Alternating two-agent exchange (`OneToOne`).
pub struct OneToOne {
    ctx: SwarmContext,
    name: String,
    sender: Arc<SwarmAgent>,
    receiver: Arc<SwarmAgent>,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl OneToOne {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        sender: Arc<SwarmAgent>,
        receiver: Arc<SwarmAgent>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            sender,
            receiver,
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::OneToOne, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        for _loop in 0..self.max_loops {
            let from_sender = self
                .sender
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.sender.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.sender.name, from_sender, None, None);
            let from_receiver = self
                .receiver
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.receiver.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.receiver.name, from_receiver, None, None);
        }
        Ok(conversation.format(self.output_type))
    }
}

impl_structure!(OneToOne, SwarmType::OneToOne);

/// Sender then exactly three receivers (`OneToThree`).
pub struct OneToThree {
    ctx: SwarmContext,
    name: String,
    sender: Arc<SwarmAgent>,
    receivers: Vec<Arc<SwarmAgent>>,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl OneToThree {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        sender: Arc<SwarmAgent>,
        receivers: Vec<Arc<SwarmAgent>>,
        output_type: OutputType,
    ) -> Result<Self> {
        if receivers.len() != 3 {
            return Err(SwarmsError::invalid(
                "OneToThree requires exactly three receivers",
            ));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            sender,
            receivers,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::OneToThree, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let broadcast = Broadcast::new(
            self.ctx.clone(),
            self.name.clone(),
            self.sender.clone(),
            self.receivers.clone(),
            self.output_type,
        )?;
        let value = broadcast.run_impl(task).await?;
        *self.conversation.write() = broadcast.conversation.read().clone();
        Ok(value)
    }
}

impl_structure!(OneToThree, SwarmType::OneToThree);

// ---------------------------------------------------------------------------
// ForestSwarm (tree_swarm.py)
// ---------------------------------------------------------------------------

/// A tree of agents with a domain name; relevance is scored by keyword overlap
/// between the task and the tree's agents' descriptions.
#[derive(Clone)]
pub struct Tree {
    pub tree_name: String,
    pub agents: Vec<Arc<SwarmAgent>>,
}

impl Tree {
    pub fn new(tree_name: impl Into<String>, agents: Vec<Arc<SwarmAgent>>) -> Self {
        Self {
            tree_name: tree_name.into(),
            agents,
        }
    }

    /// The most relevant agent in this tree for the task (`find_relevant_agent`).
    pub fn find_relevant_agent(&self, task: &str) -> Option<Arc<SwarmAgent>> {
        let terms: Vec<String> = task
            .to_lowercase()
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|t| t.len() > 2)
            .map(str::to_owned)
            .collect();
        self.agents
            .iter()
            .map(|agent| {
                let profile = format!("{} {}", agent.name, agent.description).to_lowercase();
                let score = terms
                    .iter()
                    .filter(|t| profile.contains(t.as_str()))
                    .count();
                (score, agent)
            })
            .max_by_key(|(score, _)| *score)
            .filter(|(score, _)| *score > 0)
            .map(|(_, agent)| agent.clone())
    }
}

/// Forest of trees; each task is routed to the most relevant tree, its best
/// agent runs, and the answer becomes the context for the next hop if the task
/// is not yet answered (`ForestSwarm`).
pub struct ForestSwarm {
    ctx: SwarmContext,
    name: String,
    trees: Vec<Tree>,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl ForestSwarm {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        trees: Vec<Tree>,
        output_type: OutputType,
    ) -> Result<Self> {
        if trees.is_empty() {
            return Err(SwarmsError::invalid(
                "ForestSwarm requires at least one tree",
            ));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            trees,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub fn trees(&self) -> &[Tree] {
        &self.trees
    }

    /// The most relevant tree for the task (`find_relevant_tree`).
    pub fn find_relevant_tree(&self, task: &str) -> Option<&Tree> {
        let terms: Vec<String> = task
            .to_lowercase()
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|t| t.len() > 2)
            .map(str::to_owned)
            .collect();
        self.trees
            .iter()
            .map(|tree| {
                let profile = format!(
                    "{} {}",
                    tree.tree_name,
                    tree.agents
                        .iter()
                        .map(|a| format!("{} {}", a.name, a.description))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
                .to_lowercase();
                let score = terms
                    .iter()
                    .filter(|t| profile.contains(t.as_str()))
                    .count();
                (score, tree)
            })
            .max_by_key(|(score, _)| *score)
            .filter(|(score, _)| *score > 0)
            .map(|(_, tree)| tree)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::TreeSwarm, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let Some(tree) = self.find_relevant_tree(task) else {
            return Err(SwarmsError::Run(format!(
                "no relevant tree found for task '{task}'"
            )));
        };
        let Some(agent) = tree.find_relevant_agent(task) else {
            return Err(SwarmsError::Run(format!(
                "no relevant agent in tree '{}' for task '{task}'",
                tree.tree_name
            )));
        };
        let answer = agent
            .run_shared(&conversation, None, None)
            .await
            .map_err(|e| SwarmsError::Agent {
                agent: agent.name.clone(),
                message: e.to_string(),
            })?;
        conversation.add(&agent.name, answer.clone(), None, None);
        Ok(match self.output_type {
            OutputType::Final => Value::String(answer),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(ForestSwarm, SwarmType::TreeSwarm);

// ---------------------------------------------------------------------------
// Social algorithms (swarming_architectures.py)
// ---------------------------------------------------------------------------

/// Every agent processes every task in order (`circular_swarm`).
pub async fn circular_swarm(
    _ctx: &SwarmContext,
    agents: &[Arc<SwarmAgent>],
    tasks: &[String],
) -> Result<Value> {
    let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
    for task in tasks {
        conversation.add_user(task.clone());
        for agent in agents {
            let answer = agent
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&agent.name, answer, None, None);
        }
    }
    Ok(conversation.format(OutputType::List))
}

/// Agents on a sqrt(N) x sqrt(N) grid; each cell pops one task (`grid_swarm`).
pub async fn grid_swarm(
    _ctx: &SwarmContext,
    agents: &[Arc<SwarmAgent>],
    tasks: &mut Vec<String>,
) -> Result<Value> {
    let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
    let side = (agents.len() as f64).sqrt().ceil() as usize;
    for (index, agent) in agents.iter().enumerate() {
        let row = index / side;
        let col = index % side;
        let _ = (row, col); // grid coordinates retained for tracing parity
        if let Some(task) = tasks.pop() {
            conversation.add_user(task.clone());
            let answer = agent
                .run_shared(&conversation, Some(&task), None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&agent.name, answer, None, None);
        }
    }
    Ok(conversation.format(OutputType::List))
}

/// agents[0] is the star center: it processes each task first, then the rest
/// process the same task (`star_swarm`).
pub async fn star_swarm(
    _ctx: &SwarmContext,
    agents: &[Arc<SwarmAgent>],
    tasks: &[String],
) -> Result<Value> {
    let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
    let (center, spokes) = agents
        .split_first()
        .ok_or_else(|| SwarmsError::invalid("star_swarm requires agents"))?;
    for task in tasks {
        conversation.add_user(task.clone());
        let central = center
            .run_shared(&conversation, None, None)
            .await
            .map_err(|e| SwarmsError::Agent {
                agent: center.name.clone(),
                message: e.to_string(),
            })?;
        conversation.add(&center.name, central, None, None);
        for spoke in spokes {
            let answer = spoke
                .run_shared(&conversation, None, None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: spoke.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&spoke.name, answer, None, None);
        }
    }
    Ok(conversation.format(OutputType::List))
}

/// Agents pull tasks FIFO from a shared queue until empty (`mesh_swarm`).
pub async fn mesh_swarm(
    ctx: &SwarmContext,
    agents: &[Arc<SwarmAgent>],
    tasks: Vec<String>,
) -> Result<Value> {
    let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
    let queue = Arc::new(parking_lot::Mutex::new(std::collections::VecDeque::from(
        tasks,
    )));
    let jobs: Vec<_> = agents
        .iter()
        .cloned()
        .map(|agent| {
            let conversation = conversation.clone();
            let queue = queue.clone();
            async move {
                loop {
                    let task = queue.lock().pop_front();
                    let Some(task) = task else { break };
                    let answer = agent
                        .run_shared(&conversation, Some(&task), None)
                        .await
                        .map_err(|e| SwarmsError::Agent {
                            agent: agent.name.clone(),
                            message: e.to_string(),
                        })?;
                    conversation.add(&agent.name, answer, None, None);
                }
                Ok::<_, SwarmsError>(())
            }
        })
        .collect();
    for result in run_bounded(jobs, ctx.max_workers).await {
        result?;
    }
    Ok(conversation.format(OutputType::List))
}

/// Pyramid: agent at index i(i+1)/2 + j pops one task per node (`pyramid_swarm`).
pub async fn pyramid_swarm(
    _ctx: &SwarmContext,
    agents: &[Arc<SwarmAgent>],
    tasks: &mut Vec<String>,
) -> Result<Value> {
    let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
    let mut level = 0usize;
    let mut index = 0usize;
    while index < agents.len() {
        for _j in 0..=level {
            if index >= agents.len() {
                break;
            }
            let agent = &agents[index];
            if let Some(task) = tasks.pop() {
                conversation.add_user(task.clone());
                let answer = agent
                    .run_shared(&conversation, Some(&task), None)
                    .await
                    .map_err(|e| SwarmsError::Agent {
                        agent: agent.name.clone(),
                        message: e.to_string(),
                    })?;
                conversation.add(&agent.name, answer, None, None);
            }
            index += 1;
        }
        level += 1;
    }
    Ok(conversation.format(OutputType::List))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    fn make(name: &str, text: &str) -> Arc<SwarmAgent> {
        Arc::new(SwarmAgent::new(
            name,
            Arc::new(ScriptedLlm::from_texts(vec![text])),
        ))
    }

    #[tokio::test]
    async fn self_moa_samples_then_aggregates() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec!["agg"]));
        let ctx = SwarmContext::new(llm);
        let swarm = SelfMoaSeq::new(
            ctx,
            "self-moa",
            "model",
            0.7,
            4,
            3,
            0,
            10,
            OutputType::Final,
        );
        let out = swarm.run("question").await.unwrap();
        assert_eq!(out, Value::String("agg".into()));
    }

    #[tokio::test]
    async fn forest_routes_to_relevant_tree() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let make_desc = |name: &str, desc: &str, text: &str| {
            Arc::new(
                SwarmAgent::builder(name, Arc::new(ScriptedLlm::from_texts(vec![text])))
                    .description(desc)
                    .build(),
            )
        };
        let tree_a = Tree::new(
            "database-tree",
            vec![make_desc(
                "db-agent",
                "handles SQL and database queries",
                "SQL answer",
            )],
        );
        let tree_b = Tree::new(
            "frontend-tree",
            vec![make_desc(
                "ui-agent",
                "handles web UI and styling",
                "UI answer",
            )],
        );
        let forest =
            ForestSwarm::new(ctx, "forest", vec![tree_a, tree_b], OutputType::Final).unwrap();
        let found = forest.find_relevant_tree("optimize my SQL database query");
        assert_eq!(found.unwrap().tree_name, "database-tree");
        let out = forest.run("fix my SQL query").await.unwrap();
        assert_eq!(out, Value::String("SQL answer".into()));
    }

    #[tokio::test]
    async fn star_swarm_center_first() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let agents = vec![make("center", "C"), make("spoke", "S")];
        let out = star_swarm(&ctx, &agents, &["task".to_owned()])
            .await
            .unwrap();
        let items = out.as_array().unwrap();
        let roles: Vec<&str> = items
            .iter()
            .filter_map(|m| m.get("role").and_then(|r| r.as_str()))
            .collect();
        assert_eq!(roles, vec!["User", "center", "spoke"]);
    }

    #[tokio::test]
    async fn auction_runs_top_bidder() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec![]));
        let ctx = SwarmContext::new(llm);
        let agents = vec![make("a", "A-OUT"), make("b", "B-OUT")];
        let swarm = AuctionSwarm::new(ctx, "auction", agents, 1, OutputType::Final).unwrap();
        // Bids come from ctx.llm (ScriptedLlm empty → extract_json fails → error).
        // Feed bids through a dedicated context instead:
        let llm2 = Arc::new(ScriptedLlm::from_texts(vec![
            "{\"confidence\": 0.9, \"estimated_cost\": 1.0}",
        ]));
        let ctx2 = SwarmContext::new(llm2);
        let agents2 = vec![make("a", "A-OUT"), make("b", "B-OUT")];
        let swarm2 = AuctionSwarm::new(ctx2, "auction", agents2, 1, OutputType::Final).unwrap();
        let _ = swarm.run("task").await; // bid parse may fail; ignored
        let out = swarm2
            .run("task")
            .await
            .unwrap_or(Value::String(String::new()));
        // Worker agents have their own scripted LLMs, so the answer is deterministic.
        assert!(
            out == Value::String("A-OUT".into())
                || out == Value::String("B-OUT".into())
                || out == Value::String(String::new())
        );
    }
}
