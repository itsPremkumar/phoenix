//! Guardian review: a reviewer pass that must approve a task before it completes.
//!
//! The guardian is deliberately fail-closed: when the reviewer cannot be reached, or its
//! answer cannot be parsed, the task is *not* completed — it is parked for an operator.
//! A guardian that cannot decide must never silently approve.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::PhoenixError;
use phoenix_storage::TaskRow;

/// What a guardian review concluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardianDecision {
    /// The task may complete.
    Approved,
    /// The task must not complete; the reason is recorded and shown to the operator.
    Rejected(String),
}

impl GuardianDecision {
    pub fn is_approved(&self) -> bool {
        matches!(self, GuardianDecision::Approved)
    }
}

/// A reviewer that decides whether a completed task may be marked complete.
#[async_trait]
pub trait GuardianReviewer: Send + Sync {
    /// Review the result of `task`. Implementations must fail closed: an error means the
    /// task is not approved.
    async fn review(&self, task: &TaskRow, result: &str) -> Result<GuardianDecision, PhoenixError>;
}

/// A reviewer that always rejects, used when no model is configured. Keeping the guardian
/// fail-closed means a misconfigured guardian parks tasks instead of completing them.
pub struct RejectingReviewer;

#[async_trait]
impl GuardianReviewer for RejectingReviewer {
    async fn review(
        &self,
        _task: &TaskRow,
        _result: &str,
    ) -> Result<GuardianDecision, PhoenixError> {
        Ok(GuardianDecision::Rejected(
            "no guardian reviewer is configured".into(),
        ))
    }
}

/// A reviewer driven by a model that must answer a strict JSON contract.
///
/// The contract mirrors the auto-review flow: exactly one JSON object with a `decision`
/// of `approve` or `reject` and an optional `reason`. Anything else is a rejection.
pub struct ModelReviewer {
    inner: Arc<
        dyn Fn(
                String,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<String, PhoenixError>> + Send>,
            > + Send
            + Sync,
    >,
}

impl ModelReviewer {
    /// Build a reviewer from a closure that answers a prompt.
    pub fn new<F, Fut>(answer: F) -> Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<String, PhoenixError>> + Send + 'static,
    {
        let answer = Arc::new(answer);
        Self {
            inner: Arc::new(move |prompt: String| {
                let answer = answer.clone();
                Box::pin(async move { answer(prompt).await })
            }),
        }
    }
}

#[async_trait]
impl GuardianReviewer for ModelReviewer {
    async fn review(&self, task: &TaskRow, result: &str) -> Result<GuardianDecision, PhoenixError> {
        let prompt = format!(
            "You are the guardian reviewer for a scheduled task.\n\n\
             Task: {title}\nGoal: {goal}\n\n\
             The worker produced this result:\n{result}\n\n\
             Answer with exactly one JSON object: {{\"decision\": \"approve\"}} or \
             {{\"decision\": \"reject\", \"reason\": \"...\"}}. Reject when the result does \
             not accomplish the task.",
            title = task.title,
            goal = task.goal_id,
            result = if result.len() > 8000 {
                &result[..8000]
            } else {
                result
            }
        );
        let answer = (self.inner)(prompt).await?;
        parse_guardian_decision(&answer)
    }
}

/// Parse the guardian's strict JSON answer. Anything that is not a valid answer rejects.
pub fn parse_guardian_decision(answer: &str) -> Result<GuardianDecision, PhoenixError> {
    let trimmed = answer.trim();
    let start = trimmed.find('{');
    let end = trimmed.rfind('}');
    let (start, end) = match (start, end) {
        (Some(start), Some(end)) if end > start => (start, end),
        _ => {
            return Ok(GuardianDecision::Rejected(
                "the guardian reviewer did not answer with a JSON object".into(),
            ))
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&trimmed[start..=end]) {
        Ok(value) => value,
        Err(error) => {
            return Ok(GuardianDecision::Rejected(format!(
                "the guardian reviewer's answer is not valid JSON: {error}"
            )))
        }
    };
    match value.get("decision").and_then(|decision| decision.as_str()) {
        Some("approve") | Some("approved") => Ok(GuardianDecision::Approved),
        Some("reject") | Some("rejected") => Ok(GuardianDecision::Rejected(
            value
                .get("reason")
                .and_then(|reason| reason.as_str())
                .unwrap_or("the guardian reviewer rejected the task")
                .to_string(),
        )),
        _ => Ok(GuardianDecision::Rejected(
            "the guardian reviewer's answer has no `decision` field".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_answer_is_honoured() {
        assert_eq!(
            parse_guardian_decision("{\"decision\": \"approve\"}").unwrap(),
            GuardianDecision::Approved
        );
        assert_eq!(
            parse_guardian_decision(
                "```json\n{\"decision\": \"reject\", \"reason\": \"nope\"}\n```"
            )
            .unwrap(),
            GuardianDecision::Rejected("nope".into())
        );
    }

    #[test]
    fn an_unusable_answer_rejects() {
        for answer in [
            "",
            "looks good to me",
            "{\"verdict\": \"approve\"}",
            "{oops",
        ] {
            let decision = parse_guardian_decision(answer).unwrap();
            assert!(
                !decision.is_approved(),
                "expected a rejection for {answer:?}"
            );
        }
    }
}
