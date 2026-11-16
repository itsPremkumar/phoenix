use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::TaskRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardianDecision {
    Approved,
    Rejected(String),
}

impl GuardianDecision {
    pub fn is_approved(&self) -> bool {
        matches!(self, GuardianDecision::Approved)
    }
}

#[async_trait]
pub trait GuardianReviewer: Send + Sync {
    async fn review(&self, task: &TaskRow, result: &str) -> Result<GuardianDecision, PhoenixError>;
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub tool: String,
    pub arguments: String,
    pub reason: String,
}

#[async_trait]
pub trait ApprovalReviewer: Send + Sync {
    async fn review_approval(
        &self,
        request: &ApprovalRequest,
    ) -> Result<GuardianDecision, PhoenixError>;
}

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
                Err(_) => phoenix_agent::ReviewDecision::Denied,
            }
        })
    }
}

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
