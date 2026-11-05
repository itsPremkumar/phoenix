//! `HeavySwarm` (`swarms/structs/heavy_swarm.py` + `swarms/agents/heavy_swarm_agents.py`
//! port): role-specialized fan-out. A decomposer LLM generates one
//! non-overlapping question per specialist role (`generate_specialized_questions`),
//! every specialist runs concurrently under a wall-clock timeout, and the
//! synthesis leader produces a decision-grade unified response.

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

/// Worker-specialist variants (`SwarmVariant`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SwarmVariant {
    /// 4 specialists + synthesis leader.
    #[default]
    Default,
    /// 3 named specialists + Grok captain.
    Medium,
    /// 15 specialists + Grok captain.
    Heavy,
}

impl SwarmVariant {
    pub fn parse(value: &str) -> Result<Self> {
        Ok(match value.to_lowercase().as_str() {
            "default" => Self::Default,
            "medium" => Self::Medium,
            "heavy" => Self::Heavy,
            other => return Err(SwarmsError::invalid(format!("unknown variant '{other}'"))),
        })
    }

    fn specialist_names(&self) -> Vec<&'static str> {
        match self {
            Self::Default => vec![
                "Research-Agent",
                "Analysis-Agent",
                "Alternatives-Agent",
                "Verification-Agent",
            ],
            Self::Medium => vec!["Harper", "Benjamin", "Lucas"],
            Self::Heavy => vec![
                "Harper",
                "Benjamin",
                "Lucas",
                "Olivia",
                "James",
                "Charlotte",
                "Henry",
                "Mia",
                "William",
                "Sebastian",
                "Jack",
                "Owen",
                "Luna",
                "Elizabeth",
                "Noah",
            ],
        }
    }

    fn roles(&self) -> Vec<&'static str> {
        match self {
            Self::Default => vec!["Research", "Analysis", "Alternatives", "Verification"],
            Self::Medium => vec!["Research", "Analysis", "Alternatives"],
            Self::Heavy => vec![
                "Research",
                "Analysis",
                "Alternatives",
                "Data",
                "Systems",
                "Strategy",
                "Risk",
                "Ethics",
                "Economics",
                "Operations",
                "Security",
                "Legal",
                "Innovation",
                "Verification",
                "Synthesis",
            ],
        }
    }
}

fn specialist_system_prompt(name: &str, role: &str) -> String {
    format!(
        "You are {name}, a {role} specialist in a heavy multi-agent swarm. Answer your assigned question \
         with rigorous, technically precise analysis from your domain perspective. Be concrete and cite \
         reasoning, not generalities."
    )
}

/// One generated question.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SpecialistQuestion {
    pub role: String,
    pub question: String,
}

/// Role fan-out with question generation and synthesis.
pub struct HeavySwarm {
    ctx: SwarmContext,
    name: String,
    variant: SwarmVariant,
    timeout_secs: u64,
    max_loops: usize,
    output_type: OutputType,
    specialists: Vec<Arc<SwarmAgent>>,
    synthesizer: Arc<SwarmAgent>,
    conversation: RwLock<Arc<Conversation>>,
}

