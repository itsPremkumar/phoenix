//! The durable authority behind the proactive inbox, exercised against the
//! isolated external SurrealDB store (`Run-IsolatedDbTests.ps1`).
//!
//! These are the containment guarantees that process memory cannot provide:
//! one suggestion per signal across live paths and restarts, owner isolation,
//! and decisions that survive a restart.

use std::sync::Arc;

use chrono::Utc;
use phoenix_proactive::inbox::{PushOutcome, SuggestionCard, SuggestionInbox, SuggestionStatus};
use phoenix_proactive::{AutonomyLevel, ProactiveScope};
use phoenix_storage_surrealdb::{
    ProactiveCandidateRepository, SurrealEngine, SurrealProactiveCandidateRepository,
};

fn card(id: &str, signature: &str) -> SuggestionCard {
    SuggestionCard {
        id: id.to_string(),
        title: "A failed run".to_string(),
        description: "The nightly run failed.".to_string(),
        source_event_id: signature.to_string(),
        recommended_action: "Retry the run".to_string(),
        autonomy_level: AutonomyLevel::L2Recommend,
        confidence: 0.6,
        status: SuggestionStatus::Pending,
        created_at: Utc::now(),
        snoozed_until: None,
        priority: 42.0,
        score_version: 1,
        rationale: "durable authority test".to_string(),
        evidence: Vec::new(),
        expires_at: Some(Utc::now() + chrono::Duration::hours(1)),
        signal_kind: Some("run_failed".to_string()),
        shadow: false,
        policy_version: 1,
    }
}

async fn inbox_for(
    repository: Arc<dyn ProactiveCandidateRepository>,
    owner: &str,
) -> SuggestionInbox {
    let inbox = SuggestionInbox::new();
    inbox
        .attach_durable(repository, ProactiveScope::new(owner, "workspace-a"))
        .await
        .expect("the durable authority attaches");
    inbox
}

fn stored(outcome: PushOutcome) -> (SuggestionCard, bool) {
    match outcome {
        PushOutcome::Stored { card, deduplicated } => (*card, deduplicated),
        PushOutcome::Suppressed => panic!("expected a stored suggestion"),
    }
}

#[tokio::test]
async fn proactive_authority_is_one_suggestion_per_signal_owner_scoped_and_restart_safe() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("the isolated external SurrealDB store is configured");
    let repository: Arc<dyn ProactiveCandidateRepository> =
        Arc::new(SurrealProactiveCandidateRepository::new(engine));

    // One signal, seen twice live, is one suggestion.
    let owner_a = inbox_for(repository.clone(), "owner-a").await;
    let (first, deduplicated) = stored(
        owner_a
            .push(card("a-1", "run-failed:db-1"))
            .await
            .expect("first push"),
    );
    assert!(!deduplicated);
    let (second, deduplicated) = stored(
        owner_a
            .push(card("a-2", "run-failed:db-1"))
            .await
            .expect("replay"),
    );
    assert!(deduplicated);
    assert_eq!(second.id, first.id);
    assert_eq!(owner_a.list_pending().await.len(), 1);

    // The same signal after a restart is still the same suggestion.
    let restarted = inbox_for(repository.clone(), "owner-a").await;
    let (_, deduplicated) = stored(
        restarted
            .push(card("a-3", "run-failed:db-1"))
            .await
            .expect("post-restart replay"),
    );
    assert!(deduplicated);
    assert_eq!(restarted.list_pending().await.len(), 1);

    // Another owner never sees it and cannot decide it.
    let owner_b = inbox_for(repository.clone(), "owner-b").await;
    assert!(owner_b.list_pending().await.is_empty());
    assert!(owner_b
        .decide(&first.id, SuggestionStatus::Approved)
        .await
        .expect("owner-b decide")
        .is_none());
    assert_eq!(restarted.list_pending().await.len(), 1);

    // Snooze and dismiss decisions survive a restart.
    restarted
        .snooze(&first.id, Utc::now() + chrono::Duration::hours(1))
        .await
        .expect("snooze persists");
    let (dismissed, _) = stored(
        restarted
            .push(card("a-4", "run-failed:db-2"))
            .await
            .expect("second signal"),
    );
    restarted
        .decide(&dismissed.id, SuggestionStatus::Rejected)
        .await
        .expect("dismiss persists");
    let after_restart = inbox_for(repository, "owner-a").await;
    assert!(after_restart.list_pending().await.is_empty());
    let all = after_restart.list_all().await;
    assert!(all
        .iter()
        .any(|card| card.id == first.id && card.status == SuggestionStatus::Snoozed));
    assert!(all
        .iter()
        .any(|card| card.id == dismissed.id && card.status == SuggestionStatus::Rejected));
}
