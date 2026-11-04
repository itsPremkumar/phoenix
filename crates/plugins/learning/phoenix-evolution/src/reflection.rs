//! Reflection: turning failure evidence into specific improvement proposals.
//!
//! This is the heart of the reference implementation's approach. GEPA does not merely ask a
//! model for "a better version"; it reads the execution traces, works out *why* the run
//! failed, and asks for a targeted change. The reflection is therefore grounded in evidence: a
//! proposal that cites no observed failure is rejected, because a change with no diagnosed cause
//! is a guess.

use phoenix_core::Message;
use phoenix_models::{ChatRequest, ModelRouter};
use serde::{Deserialize, Serialize};

use crate::error::{EvolutionError, Result};
use crate::fitness::FitnessScore;
use crate::trace::ExecutionTrace;

/// A diagnosed weakness and the change proposed for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reflection {
    /// The weakness that was observed.
    pub weakness: String,
    /// The change proposed for it.
    pub proposed_change: String,
    /// The evidence the diagnosis rests on.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// The examples that showed the weakness.
    #[serde(default)]
    pub example_ids: Vec<String>,
}

impl Reflection {
    /// Whether the reflection cites any evidence.
    ///
    /// A reflection without evidence is not actionable, and the engine refuses to generate a
    /// candidate from one.
    pub fn is_grounded(&self) -> bool {
        !self.evidence.is_empty() || !self.example_ids.is_empty()
    }
}

/// Produces reflections from execution traces.
#[derive(Clone)]
pub struct ReflectionEngine {
    router: ModelRouter,
    model: String,
}

impl ReflectionEngine {
    /// Build a reflection engine.
    pub fn new(router: ModelRouter, model: impl Into<String>) -> Self {
        Self {
            router,
            model: model.into(),
        }
    }

    /// The prompt that asks for a diagnosis.
    pub fn reflection_prompt(
        artifact_text: &str,
        failures: &[ExecutionTrace],
        feedback: &[FitnessScore],
    ) -> String {
        let mut prompt = String::new();
        prompt.push_str(
            "You are diagnosing why an AI agent's instructions fail.\n\
             \nInstructions under test:\n",
        );
        prompt.push_str(artifact_text);
        prompt.push_str("\n\nFailures observed:\n");
        for trace in failures.iter().take(8) {
            prompt.push_str("--- example ");
            prompt.push_str(&trace.example_id);
            prompt.push_str(" ---\n");
            prompt.push_str(&trace.summary());
            prompt.push('\n');
        }
        if !feedback.is_empty() {
            prompt.push_str("\nJudge feedback:\n");
            for score in feedback.iter().take(8) {
                if !score.feedback.trim().is_empty() {
                    prompt.push_str("- ");
                    prompt.push_str(score.feedback.trim());
                    prompt.push('\n');
                }
            }
        }
        prompt.push_str(
            "\nName the specific weaknesses you can see, and the exact change that would fix \
             each one. Do not propose a change you cannot point at evidence for.\n\
             \nReply with exactly two lines per weakness:\n\
             weakness: <the specific failure mode>\n\
             proposed_change: <the concrete edit that fixes it>",
        );
        prompt
    }

    /// Parse a reflection reply.
    pub fn parse_reflections(text: &str, failures: &[ExecutionTrace]) -> Vec<Reflection> {
        let mut reflections = Vec::new();
        let mut current: Option<Reflection> = None;
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(value) = trimmed.strip_prefix("weakness:") {
                if let Some(previous) = current.take() {
                    reflections.push(previous);
                }
                current = Some(Reflection {
                    weakness: value.trim().to_string(),
                    proposed_change: String::new(),
                    evidence: Vec::new(),
                    example_ids: Vec::new(),
                });
            } else if let Some(value) = trimmed.strip_prefix("proposed_change:") {
                if let Some(previous) = current.as_mut() {
                    previous.proposed_change = value.trim().to_string();
                }
            }
        }
        if let Some(previous) = current.take() {
            reflections.push(previous);
        }
        // Attach the evidence: the examples that failed, and the errors they recorded.
        for reflection in reflections.iter_mut() {
            for trace in failures {
                let errors = trace.errors();
                let Some(error) = errors.first() else {
                    continue;
                };
                if !reflection.evidence.iter().any(|seen| seen == error) {
                    reflection.evidence.push((*error).to_string());
                }
                if !reflection.example_ids.contains(&trace.example_id) {
                    reflection.example_ids.push(trace.example_id.clone());
                }
            }
        }
        reflections
    }

    /// Produce reflections from the recorded failures.
    pub async fn reflect(
        &self,
        artifact_text: &str,
        failures: &[ExecutionTrace],
        feedback: &[FitnessScore],
    ) -> Result<Vec<Reflection>> {
        let prompt = ReflectionEngine::reflection_prompt(artifact_text, failures, feedback);
        let request = ChatRequest::new(self.model.clone(), vec![Message::user(prompt)]);
        let response = self
            .router
            .complete_with(&request, None)
            .await
            .map_err(|error| EvolutionError::Provider(error.to_string()))?;
        let reflections = ReflectionEngine::parse_reflections(&response.content, failures);
        if reflections.is_empty() {
            return Err(EvolutionError::InvalidCandidate(
                "the provider produced no reflection".into(),
            ));
        }
        Ok(reflections)
    }
}

