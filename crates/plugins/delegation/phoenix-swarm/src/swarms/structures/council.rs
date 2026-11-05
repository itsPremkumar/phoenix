//! Council family (`llm_council.py`, `council_as_judge.py`, `debate_with_judge.py`
//! ports): anonymized peer ranking with a chairman, per-dimension judge panels,
//! and pro/con/judge debate rounds.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// LLMCouncil
// ---------------------------------------------------------------------------

/// A council member.
#[derive(Clone)]
pub struct CouncilMember {
    pub name: String,
    pub model: String,
    pub temperature: f32,
}

impl CouncilMember {
    pub fn new(name: impl Into<String>, model: impl Into<String>, temperature: f32) -> Self {
        Self {
            name: name.into(),
            model: model.into(),
            temperature,
        }
    }
}

/// Default council (GPT-5.1, Gemini, Claude, Grok councilors).
pub fn default_council() -> Vec<CouncilMember> {
    vec![
        CouncilMember::new("GPT-Councilor", "gpt-5.1", 0.7),
        CouncilMember::new("Gemini-Councilor", "gemini-2.5-flash", 0.7),
        CouncilMember::new("Claude-Councilor", "claude-sonnet-4-5", 0.0),
        CouncilMember::new("Grok-Councilor", "grok-4-1-fast-reasoning", 0.8),
    ]
}

