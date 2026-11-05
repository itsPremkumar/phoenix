//! `ModelRouter` (`swarms/structs/model_router.py` port): a structured routing
//! call picks the best model/provider for the task (with rationale), then the
//! task executes on the chosen model through the same LLM backend.

use crate::swarms::conversation::Conversation;
use crate::swarms::error::Result;
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

/// Provider considerations baked into the routing prompt (condensed from
/// `model_router_system_prompt`).
const ROUTING_SYSTEM_PROMPT: &str = "You are a model router. Given a task, choose the best model for it. \
Consider: OpenAI models for general reasoning and tool use, Anthropic Claude for long-form analysis and code, \
Google Gemini for multimodal and long context, Groq for latency-critical workloads, and Mistral for cost-efficient EU-hosted inference. \
Respond only through the select_model function.";

/// One routing decision.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelDecision {
    pub model: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub rationale: String,
}

/// Pick-then-execute model routing.
pub struct ModelRouter {
    ctx: SwarmContext,
    name: String,
    /// Candidate models offered to the router (empty = the LLM decides freely).
    candidates: Vec<String>,
    max_loops: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl ModelRouter {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        candidates: Vec<String>,
        max_loops: usize,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            candidates,
            max_loops: max_loops.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        }
    }

    /// Ask the router which model should handle the task.
    pub async fn select_model(&self, task: &str) -> Result<ModelDecision> {
        let schema = json!({
            "type": "object",
            "properties": {
                "model": {"type": "string"},
                "provider": {"type": "string"},
                "rationale": {"type": "string"}
            },
            "required": ["model"]
        });
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request
            .messages
            .push(crate::swarms::types::ChatTurn::system(
                ROUTING_SYSTEM_PROMPT,
            ));
        let candidates = if self.candidates.is_empty() {
            "any model you see fit".to_owned()
        } else {
            format!("candidates: {}", self.candidates.join(", "))
        };
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Task: {task}\n\nModel {candidates}."
            )));
        let value = request_json(self.ctx.llm.as_ref(), &request, "select_model", schema).await?;
        let decision: ModelDecision = serde_json::from_value(value.clone())
            .map_err(|e| crate::swarms::error::SwarmsError::Parse(e.to_string()))?;
        if decision.model.trim().is_empty() {
            return Err(crate::swarms::error::SwarmsError::Parse(
                "router selected no model".into(),
            ));
        }
        Ok(decision)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::ModelRouter, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let decision = self.select_model(task).await?;
        conversation.add_system(format!(
            "Routed to model '{}' (provider: {}) — {}",
            decision.model, decision.provider, decision.rationale
        ));
        let mut last = String::new();
        for loop_count in 0..self.max_loops {
            let request = LlmRequest::new(decision.model.clone(), conversation.to_llm_turns(0))
                .with_max_tokens(4096);
            let response = self.ctx.llm.complete(&request).await.map_err(|e| {
                crate::swarms::error::SwarmsError::llm(&decision.model, e.to_string())
            })?;
            conversation.add(&self.name, response.content.clone(), None, None);
            last = response.content;
            let _ = loop_count;
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(last),
            _ => conversation.format(self.output_type),
        })
    }
}

impl_structure!(ModelRouter, SwarmType::ModelRouter);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::{LlmResponse, ScriptedLlm};
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn routes_then_executes_on_chosen_model() {
        let llm = Arc::new(ScriptedLlm::new(vec![
            LlmResponse {
                content: String::new(),
                tool_calls: vec![crate::swarms::llm::LlmToolCall {
                    id: "call_1".into(),
                    name: "select_model".into(),
                    arguments: json!({"model": "gpt-5.4", "provider": "openai", "rationale": "tool use"}),
                }],
                ..Default::default()
            },
            LlmResponse::text("EXECUTED-ON-GPT"),
        ]));
        let ctx = SwarmContext::new(llm);
        let router = ModelRouter::new(ctx, "model-router", vec![], 1, OutputType::Final);
        let out = router.run("hard reasoning task").await.unwrap();
        assert_eq!(out, Value::String("EXECUTED-ON-GPT".into()));
    }
}
