//! Candidate generation: producing alternative instructions through Phoenix's provider layer.
//!
//! The reference implementation delegates this to DSPy and GEPA, which ask a model to
//! propose a mutated version of the artifact in light of the execution traces. Phoenix has no
//! DSPy, so the same prompt is issued directly through Phoenix's `ModelRouter` — the universal
//! provider abstraction, which already handles the configured cloud and local models, the
//! circuit breaker, the usage sink and the retry path.

use std::sync::Arc;

use phoenix_core::Message;
use phoenix_models::{ChatRequest, ModelRouter};
use serde::{Deserialize, Serialize};

use crate::error::{EvolutionError, Result};
use crate::fitness::FitnessScore;
use crate::trace::ExecutionTrace;

/// A proposal: the new text and the reason for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    /// The proposed text.
    pub body: String,
    /// Why the model thinks this is an improvement.
    pub rationale: String,
}

/// Generates candidates through the provider layer.
#[derive(Clone)]
pub struct CandidateGenerator {
    router: ModelRouter,
    model: String,
    max_candidates: usize,
}

impl CandidateGenerator {
    /// Build a generator.
    pub fn new(router: ModelRouter, model: impl Into<String>, max_candidates: usize) -> Self {
        Self {
            router,
            model: model.into(),
            max_candidates: max_candidates.max(1),
        }
    }

    /// The model the generator asks.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The prompt that asks for one candidate.
    ///
    /// The prompt carries the *current* artifact, the *failures* observed and the judge's
    /// feedback. It deliberately does not carry the evaluation examples, so the candidate is not
    /// written against the exact questions it will be tested on.
    pub fn candidate_prompt(
        current_text: &str,
        failures: &[ExecutionTrace],
        feedback: &[FitnessScore],
        variant: usize,
    ) -> String {
        let mut prompt = String::new();
        prompt.push_str(
            "You are improving the instructions an AI agent follows.\n\
             \nCurrent instructions:\n",
        );
        prompt.push_str(current_text);
        prompt.push_str("\n\nObserved failures:\n");
        if failures.is_empty() {
            prompt.push_str("(none recorded; improve clarity and completeness)");
        } else {
            for trace in failures.iter().take(5) {
                prompt.push_str("- ");
                prompt.push_str(&trace.summary());
                prompt.push('\n');
            }
        }
        if !feedback.is_empty() {
            prompt.push_str("\nJudge feedback:\n");
            for score in feedback.iter().take(5) {
                if score.feedback.trim().is_empty() {
                    continue;
                }
                prompt.push_str("- ");
                prompt.push_str(score.feedback.trim());
                prompt.push('\n');
            }
        }
        prompt.push_str(&format!(
            "\nPropose variant {variant} of the instructions. Change what the evidence shows is \
             wrong: be concrete, keep the same purpose, and do not lengthen the text without \
             reason.\n\
             \nReply with exactly two parts:\n\
             rationale: <one sentence on why this is better>\n\
             body: <the full improved instructions>"
        ));
        prompt
    }

    /// Parse a generated candidate.
    pub fn parse_candidate(text: &str) -> Option<Proposal> {
        let mut rationale = String::new();
        let mut body = String::new();
        let mut in_body = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if !in_body {
                if let Some(value) = trimmed.strip_prefix("rationale:") {
                    rationale = value.trim().to_string();
                    continue;
                }
                if let Some(value) = trimmed.strip_prefix("body:") {
                    body = value.trim().to_string();
                    in_body = true;
                    continue;
                }
            }
            if in_body {
                body.push('\n');
                body.push_str(line);
            }
        }
        let body = body.trim().to_string();
        if body.is_empty() {
            return None;
        }
        Some(Proposal { body, rationale })
    }

    /// Generate up to `count` candidates.
    ///
    /// A provider failure is reported rather than swallowed: a run that cannot generate
    /// candidates has nothing to evaluate, and silently returning fewer candidates would make
    /// the run look successful.
    pub async fn generate(
        &self,
        current_text: &str,
        failures: &[ExecutionTrace],
        feedback: &[FitnessScore],
        count: usize,
    ) -> Result<Vec<Proposal>> {
        let count = count.clamp(1, self.max_candidates);
        let mut proposals = Vec::with_capacity(count);
        for variant in 0..count {
            let prompt =
                CandidateGenerator::candidate_prompt(current_text, failures, feedback, variant);
            let request = ChatRequest::new(self.model.clone(), vec![Message::user(prompt)]);
            let response = self
                .router
                .complete_with(&request, None)
                .await
                .map_err(|error| EvolutionError::Provider(error.to_string()))?;
            if let Some(proposal) = CandidateGenerator::parse_candidate(&response.content) {
                proposals.push(proposal);
            }
        }
        if proposals.is_empty() {
            return Err(EvolutionError::InvalidCandidate(
                "the provider produced no usable candidate".into(),
            ));
        }
        Ok(proposals)
    }
}

