use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::inbox::SuggestionCard;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DispatchContext {
    pub signature: String,
    pub signal_kind: String,
    pub verdict: String,
    pub priority: f64,
    pub policy_version: u64,
    pub shadow: bool,
}

impl DispatchContext {
    pub fn new(
        signature: impl Into<String>,
        signal_kind: impl Into<String>,
        verdict: impl Into<String>,
        priority: f64,
        policy_version: u64,
        shadow: bool,
    ) -> Self {
        Self {
            signature: signature.into(),
            signal_kind: signal_kind.into(),
            verdict: verdict.into(),
            priority,
            policy_version,
            shadow,
        }
    }
}

#[async_trait]
pub trait CardDispatcher: Send + Sync {
    async fn dispatch(&self, card: &SuggestionCard, ctx: &DispatchContext) -> Result<(), String>;

    /// Stable identity of the board card this dispatcher creates for a
    /// proactive signature. The engine records it as the candidate's dispatch
    /// marker, so a restart can tell where the suggestion already went.
    /// Dispatchers without a board identity default to the signature itself.
    fn board_card_id(&self, signature: &str) -> String {
        signature.to_owned()
    }

    fn name(&self) -> &'static str {
        "card-dispatcher"
    }
}

#[derive(Default)]
pub struct RecordingDispatcher {
    entries: Mutex<Vec<(SuggestionCard, DispatchContext)>>,
    fail_with: Mutex<Option<String>>,
}

impl RecordingDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn failing(reason: impl Into<String>) -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
            fail_with: Mutex::new(Some(reason.into())),
        }
    }

    pub async fn fail_with(&self, reason: Option<String>) {
        *self.fail_with.lock().await = reason;
    }

    pub async fn entries(&self) -> Vec<(SuggestionCard, DispatchContext)> {
        self.entries.lock().await.clone()
    }

    pub async fn len(&self) -> usize {
        self.entries.lock().await.len()
    }

    pub async fn is_empty(&self) -> bool {
        self.entries.lock().await.is_empty()
    }
}

#[async_trait]
impl CardDispatcher for RecordingDispatcher {
    async fn dispatch(&self, card: &SuggestionCard, ctx: &DispatchContext) -> Result<(), String> {
        if let Some(reason) = self.fail_with.lock().await.clone() {
            return Err(reason);
        }
        self.entries.lock().await.push((card.clone(), ctx.clone()));
        Ok(())
    }

    fn name(&self) -> &'static str {
        "recording"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::SuggestionStatus;
    use crate::mandate::AutonomyLevel;
    use chrono::Utc;

    fn sample_card() -> SuggestionCard {
        SuggestionCard {
            id: "sugg_test_1".to_string(),
            title: "Investigate failing build".to_string(),
            description: "Build failed on main".to_string(),
            source_event_id: "run-failed:1".to_string(),
            project_id: None,
            recommended_action: "Open thread".to_string(),
            autonomy_level: AutonomyLevel::L2Recommend,
            confidence: 0.8,
            status: SuggestionStatus::Pending,
            created_at: Utc::now(),
            snoozed_until: None,
            priority: 72.5,
            score_version: 1,
            rationale: "repeated failure".to_string(),
            evidence: Vec::new(),
            expires_at: None,
            signal_kind: Some("run_failed".to_string()),
            shadow: false,
            policy_version: 1,
        }
    }

    #[tokio::test]
    async fn recording_dispatcher_stores_cards_and_contexts() {
        let dispatcher = RecordingDispatcher::new();
        let card = sample_card();
        let ctx = DispatchContext::new("run-failed:1", "run_failed", "suggest", 72.5, 1, false);
        dispatcher.dispatch(&card, &ctx).await.unwrap();
        assert_eq!(dispatcher.len().await, 1);
        let recorded = dispatcher.entries().await;
        assert_eq!(recorded[0].0.id, "sugg_test_1");
        assert_eq!(recorded[0].1, ctx);
    }

    #[tokio::test]
    async fn recording_dispatcher_simulates_failure() {
        let dispatcher = RecordingDispatcher::failing("board offline");
        let card = sample_card();
        let ctx = DispatchContext::new("run-failed:1", "run_failed", "suggest", 72.5, 1, false);
        let err = dispatcher.dispatch(&card, &ctx).await.unwrap_err();
        assert_eq!(err, "board offline");
        assert!(dispatcher.is_empty().await);
    }
}