/// Council members answer independently, rank each other's anonymized responses,
/// and a chairman synthesizes the final answer.
pub struct LlmCouncil {
    ctx: SwarmContext,
    name: String,
    members: Vec<CouncilMember>,
    chairman_model: String,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl LlmCouncil {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        members: Vec<CouncilMember>,
        chairman_model: impl Into<String>,
        output_type: OutputType,
    ) -> Result<Self> {
        if members.len() < 2 {
            return Err(SwarmsError::invalid(
                "LLMCouncil requires at least 2 members",
            ));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            members,
            chairman_model: chairman_model.into(),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::LlmCouncil, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        // 1. All members answer concurrently.
        let jobs: Vec<_> = self
            .members
            .iter()
            .cloned()
            .map(|member| {
                let request = LlmRequest::new(
                    member.model.clone(),
                    vec![crate::swarms::types::ChatTurn::user(task.to_owned())],
                )
                .with_temperature(member.temperature);
                let llm = self.ctx.llm.clone();
                async move {
                    llm.complete(&request)
                        .await
                        .map(|response| (member.name.clone(), response.content))
                        .map_err(|e| SwarmsError::llm(&member.model, e.to_string()))
                }
            })
            .collect();
        let results = run_bounded(jobs, self.ctx.max_workers).await;
        let mut answers: Vec<(String, String)> = Vec::new();
        for result in results {
            let (name, answer) = result?;
            conversation.add(&name, answer.clone(), None, None);
            answers.push((name, answer));
        }
        // 2. Anonymize to letters A, B, C, ...
        let letters: Vec<char> = (b'A'..=b'Z').map(|b| b as char).collect();
        let anonymized: Vec<String> = answers
            .iter()
            .enumerate()
            .map(|(idx, (_, answer))| {
                format!(
                    "Response {}:\n{}",
                    letters.get(idx).copied().unwrap_or('?'),
                    answer
                )
            })
            .collect();
        // 3. Every member ranks all anonymized responses concurrently.
        let ranking_jobs: Vec<_> = self
            .members
            .iter()
            .cloned()
            .map(|member| {
                let body = anonymized.join("\n\n");
                let request = LlmRequest::new(
                    member.model.clone(),
                    vec![
                        crate::swarms::types::ChatTurn::system(
                            "Rank the anonymized responses below from strongest to weakest. Respond with a JSON array of the response letters in ranked order.",
                        ),
                        crate::swarms::types::ChatTurn::user(body),
                    ],
                )
                .with_temperature(0.0);
                let llm = self.ctx.llm.clone();
                async move {
                    llm.complete(&request)
                        .await
                        .map(|response| response.content)
                        .map_err(|e| SwarmsError::llm(&member.model, e.to_string()))
                }
            })
            .collect();
        let rankings = run_bounded(ranking_jobs, self.ctx.max_workers).await;
        for (member, ranking) in self.members.iter().zip(rankings) {
            let ranking = ranking.unwrap_or_default();
            conversation.add(
                &member.name,
                format!("Peer ranking: {ranking}"),
                Some("ranking"),
                None,
            );
        }
        // 4. Chairman synthesizes the final answer.
        let synthesis_request = LlmRequest::new(
            self.chairman_model.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are the Chairman of an LLM council. Using the member responses and their peer rankings, produce the definitive final answer to the original task.",
                ),
                crate::swarms::types::ChatTurn::user(format!(
                    "Original task: {task}\n\nMember responses:\n{}\n\nPeer rankings:\n{}\n\nProduce the final synthesized answer.",
                    anonymized.join("\n\n"),
                    conversation
                        .messages()
                        .iter()
                        .filter(|m| m.category.as_deref() == Some("ranking"))
                        .map(|m| format!("{}: {}", m.role, m.content))
                        .collect::<Vec<_>>()
                        .join("\n")
                )),
            ],
        )
        .with_max_tokens(4096);
        let final_answer = self
            .ctx
            .llm
            .complete(&synthesis_request)
            .await
            .map_err(|e| SwarmsError::llm(&self.chairman_model, e.to_string()))?
            .content;
        conversation.add("Chairman", final_answer.clone(), None, None);
        Ok(match self.output_type {
            OutputType::Final => Value::String(final_answer),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(LlmCouncil, SwarmType::LlmCouncil);

// ---------------------------------------------------------------------------
// CouncilAsAJudge
// ---------------------------------------------------------------------------

/// Evaluation dimensions (EVAL_DIMENSIONS).
pub const EVAL_DIMENSIONS: &[&str] = &[
    "accuracy",
    "helpfulness",
    "clarity",
    "depth",
    "actionability",
];

fn dimension_prompt(dimension: &str) -> String {
    match dimension {
        "accuracy" => {
            "Cross-reference all factual claims; flag anything inaccurate or unverifiable."
                .to_owned()
        }
        "helpfulness" => {
            "Evaluate the response's practical value and problem-solving efficacy.".to_owned()
        }
        "clarity" => {
            "Evaluate structure, precision, and how easy the response is to follow.".to_owned()
        }
        "depth" => "Evaluate how thoroughly the response explores the problem space.".to_owned(),
        "actionability" => {
            "Evaluate whether the reader can act on the response immediately.".to_owned()
        }
        other => format!("Evaluate the response on the '{other}' dimension."),
    }
}

/// One judge agent per dimension, then an aggregator produces the final report.
pub struct CouncilAsAJudge {
    ctx: SwarmContext,
    name: String,
    model_name: String,
    dimensions: Vec<String>,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl CouncilAsAJudge {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        model_name: impl Into<String>,
        dimensions: Vec<String>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            model_name: model_name.into(),
            dimensions: if dimensions.is_empty() {
                EVAL_DIMENSIONS.iter().map(|d| d.to_string()).collect()
            } else {
                dimensions
            },
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::CouncilAsAJudge, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn evaluate_dimension(
        &self,
        conversation: &Arc<Conversation>,
        dimension: &str,
    ) -> Result<(String, String)> {
        let schema = json!({
            "type": "object",
            "properties": {
                "score": {"type": "integer", "description": "0-10"},
                "findings": {"type": "string"}
            },
            "required": ["score", "findings"]
        });
        let mut request = LlmRequest::new(self.model_name.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(format!(
            "You are a strict judge for the '{}' dimension. {} Respond only through the dimension_report function.",
            dimension,
            dimension_prompt(dimension)
        )));
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Task:\n{}\n\nResponse under evaluation:\n{}",
                conversation.user_name(),
                conversation
                    .messages()
                    .iter()
                    .map(|m| m.content.clone())
                    .collect::<Vec<_>>()
                    .join("\n")
            )));
        let value =
            request_json(self.ctx.llm.as_ref(), &request, "dimension_report", schema).await?;
        let score = value.get("score").and_then(|s| s.as_i64()).unwrap_or(0);
        let findings = value
            .get("findings")
            .and_then(|f| f.as_str())
            .unwrap_or_default()
            .to_owned();
        Ok((
            format!("judge:{dimension}"),
            format!("[{score}/10] {findings}"),
        ))
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        for _loop_count in 0..self.max_loops {
            let jobs: Vec<_> = self
                .dimensions
                .iter()
                .cloned()
                .map(|dimension| {
                    let conversation = conversation.clone();
                    async move { self.evaluate_dimension(&conversation, &dimension).await }
                })
                .collect();
            let results = run_bounded(jobs, self.ctx.max_workers).await;
            for result in results {
                let (judge, findings) = result?;
                conversation.add(&judge, findings, None, None);
            }
        }
        // Aggregator over the judges' findings.
        let aggregation = LlmRequest::new(
            self.model_name.clone(),
            vec![
                crate::swarms::types::ChatTurn::system(
                    "You are the evaluation aggregator. Produce a final evaluation report combining every dimension judge's findings with an overall verdict.",
                ),
                crate::swarms::types::ChatTurn::user(conversation.history_string()),
            ],
        );
        let report = self
            .ctx
            .llm
            .complete(&aggregation)
            .await
            .map_err(|e| SwarmsError::llm(&self.model_name, e.to_string()))?
            .content;
        conversation.add("Aggregator", report.clone(), None, None);
        Ok(match self.output_type {
            OutputType::Final => Value::String(report),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(CouncilAsAJudge, SwarmType::CouncilAsAJudge);

// ---------------------------------------------------------------------------
// DebateWithJudge
// ---------------------------------------------------------------------------

/// Pro/con/judge debate: per round the pro argues, the con rebuts, and the
/// judge evaluates and synthesizes; the synthesis becomes the next topic.
pub struct DebateWithJudge {
    ctx: SwarmContext,
    name: String,
    pro_agent: Arc<SwarmAgent>,
    con_agent: Arc<SwarmAgent>,
    judge_agent: Arc<SwarmAgent>,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl DebateWithJudge {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.len() < 3 {
            return Err(SwarmsError::invalid(
                "DebateWithJudge needs three agents: pro, con, judge (Python parity: agents[0..3])",
            ));
        }
        let shared_llm = ctx.llm.clone();
        let make = |name: &str, role: &str, agent: &Arc<SwarmAgent>| {
            SwarmAgent::builder(name, shared_llm.clone())
                .description(role)
                .system_prompt(format!("You are the {role} in a structured debate."))
                .model_name(agent.model_name.clone())
                .output_type(OutputType::Final)
                .build()
        };
        Ok(Self {
            ctx,
            name: name.into(),
            pro_agent: Arc::new(make("Pro-Agent", "pro debater", &agents[0])),
            con_agent: Arc::new(make("Con-Agent", "con debater", &agents[1])),
            judge_agent: Arc::new(make("Judge-Agent", "judge", &agents[2])),
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::DebateWithJudge, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut topic = task.to_owned();
        let mut final_verdict = String::new();
        for round in 0..self.max_loops {
            let pro_prompt = format!(
                "Debate topic (round {}): {topic}\n\nArgue strongly in favor.",
                round + 1
            );
            let pro_argument = self
                .pro_agent
                .run_shared(&conversation, Some(&pro_prompt), None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.pro_agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.pro_agent.name, pro_argument.clone(), None, None);
            let con_prompt = format!(
                "Round {}: the pro side argued:\n{pro_argument}\n\nRebut it point by point.",
                round + 1
            );
            let con_argument = self
                .con_agent
                .run_shared(&conversation, Some(&con_prompt), None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.con_agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.con_agent.name, con_argument.clone(), None, None);
            let judge_prompt = format!(
                "Round {}: topic: {topic}\n\nPro:\n{pro_argument}\n\nCon:\n{con_argument}\n\nEvaluate both sides and synthesize a reasoned verdict.",
                round + 1
            );
            let verdict = self
                .judge_agent
                .run_shared(&conversation, Some(&judge_prompt), None)
                .await
                .map_err(|e| SwarmsError::Agent {
                    agent: self.judge_agent.name.clone(),
                    message: e.to_string(),
                })?;
            conversation.add(&self.judge_agent.name, verdict.clone(), None, None);
            final_verdict = verdict.clone();
            topic = format!("Refine your position given the judge's verdict: {verdict}");
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(final_verdict),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(DebateWithJudge, SwarmType::DebateWithJudge);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::{LlmResponse, ScriptedLlm};
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn council_answers_ranks_synthesizes() {
        let llm = Arc::new(ScriptedLlm::from_texts(vec!["answer", "ranking", "FINAL"]));
        let ctx = SwarmContext::new(llm);
        let council = LlmCouncil::new(
            ctx,
            "council",
            vec![
                CouncilMember::new("m1", "model-1", 0.5),
                CouncilMember::new("m2", "model-2", 0.5),
            ],
            "chairman-model",
            OutputType::Final,
        )
        .unwrap();
        let out = council.run("decide").await.unwrap();
        assert_eq!(out, Value::String("FINAL".into()));
    }

    #[tokio::test]
    async fn debate_pro_con_judge_rounds() {
        let make = |name: &str, text: &str| {
            Arc::new(SwarmAgent::new(
                name,
                Arc::new(ScriptedLlm::from_texts(vec![text])),
            ))
        };
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec!["council-verdict"])));
        let debate = DebateWithJudge::new(
            ctx,
            "debate",
            vec![
                make("seed-pro", "x"),
                make("seed-con", "y"),
                make("seed-judge", "z"),
            ],
            2,
            OutputType::Final,
        )
        .unwrap();
        let out = debate.run("should we adopt X").await.unwrap();
        assert!(!out.as_str().unwrap().is_empty());
    }
}
