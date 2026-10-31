//! Guardian review: a reviewer pass that must approve a task before it completes.
//!
//! The guardian is deliberately fail-closed: when the reviewer cannot be reached, or its
//! answer cannot be parsed, the task is *not* completed — it is parked for an operator.
//! A guardian that cannot decide must never silently approve.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::TaskRow;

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

/// An approval request the guardian may decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    /// The tool that wants to run.
    pub tool: String,
    /// The tool's arguments.
    pub arguments: String,
    /// Why the call needs an approval.
    pub reason: String,
}

/// A reviewer that can also decide approval requests.
///
/// A guardian that only reviews completed tasks still leaves every interactive approval to
/// the operator. Routing approvals through the same reviewer lets a policy-heavy setup be
/// reviewed by the model, while the decision stays fail-closed: an unusable answer denies.
#[async_trait]
pub trait ApprovalReviewer: Send + Sync {
    /// Review one approval request.
    async fn review_approval(
        &self,
        request: &ApprovalRequest,
    ) -> Result<GuardianDecision, PhoenixError>;
}

/// A reviewer that always denies an approval (the fail-closed default).
pub struct DenyingApprovalReviewer;

#[async_trait]
impl ApprovalReviewer for DenyingApprovalReviewer {
    async fn review_approval(
        &self,
        _request: &ApprovalRequest,
    ) -> Result<GuardianDecision, PhoenixError> {
        Ok(GuardianDecision::Rejected(
            "no approval reviewer is configured".into(),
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

#[async_trait]
impl ApprovalReviewer for ModelReviewer {
    async fn review_approval(
        &self,
        request: &ApprovalRequest,
    ) -> Result<GuardianDecision, PhoenixError> {
        let prompt = format!(
            "You are the guardian reviewer for a tool call that needs approval.\n\n\
             Tool: {tool}\nReason: {reason}\nArguments: {arguments}\n\n\
             Answer with exactly one JSON object: {{\"decision\": \"approve\"}} or \
             {{\"decision\": \"reject\", \"reason\": \"...\"}}. Reject when the call is not \
             safe or not needed.",
            tool = request.tool,
            reason = request.reason,
            arguments = if request.arguments.len() > 4000 {
                &request.arguments[..4000]
            } else {
                &request.arguments
            }
        );
        let answer = (self.inner)(prompt).await?;
        parse_guardian_decision(&answer)
    }
}

/// The guardian's decision, expressed for the agent's approval flow.
///
/// A guardian that approves lets the call run; a guardian that rejects (or that could not
/// be reached) ends it. The decision is fail-closed in both directions.
pub struct AgentApprovalReviewer {
    inner: Arc<dyn ApprovalReviewer>,
}

impl AgentApprovalReviewer {
    pub fn new(inner: Arc<dyn ApprovalReviewer>) -> Self {
        Self { inner }
    }
}

impl phoenix_agent::ApprovalReviewer for AgentApprovalReviewer {
    fn review(
        &self,
        call: &phoenix_core::ToolCall,
        reason: &str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = phoenix_agent::ReviewDecision> + Send + '_>,
    > {
        let inner = self.inner.clone();
        let request = ApprovalRequest {
            tool: call.name.clone(),
            arguments: call.arguments.to_string(),
            reason: reason.to_string(),
        };
        Box::pin(async move {
            match inner.review_approval(&request).await {
                Ok(GuardianDecision::Approved) => phoenix_agent::ReviewDecision::Approved,
                Ok(GuardianDecision::Rejected(_)) => phoenix_agent::ReviewDecision::Denied,
                // A reviewer that cannot decide must deny.
                Err(_) => phoenix_agent::ReviewDecision::Denied,
            }
        })
    }
}

/// A reviewer that caches its decisions.
///
/// The cache is keyed by the tool and the argument digest, so the same call does not pay
/// for a second assessment. A cached decision is only reused for the *same* call: a
/// different action never inherits an earlier answer.
#[derive(Clone)]
pub struct CachingApprovalReviewer {
    inner: Arc<dyn ApprovalReviewer>,
    cache: Arc<std::sync::Mutex<std::collections::HashMap<String, GuardianDecision>>>,
}

impl CachingApprovalReviewer {
    pub fn new(inner: Arc<dyn ApprovalReviewer>) -> Self {
        Self {
            inner,
            cache: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        }
    }

    /// The number of cached decisions.
    pub fn len(&self) -> usize {
        self.cache.lock().map(|cache| cache.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[async_trait]
impl ApprovalReviewer for CachingApprovalReviewer {
    async fn review_approval(
        &self,
        request: &ApprovalRequest,
    ) -> Result<GuardianDecision, PhoenixError> {
        let key = format!("{}:{}", request.tool, request.arguments);
        if let Ok(cache) = self.cache.lock() {
            if let Some(decision) = cache.get(&key).cloned() {
                return Ok(decision);
            }
        }
        let decision = self.inner.review_approval(request).await?;
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(key, decision.clone());
        }
        Ok(decision)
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
            ));
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&trimmed[start..=end]) {
        Ok(value) => value,
        Err(error) => {
            return Ok(GuardianDecision::Rejected(format!(
                "the guardian reviewer's answer is not valid JSON: {error}"
            )));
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

    struct Fixed(GuardianDecision);

    #[async_trait]
    impl ApprovalReviewer for Fixed {
        async fn review_approval(
            &self,
            _request: &ApprovalRequest,
        ) -> Result<GuardianDecision, PhoenixError> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    async fn the_approval_cache_only_reuses_the_same_call() {
        let reviewer = CachingApprovalReviewer::new(Arc::new(Fixed(GuardianDecision::Approved)));
        let request = ApprovalRequest {
            tool: "shell_exec".into(),
            arguments: "{\"program\":\"ls\"}".into(),
            reason: "policy".into(),
        };
        assert!(reviewer
            .review_approval(&request)
            .await
            .unwrap()
            .is_approved());
        assert!(reviewer
            .review_approval(&request)
            .await
            .unwrap()
            .is_approved());
        assert_eq!(reviewer.len(), 1);

        // A different action never inherits the earlier answer.
        let other = ApprovalRequest {
            arguments: "{\"program\":\"rm\"}".into(),
            ..request.clone()
        };
        assert!(reviewer
            .review_approval(&other)
            .await
            .unwrap()
            .is_approved());
        assert_eq!(reviewer.len(), 2);
    }

    #[tokio::test]
    async fn the_model_reviewer_routes_approval_requests() {
        let reviewer = ModelReviewer::new(|prompt: String| async move {
            assert!(prompt.contains("shell_exec"));
            Ok("{\"decision\": \"reject\", \"reason\": \"too risky\"}".to_string())
        });
        let decision = reviewer
            .review_approval(&ApprovalRequest {
                tool: "shell_exec".into(),
                arguments: "{}".into(),
                reason: "policy".into(),
            })
            .await
            .unwrap();
        assert_eq!(
            decision,
            GuardianDecision::Rejected("too risky".into()),
            "an approval decision must carry the reviewer's reason"
        );
    }
}