/// Produce a reflection without a provider.
///
/// The failure clusters are the evidence: the error that repeats across examples is the
/// weakness. A trace that failed without an error — because it scored below the threshold —
/// contributes its score as the evidence. This is the deterministic fallback used when the
/// provider is unavailable, and it is grounded by construction.
pub fn deterministic_reflections(failures: &[ExecutionTrace]) -> Vec<Reflection> {
    let mut clusters: std::collections::BTreeMap<String, Vec<&ExecutionTrace>> =
        std::collections::BTreeMap::new();
    for trace in failures {
        let key = match trace.errors().first() {
            Some(error) => (*error).to_string(),
            // The attempt produced an answer but it did not score well enough.
            None => format!(
                "the answer scored {:.3}, below the acceptable threshold",
                trace.score
            ),
        };
        clusters.entry(key).or_default().push(trace);
    }
    clusters
        .into_iter()
        .map(|(weakness, traces)| {
            let evidence = traces
                .first()
                .and_then(|trace| trace.errors().first().map(|error| (*error).to_string()))
                .unwrap_or_else(|| weakness.clone());
            Reflection {
                weakness: format!("the run failed: {weakness}"),
                proposed_change: format!(
                    "state the recovery step for `{weakness}` explicitly, before the procedure \
                     continues, and make the required outcome concrete"
                ),
                evidence: vec![evidence],
                example_ids: traces
                    .iter()
                    .map(|trace| trace.example_id.clone())
                    .collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::TraceEvent;

    fn failing_trace(id: &str, error: &str) -> ExecutionTrace {
        let mut trace = ExecutionTrace::new(id, "cut a release", "skill");
        trace
            .events
            .push(TraceEvent::failure("tool.error", Some("shell_exec"), error));
        trace.success = false;
        trace
    }

    #[test]
    fn a_reflection_is_parsed_and_grounded() {
        let failures = vec![failing_trace("ex-1", "permission denied")];
        let reflections = ReflectionEngine::parse_reflections(
            "weakness: the skill never asks for approval\nproposed_change: add an approval step",
            &failures,
        );
        assert_eq!(reflections.len(), 1);
        assert_eq!(reflections[0].weakness, "the skill never asks for approval");
        assert!(reflections[0].is_grounded());
        assert_eq!(reflections[0].example_ids, vec!["ex-1".to_string()]);
    }

    #[test]
    fn a_reflection_without_evidence_is_not_grounded() {
        let reflections = ReflectionEngine::parse_reflections(
            "weakness: something feels off\nproposed_change: rewrite it",
            &[],
        );
        assert_eq!(reflections.len(), 1);
        assert!(!reflections[0].is_grounded());
    }

    #[test]
    fn the_deterministic_reflection_cites_the_repeated_error() {
        let failures = vec![
            failing_trace("ex-1", "permission denied"),
            failing_trace("ex-2", "permission denied"),
            failing_trace("ex-3", "timeout"),
        ];
        let reflections = deterministic_reflections(&failures);
        assert_eq!(reflections.len(), 2);
        let denied = reflections
            .iter()
            .find(|r| r.evidence.contains(&"permission denied".to_string()))
            .unwrap();
        assert_eq!(denied.example_ids.len(), 2);
        assert!(denied.is_grounded());
    }

    #[test]
    fn a_reflection_with_no_failures_produces_nothing() {
        assert!(deterministic_reflections(&[]).is_empty());
    }
}
