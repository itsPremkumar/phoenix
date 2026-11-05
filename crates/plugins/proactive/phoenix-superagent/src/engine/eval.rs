//! Two-Layer Evaluation Engine (Deterministic Gate + Semantic LLM Assessor).

use async_trait::async_trait;
use std::sync::Arc;
use tracing::info;

use crate::domain::{
    model::Trigger,
    policy::{AcceptMode, AdmissionStrength, Mandate, Policy, PolicyRule},
    reasons::{Reason, ReasonCode},
};

/// Trait for semantic model assessment of inferred proactive candidates.
#[async_trait]
pub trait Assessor: Send + Sync {
    async fn assess_candidate(
        &self,
        trigger: &Trigger,
        active_rules: &[PolicyRule],
    ) -> Result<Option<String>, String>; // Returns matched rule_id if matched
}

/// Fallback mock/rule assessor when no model adapter is configured.
pub struct DefaultAssessor;

#[async_trait]
impl Assessor for DefaultAssessor {
    async fn assess_candidate(
        &self,
        trigger: &Trigger,
        active_rules: &[PolicyRule],
    ) -> Result<Option<String>, String> {
        let text = trigger.payload.to_string().to_lowercase();
        for rule in active_rules {
            if !rule.enabled {
                continue;
            }
            if text.contains(&rule.id)
                || text.contains("flake")
                || text.contains("fix")
                || text.contains("security")
            {
                return Ok(Some(rule.id.clone()));
            }
        }
        Ok(None)
    }
}

pub type ModelAssessorFn = Arc<
    dyn Fn(
            String,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>>
        + Send
        + Sync,
>;

/// Real LLM-backed semantic assessor with deterministic heuristic fallback.
pub struct LlmAssessor {
    call: ModelAssessorFn,
    fallback: DefaultAssessor,
}

impl LlmAssessor {
    pub fn new(call: ModelAssessorFn) -> Self {
        Self {
            call,
            fallback: DefaultAssessor,
        }
    }
}

#[async_trait]
impl Assessor for LlmAssessor {
    async fn assess_candidate(
        &self,
        trigger: &Trigger,
        active_rules: &[PolicyRule],
    ) -> Result<Option<String>, String> {
        let enabled: Vec<&PolicyRule> = active_rules.iter().filter(|r| r.enabled).collect();
        if enabled.is_empty() {
            return Ok(None);
        }
        let rules_text = enabled
            .iter()
            .map(|r| format!("- {}: {}", r.id, r.description))
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = format!(
            "You are Phoenix Superagent Evaluator. Decide if this event matches any enabled proactive rule.\n\nEvent sender: {}\nEvent payload: {}\n\nEnabled rules:\n{}\n\nReply with ONLY the matching rule id, or NONE if no rule applies.",
            trigger.sender_name,
            trigger.payload,
            rules_text
        );
        if let Ok(reply) = (self.call)(prompt).await {
            let trimmed = reply.trim();
            for rule in &enabled {
                if trimmed.eq_ignore_ascii_case(&rule.id) || trimmed.contains(&rule.id) {
                    return Ok(Some(rule.id.clone()));
                }
            }
        }
        self.fallback.assess_candidate(trigger, active_rules).await
    }
}

pub struct EvalEngine {
    assessor: Arc<dyn Assessor>,
}

impl Default for EvalEngine {
    fn default() -> Self {
        Self::new(Arc::new(DefaultAssessor))
    }
}

impl EvalEngine {
    pub fn new(assessor: Arc<dyn Assessor>) -> Self {
        Self { assessor }
    }

    /// Evaluates a trigger through both Gate and Assessor.
    pub async fn evaluate_trigger(
        &self,
        trigger: &Trigger,
        source_id: &str,
        policy: &Policy,
    ) -> Result<Option<Mandate>, Reason> {
        // 1. Layer 1: Deterministic Gate
        let addressing = if trigger.addresses_agent {
            crate::domain::policy::AddressingMode::DirectMention
        } else {
            crate::domain::policy::AddressingMode::Unaddressed
        };

        let gate_strength =
            policy.evaluate_gate(source_id, &trigger.sender_id, trigger.is_bot, addressing);

        match gate_strength {
            AdmissionStrength::Explicit => {
                info!(
                    trigger_id = %trigger.id,
                    sender = %trigger.sender_id,
                    "trigger admitted as EXPLICIT request via deterministic gate"
                );
                Ok(Some(Mandate {
                    policy_version: policy.version.clone(),
                    strength: AdmissionStrength::Explicit,
                    authorized_scope: "explicit_request".into(),
                    matched_rule_ids: Vec::new(),
                    requester_id: trigger.sender_id.clone(),
                    source_id: source_id.to_string(),
                }))
            }
            AdmissionStrength::Inferred => {
                // Layer 2: Model Assessment
                info!(
                    trigger_id = %trigger.id,
                    "evaluating INFERRED candidate against active policy rules"
                );

                let matched_rule = self
                    .assessor
                    .assess_candidate(trigger, &policy.rules)
                    .await
                    .map_err(|e| Reason::new(ReasonCode::FailedExecution, e))?;

                if let Some(rule_id) = matched_rule {
                    if policy.accept_mode == AcceptMode::Observe {
                        info!(
                            trigger_id = %trigger.id,
                            rule_id = %rule_id,
                            "candidate matched rule in OBSERVE mode (logged 'would accept', not dispatched)"
                        );
                        return Err(Reason::new(
                            ReasonCode::ObserveOnly,
                            format!("rule matched ({rule_id}) but accept_mode is observe"),
                        )
                        .with_rule(rule_id));
                    }

                    info!(
                        trigger_id = %trigger.id,
                        rule_id = %rule_id,
                        "candidate admitted as INFERRED work under matched rule"
                    );

                    Ok(Some(Mandate {
                        policy_version: policy.version.clone(),
                        strength: AdmissionStrength::Inferred,
                        authorized_scope: format!("rule:{rule_id}"),
                        matched_rule_ids: vec![rule_id],
                        requester_id: trigger.sender_id.clone(),
                        source_id: source_id.to_string(),
                    }))
                } else {
                    Err(Reason::new(
                        ReasonCode::RuleNotMatched,
                        "candidate did not match any active policy rules",
                    ))
                }
            }
            AdmissionStrength::NotAdmitted => Err(Reason::new(
                ReasonCode::NotAMember,
                "trigger not admitted by gate admission table",
            )),
        }
    }
}
