//! The durable authority behind the proactive inbox, exercised against the
//! isolated external SurrealDB store (`Run-IsolatedDbTests.ps1`).
//!
//! These are the containment guarantees that process memory cannot provide:
//! one suggestion per signal across live paths and restarts, owner isolation,
//! and decisions that survive a restart.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use phoenix_proactive::inbox::{PushOutcome, SuggestionCard, SuggestionInbox, SuggestionStatus};
use phoenix_proactive::{
    AutonomyLevel, BoardCard, BoardSnapshot, BoardSource, CardDispatcher, ProactiveConfig,
    ProactiveEngine, ProactiveScope, RecordingDispatcher, SensitivityModel, TickInput,
};
use phoenix_storage_surrealdb::{
    ProactiveCandidateRepository, SurrealEngine, SurrealProactiveCandidateRepository,
};
use tokio::sync::{Mutex, RwLock};

fn card(id: &str, signature: &str) -> SuggestionCard {
    SuggestionCard {
        id: id.to_string(),
        title: "A failed run".to_string(),
        description: "The nightly run failed.".to_string(),
        source_event_id: signature.to_string(),
        project_id: None,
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

#[tokio::test]
async fn an_accepted_candidate_is_dispatched_once_and_marked() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("the isolated external SurrealDB store is configured");
    let repository: Arc<dyn ProactiveCandidateRepository> =
        Arc::new(SurrealProactiveCandidateRepository::new(engine));
    let owner = "owner-dispatch";
    let inbox = Arc::new(inbox_for(repository.clone(), owner).await);
    let dispatcher = Arc::new(RecordingDispatcher::new());
    let proactive = ProactiveEngine::new(
        Arc::clone(&inbox),
        Arc::new(RwLock::new(ProactiveConfig::default())),
        Arc::new(RwLock::new(SensitivityModel::default())),
    );
    proactive.set_owner(owner).await;
    proactive
        .set_dispatcher(Some(dispatcher.clone() as Arc<dyn CardDispatcher>))
        .await;

    let candidate = stored(
        inbox
            .push(card("dispatch-1", "run-failed:dispatch-1"))
            .await
            .expect("the candidate is stored durably"),
    )
    .0;
    inbox
        .decide(&candidate.id, SuggestionStatus::Approved)
        .await
        .expect("the operator accepted the candidate");

    let report = proactive.dispatch_accepted(20).await;
    assert_eq!(report.dispatched, 1);
    assert_eq!(dispatcher.len().await, 1);
    let marked = repository
        .get(owner, &candidate.id)
        .await
        .expect("owner-scoped read succeeds")
        .expect("the candidate still exists");
    assert!(marked.dispatched_card_id.is_some());
    assert!(repository
        .events(owner, &candidate.id, 20)
        .await
        .expect("dispatch event is persisted")
        .iter()
        .any(|event| event.event_type == "dispatched"));

    let second = proactive.dispatch_accepted(20).await;
    assert_eq!(second.dispatched, 0);
    assert_eq!(dispatcher.len().await, 1);

    // A restart must not dispatch the same accepted candidate again.
    let rebooted = ProactiveEngine::new(
        Arc::new(inbox_for(repository, owner).await),
        Arc::new(RwLock::new(ProactiveConfig::default())),
        Arc::new(RwLock::new(SensitivityModel::default())),
    );
    rebooted.set_owner(owner).await;
    rebooted
        .set_dispatcher(Some(dispatcher.clone() as Arc<dyn CardDispatcher>))
        .await;
    let after_restart = rebooted.dispatch_accepted(20).await;
    assert_eq!(after_restart.dispatched, 0);
    assert_eq!(dispatcher.len().await, 1);
}

/// A board source whose cards the test can replace between ticks.
#[derive(Clone, Default)]
struct TestBoardSource {
    cards: Arc<Mutex<Vec<BoardCard>>>,
}

impl TestBoardSource {
    fn new(cards: Vec<BoardCard>) -> Self {
        Self {
            cards: Arc::new(Mutex::new(cards)),
        }
    }

    async fn set_cards(&self, cards: Vec<BoardCard>) {
        *self.cards.lock().await = cards;
    }
}

#[async_trait]
impl BoardSource for TestBoardSource {
    async fn snapshot(&self, board_id: &str) -> Result<BoardSnapshot, String> {
        Ok(BoardSnapshot {
            board_id: board_id.to_string(),
            cards: self.cards.lock().await.clone(),
            wip: Vec::new(),
        })
    }
}

fn board_card(id: &str, status: &str, hours_old: i64) -> BoardCard {
    let updated = Utc::now() - chrono::Duration::hours(hours_old);
    BoardCard {
        id: id.to_string(),
        board_id: "default".to_string(),
        title: format!("Card {id}"),
        status: status.to_string(),
        assignee: None,
        priority: "medium".to_string(),
        project_id: None,
        company_id: None,
        dependencies: Vec::new(),
        deadline: None,
        blocked_reason: None,
        evidence: None,
        progress: None,
        created_at: updated.to_rfc3339(),
        updated_at: updated.to_rfc3339(),
    }
}

fn blocked_card(id: &str) -> BoardCard {
    let mut card = board_card(id, "blocked", 9);
    card.blocked_reason = Some("waiting on database migration".to_string());
    card.assignee = Some("dev-a".to_string());
    card
}

fn done_card(id: &str) -> BoardCard {
    board_card(id, "done", 1)
}

#[tokio::test]
async fn a_resolved_board_condition_expires_the_durable_candidate() {
    let store = SurrealEngine::open_isolated()
        .await
        .expect("the isolated external SurrealDB store is configured");
    let repository: Arc<dyn ProactiveCandidateRepository> =
        Arc::new(SurrealProactiveCandidateRepository::new(store));
    let owner = "owner-resolution";
    let inbox = Arc::new(inbox_for(repository.clone(), owner).await);
    let source = TestBoardSource::new(vec![blocked_card("card-7")]);
    let proactive = ProactiveEngine::new(
        Arc::clone(&inbox),
        Arc::new(RwLock::new(ProactiveConfig {
            quiet_start: None,
            quiet_end: None,
            brief_enabled: false,
            board_ids: vec!["default".to_string()],
            ..ProactiveConfig::default()
        })),
        Arc::new(RwLock::new(SensitivityModel::default())),
    );
    proactive.set_owner(owner).await;
    proactive
        .set_board_source(Some(Arc::new(source.clone())))
        .await;

    proactive.tick_full(TickInput::default()).await;
    assert_eq!(
        inbox.pending_signatures().await,
        vec!["board:default:card-7:blocked".to_string()],
        "the blocked card is a pending candidate after the first tick"
    );

    source.set_cards(vec![done_card("card-7")]).await;
    proactive.tick_full(TickInput::default()).await;
    assert_eq!(proactive.resolved_board_signals(), 1);

    let candidate = repository
        .list(owner, None, None, 20)
        .await
        .expect("owner-scoped read succeeds")
        .into_iter()
        .find(|candidate| candidate.dedup_key == "board:default:card-7:blocked")
        .expect("the board candidate record still exists");
    assert_eq!(candidate.status, "expired");
    assert_eq!(
        candidate.decision_reason.as_deref(),
        Some("condition_resolved")
    );
}