impl HeavySwarm {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        variant: SwarmVariant,
        timeout_secs: u64,
        max_loops: usize,
        output_type: OutputType,
    ) -> Self {
        let specialists: Vec<Arc<SwarmAgent>> = variant
            .specialist_names()
            .into_iter()
            .zip(variant.roles())
            .map(|(name, role)| {
                Arc::new(
                    SwarmAgent::builder(name, ctx.llm.clone())
                        .description(format!("{role} specialist"))
                        .system_prompt(specialist_system_prompt(name, role))
                        .output_type(OutputType::Final)
                        .build(),
                )
            })
            .collect();
        let leader_name = if variant == SwarmVariant::Default {
            "Synthesis-Agent"
        } else {
            "Grok"
        };
        let synthesizer = Arc::new(
            SwarmAgent::builder(leader_name, ctx.llm.clone())
                .description("Synthesizes specialist outputs into a unified response")
                .system_prompt(format!(
                    "You are {leader_name}, the synthesis leader of a heavy swarm. Combine your specialists' \
                     outputs into a unified, decision-grade response with: 1. Executive Summary, \
                     2. Cross-Domain Convergences, 3. Domain-Specific Key Findings, 4. Conflict Resolution, \
                     5. Prioritized Recommendations (with confidence), 6. Risks and Mitigations, 7. Next Steps."
                ))
                .output_type(OutputType::Final)
                .build(),
        );
        Self {
            ctx,
            name: name.into(),
            variant,
            timeout_secs: timeout_secs.max(1),
            max_loops: max_loops.max(1),
            output_type,
            specialists,
            synthesizer,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    pub fn variant(&self) -> SwarmVariant {
        self.variant
    }

    /// Generate one question per specialist role (structured decomposer call).
    pub async fn generate_questions(&self, task: &str) -> Result<Vec<SpecialistQuestion>> {
        let roles = self.variant.roles();
        let schema = json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "role": {"type": "string"},
                            "question": {"type": "string"}
                        },
                        "required": ["role", "question"]
                    }
                }
            },
            "required": ["questions"]
        });
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(format!(
            "You are a technical task analyzer. Generate exactly {} non-overlapping analytical questions, \
             one per role: {}. Each question must be at most 30 words, technically precise, and \
             action-oriented. Respond only through the generate_specialized_questions function.",
            roles.len(),
            roles.join(", ")
        )));
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Task: {task}"
            )));
        request.max_tokens = Some(3000);
        let value = request_json(
            self.ctx.llm.as_ref(),
            &request,
            "generate_specialized_questions",
            schema,
        )
        .await?;
        let questions: Vec<SpecialistQuestion> = value
            .get("questions")
            .and_then(|q| serde_json::from_value(q.clone()).ok())
            .unwrap_or_default();
        if questions.is_empty() {
            return Err(SwarmsError::Parse(
                "decomposer produced no questions".into(),
            ));
        }
        Ok(questions)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::HeavySwarm, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut last_output = String::new();
        for _loop_count in 0..self.max_loops {
            let loop_task = if _loop_count == 0 {
                task.to_owned()
            } else {
                format!(
                    "Previous synthesis:\n{last_output}\n\nOriginal task: {task}\n\nRefine and deepen the analysis."
                )
            };
            let questions = self.generate_questions(&loop_task).await?;
            // Pair each specialist with its role's question (fallback: task itself).
            let jobs: Vec<_> = self
                .specialists
                .iter()
                .cloned()
                .map(|specialist| {
                    let question = questions
                        .iter()
                        .find(|q| {
                            specialist
                                .name
                                .to_lowercase()
                                .starts_with(&q.role.to_lowercase())
                                || q.role
                                    .to_lowercase()
                                    .contains(&specialist_role_key(&specialist.name))
                        })
                        .map(|q| q.question.clone())
                        .unwrap_or_else(|| loop_task.clone());
                    let conversation = conversation.clone();
                    async move {
                        let answer = tokio::time::timeout(
                            std::time::Duration::from_secs(self.timeout_secs),
                            specialist.run_shared(&conversation, Some(&question), None),
                        )
                        .await
                        .map_err(|_| SwarmsError::Agent {
                            agent: specialist.name.clone(),
                            message: format!("timed out after {}s", self.timeout_secs),
                        })?
                        .map_err(|e| SwarmsError::Agent {
                            agent: specialist.name.clone(),
                            message: e.to_string(),
                        })?;
                        Ok::<_, SwarmsError>((specialist.name.clone(), answer))
                    }
                })
                .collect();
            let results = run_bounded(jobs, self.ctx.max_workers).await;
            let mut worker_responses = Vec::new();
            for result in results {
                let (name, answer) = result?;
                conversation.add(&name, answer.clone(), None, None);
                worker_responses.push(format!("## {name}\n{answer}"));
            }
            // Synthesis over all specialist outputs.
            let synthesis_prompt = format!(
                "Original task: {task}\n\nSpecialist outputs:\n{}\n\nSynthesize the unified response per your system instructions.",
                worker_responses.join("\n\n")
            );
            let synthesis = tokio::time::timeout(
                std::time::Duration::from_secs(self.timeout_secs),
                self.synthesizer
                    .run_shared(&conversation, Some(&synthesis_prompt), None),
            )
            .await
            .map_err(|_| SwarmsError::Agent {
                agent: self.synthesizer.name.clone(),
                message: "synthesis timed out".to_owned(),
            })?
            .map_err(|e| SwarmsError::Agent {
                agent: self.synthesizer.name.clone(),
                message: e.to_string(),
            })?;
            conversation.add(&self.synthesizer.name, synthesis.clone(), None, None);
            last_output = synthesis;
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(last_output),
            _ => conversation.format(self.output_type),
        })
    }
}

/// Rough role-key match ("Research-Agent" → "research").
fn specialist_role_key(name: &str) -> String {
    name.split('-').next().unwrap_or(name).to_lowercase()
}

impl_structure!(HeavySwarm, SwarmType::HeavySwarm);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::{LlmResponse, ScriptedLlm};
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn questions_generated_and_synthesized() {
        let llm = Arc::new(ScriptedLlm::new(vec![
            // Decomposer call.
            LlmResponse {
                content: String::new(),
                tool_calls: vec![crate::swarms::llm::LlmToolCall {
                    id: "call_1".into(),
                    name: "generate_specialized_questions".into(),
                    arguments: json!({"questions": [
                        {"role": "Research", "question": "What evidence exists?"},
                        {"role": "Analysis", "question": "What does it mean?"},
                        {"role": "Alternatives", "question": "What else could work?"},
                        {"role": "Verification", "question": "Is it true?"}
                    ]}),
                }],
                ..Default::default()
            },
            // Synthesis call (specialists have their own scripted LLMs).
            LlmResponse::text("SYNTHESIS-OUT"),
        ]));
        let ctx = SwarmContext::new(llm);
        let swarm = HeavySwarm::new(
            ctx,
            "heavy",
            SwarmVariant::Default,
            30,
            1,
            OutputType::Final,
        );
        assert_eq!(swarm.specialists.len(), 4);
        let out = swarm.run("evaluate the plan").await.unwrap();
        assert_eq!(out, Value::String("SYNTHESIS-OUT".into()));
        let conv = swarm.conversation();
        let roles: Vec<String> = conv.messages().iter().map(|m| m.role.clone()).collect();
        assert_eq!(roles.len(), 6); // task + 4 specialists + synthesis
    }
}