/// A generator that does not call a provider.
///
/// It is used by the tests and by a dry run, and it makes the failure mode explicit: without a
/// provider there is no candidate.
#[derive(Clone, Default)]
pub struct OfflineGenerator {
    proposals: Arc<Vec<Proposal>>,
}

impl OfflineGenerator {
    /// Build a generator that always returns the same proposals.
    pub fn new(proposals: Vec<Proposal>) -> Self {
        Self {
            proposals: Arc::new(proposals),
        }
    }
}

/// The trait the engine uses to obtain candidates.
///
/// It exists so the engine can be tested without a provider, and so a future engine may
/// source candidates from somewhere other than a model.
#[async_trait::async_trait]
pub trait CandidateSource: Send + Sync {
    /// Produce candidate proposals.
    async fn propose(
        &self,
        current_text: &str,
        failures: &[ExecutionTrace],
        feedback: &[FitnessScore],
        count: usize,
    ) -> Result<Vec<Proposal>>;
}

#[async_trait::async_trait]
impl CandidateSource for CandidateGenerator {
    async fn propose(
        &self,
        current_text: &str,
        failures: &[ExecutionTrace],
        feedback: &[FitnessScore],
        count: usize,
    ) -> Result<Vec<Proposal>> {
        self.generate(current_text, failures, feedback, count).await
    }
}

#[async_trait::async_trait]
impl CandidateSource for OfflineGenerator {
    async fn propose(
        &self,
        _current_text: &str,
        _failures: &[ExecutionTrace],
        _feedback: &[FitnessScore],
        _count: usize,
    ) -> Result<Vec<Proposal>> {
        if self.proposals.is_empty() {
            return Err(EvolutionError::InvalidCandidate(
                "the offline generator has no proposals".into(),
            ));
        }
        Ok(self.proposals.as_ref().clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::TraceEvent;

    #[test]
    fn a_candidate_is_parsed() {
        let proposal = CandidateGenerator::parse_candidate(
            "rationale: the failure was a missing step\nbody:\n---\nname: x\ndescription: y\n---\n\nDo it properly.",
        )
        .unwrap();
        assert_eq!(proposal.rationale, "the failure was a missing step");
        assert!(proposal.body.contains("Do it properly"));
        assert!(proposal.body.contains("name: x"));
    }

    #[test]
    fn a_candidate_without_a_body_is_discarded() {
        assert!(CandidateGenerator::parse_candidate("rationale: only a rationale").is_none());
        assert!(CandidateGenerator::parse_candidate("").is_none());
    }

    #[test]
    fn the_prompt_carries_the_failures_and_not_the_examples() {
        let mut trace = ExecutionTrace::new("ex-1", "cut a release", "skill");
        trace.events.push(TraceEvent::failure(
            "tool.error",
            Some("shell_exec"),
            "permission denied",
        ));
        let prompt = CandidateGenerator::candidate_prompt("current body", &[trace], &[], 0);
        assert!(prompt.contains("permission denied"));
        assert!(prompt.contains("current body"));
    }
}
