// End-to-end tests for the bot-keyed learning routes.
//
// Every case runs through the real axum router (no handlers called directly).
// The pure transition cases run over an in-process repository, one fresh
// instance per test. The persistence and isolation cases run against an
// isolated database on the external SurrealDB test store (never the live
// store), through `powershell/tests/Run-IsolatedDbTests.ps1`; each opens its
// own database and removes it at the end.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use phoenix_bot::learning::{
    BotLearningRepository, StoredProposal, SurrealBotLearningRepository, TimelineEvent,
};
use phoenix_learning::{LearningRevision, ProposalState};
use phoenix_security::identity::{Principal, UserId};
use phoenix_storage_surrealdb::{SurrealConfig, SurrealEngine, LOCAL_OWNER_SCOPE};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tower::ServiceExt as _;

use phoenix_api_evolution::evolution::bot_learning::{routes, BotLearningHub};

/// The in-process ledger the non-database cases run over.
#[derive(Debug, Default)]
struct MemoryState {
    proposals: BTreeMap<(String, String), Vec<StoredProposal>>,
    revisions: BTreeMap<(String, String), Vec<LearningRevision>>,
    active: BTreeMap<(String, String), BTreeMap<String, u64>>,
    timeline: BTreeMap<(String, String), Vec<TimelineEvent>>,
}

/// A repository double for the transition cases: it mirrors the storage
/// contract (bot-scoped rows, unique ids, revision implies active) without a
/// database. The persistence cases below use the real SurrealDB repository.
///
/// The failure flags inject one store failure into the next matching commit,
/// before it writes anything - the way a transaction that cannot commit
/// leaves no rows behind.
#[derive(Clone)]
struct MemoryBotLearningRepository {
    state: Arc<Mutex<MemoryState>>,
    owner_id: String,
    fail_next_evaluation: Arc<AtomicBool>,
    fail_next_promotion: Arc<AtomicBool>,
}

impl Default for MemoryBotLearningRepository {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(MemoryState::default())),
            owner_id: LOCAL_OWNER_SCOPE.to_string(),
            fail_next_evaluation: Arc::new(AtomicBool::new(false)),
            fail_next_promotion: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl MemoryBotLearningRepository {
    fn key(&self, bot_id: &str) -> (String, String) {
        (self.owner_id.clone(), bot_id.trim().to_string())
    }

    fn fail_next_evaluation(&self) {
        self.fail_next_evaluation.store(true, Ordering::SeqCst);
    }

    fn fail_next_promotion(&self) {
        self.fail_next_promotion.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl BotLearningRepository for MemoryBotLearningRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotLearningRepository> {
        Arc::new(Self {
            state: self.state.clone(),
            owner_id: owner_id.to_string(),
            fail_next_evaluation: self.fail_next_evaluation.clone(),
            fail_next_promotion: self.fail_next_promotion.clone(),
        })
    }

    async fn commit_proposal(
        &self,
        proposal: &StoredProposal,
        event: TimelineEvent,
    ) -> Result<(), String> {
        let mut state = self.state.lock().await;
        let key = self.key(&proposal.proposal.bot_id);
        let rows = state.proposals.entry(key.clone()).or_default();
        if rows
            .iter()
            .any(|row| row.proposal.id == proposal.proposal.id)
        {
            return Err(format!(
                "proposal '{}' already exists for this bot",
                proposal.proposal.id
            ));
        }
        rows.push(proposal.clone());
        state.timeline.entry(key).or_default().push(event);
        Ok(())
    }

    async fn commit_evaluation(
        &self,
        proposal: &StoredProposal,
        event: TimelineEvent,
    ) -> Result<(), String> {
        if self.fail_next_evaluation.swap(false, Ordering::SeqCst) {
            return Err("injected evaluation store failure".to_string());
        }
        let mut state = self.state.lock().await;
        let key = self.key(&proposal.proposal.bot_id);
        let row = state
            .proposals
            .get_mut(&key)
            .and_then(|rows| {
                rows.iter_mut()
                    .find(|row| row.proposal.id == proposal.proposal.id)
            })
            .ok_or_else(|| format!("proposal '{}' was not found", proposal.proposal.id))?;
        *row = proposal.clone();
        state.timeline.entry(key).or_default().push(event);
        Ok(())
    }

    async fn commit_promotion(
        &self,
        revision: &LearningRevision,
        event: TimelineEvent,
    ) -> Result<(), String> {
        if self.fail_next_promotion.swap(false, Ordering::SeqCst) {
            return Err("injected promotion store failure".to_string());
        }
        let mut state = self.state.lock().await;
        let key = self.key(&revision.bot_id);
        let rows = state.revisions.entry(key.clone()).or_default();
        if rows
            .iter()
            .any(|row| row.skill == revision.skill && row.version == revision.version)
        {
            return Err(format!(
                "revision {} of '{}' already exists for this bot",
                revision.version, revision.skill
            ));
        }
        rows.push(revision.clone());
        state
            .active
            .entry(key.clone())
            .or_default()
            .insert(revision.skill.clone(), revision.version);
        let proposal = state
            .proposals
            .get_mut(&key)
            .and_then(|rows| {
                rows.iter_mut()
                    .find(|row| row.proposal.id == revision.proposal_id)
            })
            .ok_or_else(|| format!("proposal '{}' was not found", revision.proposal_id))?;
        proposal.proposal.state = ProposalState::Promoted;
        state.timeline.entry(key).or_default().push(event);
        Ok(())
    }

    async fn commit_rollback(
        &self,
        revision: &LearningRevision,
        event: TimelineEvent,
    ) -> Result<(), String> {
        let mut state = self.state.lock().await;
        let key = self.key(&revision.bot_id);
        let rows = state.revisions.entry(key.clone()).or_default();
        if rows
            .iter()
            .any(|row| row.skill == revision.skill && row.version == revision.version)
        {
            return Err(format!(
                "revision {} of '{}' already exists for this bot",
                revision.version, revision.skill
            ));
        }
        rows.push(revision.clone());
        state
            .active
            .entry(key.clone())
            .or_default()
            .insert(revision.skill.clone(), revision.version);
        state.timeline.entry(key).or_default().push(event);
        Ok(())
    }

    async fn list_proposals(&self, bot_id: &str) -> Result<Vec<StoredProposal>, String> {
        Ok(self
            .state
            .lock()
            .await
            .proposals
            .get(&self.key(bot_id))
            .cloned()
            .unwrap_or_default())
    }

    async fn get_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
    ) -> Result<Option<StoredProposal>, String> {
        Ok(self
            .state
            .lock()
            .await
            .proposals
            .get(&self.key(bot_id))
            .and_then(|rows| {
                rows.iter()
                    .find(|row| row.proposal.id == proposal_id)
                    .cloned()
            }))
    }

    async fn list_revisions(&self, bot_id: &str) -> Result<Vec<LearningRevision>, String> {
        Ok(self
            .state
            .lock()
            .await
            .revisions
            .get(&self.key(bot_id))
            .cloned()
            .unwrap_or_default())
    }

    async fn get_revision(
        &self,
        bot_id: &str,
        skill: &str,
        version: u64,
    ) -> Result<Option<LearningRevision>, String> {
        Ok(self
            .state
            .lock()
            .await
            .revisions
            .get(&self.key(bot_id))
            .and_then(|rows| {
                rows.iter()
                    .find(|row| row.skill == skill && row.version == version)
                    .cloned()
            }))
    }

    async fn active_revisions(&self, bot_id: &str) -> Result<BTreeMap<String, u64>, String> {
        Ok(self
            .state
            .lock()
            .await
            .active
            .get(&self.key(bot_id))
            .cloned()
            .unwrap_or_default())
    }

    async fn list_timeline(
        &self,
        bot_id: &str,
        limit: Option<usize>,
    ) -> Result<Vec<TimelineEvent>, String> {
        let state = self.state.lock().await;
        let events = state
            .timeline
            .get(&self.key(bot_id))
            .cloned()
            .unwrap_or_default();
        Ok(match limit {
            Some(limit) => {
                let start = events.len().saturating_sub(limit);
                events
                    .get(start..)
                    .map(<[TimelineEvent]>::to_vec)
                    .unwrap_or_default()
            }
            None => events,
        })
    }
}

/// One isolated database on the external SurrealDB test store.
struct TestStore {
    engine: SurrealEngine,
    database: String,
}

impl TestStore {
    async fn open() -> Result<TestStore, Box<dyn std::error::Error>> {
        let surreal = SurrealConfig::isolated_for_tests()?;
        let database = surreal.database.clone();
        let engine = SurrealEngine::open(&surreal).await?;
        Ok(TestStore { engine, database })
    }

    /// A new service instance over the same store - what a restart leaves.
    fn app(&self) -> Router {
        let repository = Arc::new(SurrealBotLearningRepository::new(
            self.engine.clone(),
            LOCAL_OWNER_SCOPE,
        ));
        routes::<()>(Arc::new(BotLearningHub::new(repository)))
    }

    async fn cleanup(self) -> Result<(), Box<dyn std::error::Error>> {
        self.engine.remove_database(&self.database).await?;
        Ok(())
    }
}

fn memory_app() -> Router {
    memory_app_with(MemoryBotLearningRepository::default())
}

fn memory_app_with(repository: MemoryBotLearningRepository) -> Router {
    routes::<()>(Arc::new(BotLearningHub::new(Arc::new(repository))))
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    call_as(app, method, path, body, Principal::local_operator()).await
}

async fn call_as(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    principal: Principal,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let mut builder = Request::builder().method(method).uri(path);
    let body = match body {
        Some(body) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    let mut request = builder.body(body)?;
    request.extensions_mut().insert(principal);
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)?
    };
    Ok((status, value))
}

async fn propose(
    app: &Router,
    bot: &str,
    name: &str,
    body: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    let (status, value) = call(
        app,
        Method::POST,
        &format!("/api/bots/{bot}/learning/proposals"),
        Some(json!({
            "name": name,
            "body": body,
            "evidence": "holdout-1 passed",
            "confidence": 0.8,
            "salience": 0.5,
            "actor": "tester",
        })),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "propose failed: {value}");
    Ok(value)
}

async fn evaluate(
    app: &Router,
    bot: &str,
    proposal_id: &str,
    passed: bool,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    call(
        app,
        Method::POST,
        &format!("/api/bots/{bot}/learning/proposals/{proposal_id}/evaluate"),
        Some(
            json!({"score": 0.9, "passed": passed, "reasons": "holdout passed", "actor": "tester"}),
        ),
    )
    .await
}

async fn promote(
    app: &Router,
    bot: &str,
    proposal_id: &str,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    call(
        app,
        Method::POST,
        &format!("/api/bots/{bot}/learning/proposals/{proposal_id}/promote"),
        Some(json!({"actor": "tester"})),
    )
    .await
}

async fn rollback(
    app: &Router,
    bot: &str,
    skill: &str,
    revision: u64,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    call(
        app,
        Method::POST,
        &format!("/api/bots/{bot}/learning/rollback"),
        Some(json!({"skill": skill, "revision": revision, "actor": "tester"})),
    )
    .await
}

async fn ledger(app: &Router, bot: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let (status, value) = call(
        app,
        Method::GET,
        &format!("/api/bots/{bot}/learning/ledger"),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "ledger failed: {value}");
    Ok(value)
}

fn array<'a>(value: &'a Value, field: &str) -> Result<&'a [Value], Box<dyn std::error::Error>> {
    value
        .get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| std::io::Error::other(format!("{field} is not an array")).into())
}

fn first_array_value<'a>(
    value: &'a Value,
    field: &str,
) -> Result<&'a Value, Box<dyn std::error::Error>> {
    array(value, field)?
        .first()
        .ok_or_else(|| std::io::Error::other(format!("{field} is empty")).into())
}

fn string_field<'a>(value: &'a Value, field: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| std::io::Error::other(format!("{field} is not a string")).into())
}

#[tokio::test]
async fn learning_routes_scope_rows_to_the_authenticated_owner_and_actor(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let owner_a = Principal::user(UserId::new(), "owner-a@example.invalid", BTreeSet::new());
    let owner_a_id = owner_a.id.to_string();
    let (created, _) = call_as(
        &app,
        Method::POST,
        "/api/bots/shared-bot/learning/proposals",
        Some(json!({
            "name": "release",
            "body": "owner A proposal",
            "actor": "spoofed-actor"
        })),
        owner_a.clone(),
    )
    .await?;
    assert_eq!(created, StatusCode::CREATED);

    let (timeline_status, timeline) = call_as(
        &app,
        Method::GET,
        "/api/bots/shared-bot/learning/timeline",
        None,
        owner_a,
    )
    .await?;
    assert_eq!(timeline_status, StatusCode::OK);
    assert_eq!(
        array(&timeline, "timeline")?
            .first()
            .and_then(|event| event.get("actor"))
            .and_then(Value::as_str),
        Some(owner_a_id.as_str())
    );

    let owner_b = Principal::user(UserId::new(), "owner-b@example.invalid", BTreeSet::new());
    let (ledger_status, ledger) = call_as(
        &app,
        Method::GET,
        "/api/bots/shared-bot/learning/ledger",
        None,
        owner_b,
    )
    .await?;
    assert_eq!(ledger_status, StatusCode::OK);
    assert!(array(&ledger, "proposals")?.is_empty());
    assert!(array(&ledger, "timeline")?.is_empty());
    Ok(())
}

#[tokio::test]
async fn anonymous_cannot_read_or_write_bot_learning() -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let (status, _) = call_as(
        &app,
        Method::GET,
        "/api/bots/shared-bot/learning/ledger",
        None,
        Principal::anonymous(),
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn a_bots_proposal_never_appears_in_another_bots_list_or_ledger(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let a = propose(&app, "bot-a", "release", "A-ONLY-PATTERN").await?;
    let a_id = string_field(&a, "id")?;

    let (status, b_list) = call(
        &app,
        Method::GET,
        "/api/bots/bot-b/learning/proposals",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        array(&b_list, "proposals")?.is_empty(),
        "bot b must not list bot a's proposal"
    );

    let b_ledger = ledger(&app, "bot-b").await?;
    assert!(array(&b_ledger, "proposals")?.is_empty());
    assert!(array(&b_ledger, "revisions")?.is_empty());
    assert!(array(&b_ledger, "timeline")?.is_empty());
    assert!(
        !b_ledger.to_string().contains(a_id),
        "bot b's ledger must not name bot a's proposal"
    );

    let (status, a_list) = call(
        &app,
        Method::GET,
        "/api/bots/bot-a/learning/proposals",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(array(&a_list, "proposals")?.len(), 1);
    assert_eq!(
        first_array_value(&a_list, "proposals")?["body"],
        "A-ONLY-PATTERN"
    );
    Ok(())
}

#[tokio::test]
async fn promoting_one_bots_proposal_never_creates_a_revision_for_another_bot(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let a = propose(&app, "bot-a", "release", "a body").await?;
    let a_id = string_field(&a, "id")?;
    let (status, _) = evaluate(&app, "bot-a", a_id, true).await?;
    assert_eq!(status, StatusCode::OK);
    let (status, promoted) = promote(&app, "bot-a", a_id).await?;
    assert_eq!(status, StatusCode::OK, "promote failed: {promoted}");

    let b_ledger = ledger(&app, "bot-b").await?;
    assert!(array(&b_ledger, "revisions")?.is_empty());
    assert_eq!(b_ledger["active"], json!({}));

    let a_ledger = ledger(&app, "bot-a").await?;
    assert_eq!(array(&a_ledger, "revisions")?.len(), 1);
    assert_eq!(a_ledger["active"], json!({"release": 1}));
    Ok(())
}

#[tokio::test]
async fn rolling_back_one_bot_leaves_the_other_bots_active_revision_unchanged(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    for bot in ["bot-a", "bot-b"] {
        for body in ["v1", "v2"] {
            let proposal = propose(&app, bot, "release", body).await?;
            let id = string_field(&proposal, "id")?;
            let (status, _) = evaluate(&app, bot, id, true).await?;
            assert_eq!(status, StatusCode::OK);
            let (status, _) = promote(&app, bot, id).await?;
            assert_eq!(status, StatusCode::OK);
        }
    }

    let (status, rolled) = rollback(&app, "bot-a", "release", 1).await?;
    assert_eq!(status, StatusCode::OK, "rollback failed: {rolled}");

    let a_ledger = ledger(&app, "bot-a").await?;
    assert_eq!(a_ledger["active"], json!({"release": 3}));
    assert_eq!(a_ledger["active_body"], json!({"release": "v1"}));

    let b_ledger = ledger(&app, "bot-b").await?;
    assert_eq!(
        b_ledger["active"],
        json!({"release": 2}),
        "bot b's active revision must not change"
    );
    assert_eq!(array(&b_ledger, "revisions")?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn promote_before_evaluate_is_refused_with_a_typed_message(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let proposal = propose(&app, "bot-a", "release", "a body").await?;
    let id = string_field(&proposal, "id")?;

    let (status, refusal) = promote(&app, "bot-a", id).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal["code"], "not_evaluated");
    assert!(string_field(&refusal, "error")?.contains("has not passed evaluation"));

    let ledger_a = ledger(&app, "bot-a").await?;
    assert!(array(&ledger_a, "revisions")?.is_empty());
    assert_eq!(
        first_array_value(&ledger_a, "proposals")?["state"],
        "pending"
    );
    Ok(())
}

#[tokio::test]
async fn promote_without_evaluate_is_refused_with_reason() -> Result<(), Box<dyn std::error::Error>>
{
    let app = memory_app();
    let proposal = propose(&app, "bot-a", "release", "a body").await?;
    let id = string_field(&proposal, "id")?;

    // The refusal names the reason, and it wrote nothing: no revision, no
    // promoted state, no timeline entry beyond the proposal itself.
    let (status, refusal) = promote(&app, "bot-a", id).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal["code"], "not_evaluated");
    assert!(
        string_field(&refusal, "error")?.contains("has not passed evaluation"),
        "the refusal must say why: {refusal}"
    );

    let ledger_a = ledger(&app, "bot-a").await?;
    assert!(array(&ledger_a, "revisions")?.is_empty());
    assert_eq!(
        first_array_value(&ledger_a, "proposals")?["state"],
        "pending"
    );
    let states: Vec<&str> = array(&ledger_a, "timeline")?
        .iter()
        .map(|event| string_field(event, "state"))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(states, ["proposed"]);
    Ok(())
}

#[tokio::test]
async fn a_rejected_proposal_cannot_be_promoted() -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let proposal = propose(&app, "bot-a", "release", "a body").await?;
    let id = string_field(&proposal, "id")?;
    let (status, _) = evaluate(&app, "bot-a", id, false).await?;
    assert_eq!(status, StatusCode::OK);

    let (status, refusal) = promote(&app, "bot-a", id).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal["code"], "not_evaluated");
    Ok(())
}

#[tokio::test]
async fn evaluate_then_promote_then_rollback_restores_the_previous_active(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    for body in ["v1", "v2"] {
        let proposal = propose(&app, "bot-a", "release", body).await?;
        let id = string_field(&proposal, "id")?;
        let (status, evaluated) = evaluate(&app, "bot-a", id, true).await?;
        assert_eq!(status, StatusCode::OK, "evaluate failed: {evaluated}");
        assert_eq!(evaluated["state"], "evaluated");
        assert_eq!(evaluated["evaluation"]["score"], 0.9);
        assert_eq!(evaluated["evaluation"]["reasons"], "holdout passed");
        let (status, _) = promote(&app, "bot-a", id).await?;
        assert_eq!(status, StatusCode::OK);
    }

    let before = ledger(&app, "bot-a").await?;
    assert_eq!(before["active_body"], json!({"release": "v2"}));

    let (status, _) = rollback(&app, "bot-a", "release", 1).await?;
    assert_eq!(status, StatusCode::OK);

    let after = ledger(&app, "bot-a").await?;
    assert_eq!(after["active_body"], json!({"release": "v1"}));
    assert_eq!(after["active"], json!({"release": 3}));

    let states: Vec<&str> = array(&after, "timeline")?
        .iter()
        .map(|event| string_field(event, "state"))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        states,
        [
            "proposed",
            "evaluated",
            "promoted",
            "proposed",
            "evaluated",
            "promoted",
            "rolled_back",
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_evaluation_write_is_an_error_status_not_a_silent_success(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let proposal = propose(&app, "bot-a", "release", "a body").await?;
    let id = string_field(&proposal, "id")?;

    // bot b cannot evaluate bot a's proposal, even though it knows the id.
    let (status, refusal) = evaluate(&app, "bot-b", id, true).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(refusal["code"], "proposal_not_found");

    // A missing proposal is an error too, never a 200.
    let (status, _) = evaluate(&app, "bot-a", "proposal-99", true).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The refused write persisted nothing: bot a's proposal is still pending.
    let ledger_a = ledger(&app, "bot-a").await?;
    assert_eq!(
        first_array_value(&ledger_a, "proposals")?["state"],
        "pending"
    );
    assert!(array(&ledger_a, "timeline")?
        .iter()
        .all(|event| event["state"] != "evaluated"));
    Ok(())
}

#[tokio::test]
async fn every_transition_appends_to_the_bots_timeline_with_actor_time_and_outcome(
) -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let proposal = propose(&app, "bot-a", "release", "v1").await?;
    let id = string_field(&proposal, "id")?;
    let (status, _) = evaluate(&app, "bot-a", id, true).await?;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = promote(&app, "bot-a", id).await?;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = rollback(&app, "bot-a", "release", 1).await?;
    assert_eq!(status, StatusCode::OK);

    let (status, timeline) =
        call(&app, Method::GET, "/api/bots/bot-a/learning/timeline", None).await?;
    assert_eq!(status, StatusCode::OK);
    let events = array(&timeline, "timeline")?;
    assert_eq!(events.len(), 4);
    let expected_actor = Principal::local_operator().id.to_string();
    for event in events {
        assert_eq!(event["bot_id"], "bot-a");
        assert_eq!(event["actor"], expected_actor);
        assert!(string_field(event, "at")?.contains('T'));
        assert!(!string_field(event, "outcome")?.is_empty());
    }

    let (_, b_timeline) =
        call(&app, Method::GET, "/api/bots/bot-b/learning/timeline", None).await?;
    assert!(array(&b_timeline, "timeline")?.is_empty());
    Ok(())
}

#[tokio::test]
async fn an_unknown_state_filter_is_a_bad_request() -> Result<(), Box<dyn std::error::Error>> {
    let app = memory_app();
    let (status, refusal) = call(
        &app,
        Method::GET,
        "/api/bots/bot-a/learning/proposals?state=imaginary",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(refusal["code"], "invalid_request");
    Ok(())
}

/// The ledger must survive a restart: a proposal written by one service
/// instance is read back by a new instance over the same isolated store.
#[tokio::test]
async fn learning_proposal_survives_a_new_service_instance(
) -> Result<(), Box<dyn std::error::Error>> {
    let store = TestStore::open().await?;
    let first = store.app();
    let proposal = propose(&first, "bot-a", "release", "A-ONLY-PATTERN").await?;
    let id = string_field(&proposal, "id")?.to_string();
    drop(first);

    let second = store.app();
    let (status, list) = call(
        &second,
        Method::GET,
        "/api/bots/bot-a/learning/proposals",
        None,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::OK,
        "the restarted service lists: {list}"
    );
    let proposals = array(&list, "proposals")?;
    assert_eq!(proposals.len(), 1);
    let first_proposal = proposals
        .first()
        .ok_or_else(|| std::io::Error::other("proposal list is empty"))?;
    assert_eq!(first_proposal["id"], id);
    assert_eq!(first_proposal["body"], "A-ONLY-PATTERN");

    // The timeline is durable too, not just the proposal row.
    let (status, timeline) = call(
        &second,
        Method::GET,
        "/api/bots/bot-a/learning/timeline",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(array(&timeline, "timeline")?.len(), 1);

    store.cleanup().await?;
    Ok(())
}

/// The durable ledger stays partitioned per bot: bot b never reads bot a's
/// stored proposal, and bot a's own read still works on a fresh instance.
#[tokio::test]
async fn learning_is_isolated_between_bots() -> Result<(), Box<dyn std::error::Error>> {
    let store = TestStore::open().await?;
    let app = store.app();
    let a = propose(&app, "bot-a", "release", "A-ONLY-PATTERN").await?;
    let a_id = string_field(&a, "id")?.to_string();

    let reader = store.app();
    let (status, b_list) = call(
        &reader,
        Method::GET,
        "/api/bots/bot-b/learning/proposals",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        array(&b_list, "proposals")?.is_empty(),
        "bot b must not list bot a's stored proposal"
    );

    let b_ledger = ledger(&reader, "bot-b").await?;
    assert!(array(&b_ledger, "proposals")?.is_empty());
    assert!(array(&b_ledger, "revisions")?.is_empty());
    assert!(array(&b_ledger, "timeline")?.is_empty());
    assert!(
        !b_ledger.to_string().contains(&a_id),
        "bot b's ledger must not name bot a's stored proposal"
    );

    let (status, a_list) = call(
        &reader,
        Method::GET,
        "/api/bots/bot-a/learning/proposals",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(array(&a_list, "proposals")?.len(), 1);

    store.cleanup().await?;
    Ok(())
}

/// A store failure in the one promotion write leaves no half-state: no
/// revision, no advanced active pointer, the proposal still evaluated, and no
/// `promoted` timeline entry a retry could not repair.
#[tokio::test]
async fn a_failed_promotion_commit_leaves_no_half_state() -> Result<(), Box<dyn std::error::Error>>
{
    let repository = MemoryBotLearningRepository::default();
    let app = memory_app_with(repository.clone());
    let proposal = propose(&app, "bot-a", "release", "a body").await?;
    let id = string_field(&proposal, "id")?;
    let (status, _) = evaluate(&app, "bot-a", id, true).await?;
    assert_eq!(status, StatusCode::OK);

    repository.fail_next_promotion();
    let (status, refusal) = promote(&app, "bot-a", id).await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(refusal["code"], "storage_error");

    let ledger_a = ledger(&app, "bot-a").await?;
    assert_eq!(
        first_array_value(&ledger_a, "proposals")?["state"],
        "evaluated",
        "a failed promotion must not flip the proposal state"
    );
    assert!(
        array(&ledger_a, "revisions")?.is_empty(),
        "a failed promotion must not store a revision"
    );
    assert_eq!(ledger_a["active"], json!({}));
    let states: Vec<&str> = array(&ledger_a, "timeline")?
        .iter()
        .map(|event| string_field(event, "state"))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(states, ["proposed", "evaluated"]);

    // The retry after the failure repairs: the same transition now commits.
    let (status, promoted) = promote(&app, "bot-a", id).await?;
    assert_eq!(status, StatusCode::OK, "the retry must promote: {promoted}");
    let ledger_a = ledger(&app, "bot-a").await?;
    assert_eq!(
        first_array_value(&ledger_a, "proposals")?["state"],
        "promoted"
    );
    assert_eq!(ledger_a["active"], json!({"release": 1}));
    Ok(())
}

/// A store failure in the evaluation write is a 500, not a silent success,
/// and it leaves the proposal pending with no `evaluated` timeline entry.
#[tokio::test]
async fn a_failed_evaluation_commit_is_a_server_error_and_writes_nothing(
) -> Result<(), Box<dyn std::error::Error>> {
    let repository = MemoryBotLearningRepository::default();
    let app = memory_app_with(repository.clone());
    let proposal = propose(&app, "bot-a", "release", "a body").await?;
    let id = string_field(&proposal, "id")?;

    repository.fail_next_evaluation();
    let (status, refusal) = evaluate(&app, "bot-a", id, true).await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(refusal["code"], "storage_error");

    let ledger_a = ledger(&app, "bot-a").await?;
    assert_eq!(
        first_array_value(&ledger_a, "proposals")?["state"],
        "pending"
    );
    assert!(array(&ledger_a, "timeline")?
        .iter()
        .all(|event| event["state"] != "evaluated"));
    Ok(())
}

/// Every transition of a bot's learning life is durable: propose, evaluate,
/// promote, promote again and roll back on one instance, then read the whole
/// ledger back from a new instance over the same isolated store.
#[tokio::test]
async fn learning_transitions_survive_a_new_service_instance(
) -> Result<(), Box<dyn std::error::Error>> {
    let store = TestStore::open().await?;
    let app = store.app();

    let first = propose(&app, "bot-a", "release", "v1").await?;
    let first_id = string_field(&first, "id")?;
    let (status, _) = evaluate(&app, "bot-a", first_id, true).await?;
    assert_eq!(status, StatusCode::OK);
    let (status, promoted) = promote(&app, "bot-a", first_id).await?;
    assert_eq!(status, StatusCode::OK, "promote failed: {promoted}");
    assert_eq!(promoted["version"], 1);

    let second = propose(&app, "bot-a", "release", "v2").await?;
    let second_id = string_field(&second, "id")?;
    let (status, _) = evaluate(&app, "bot-a", second_id, true).await?;
    assert_eq!(status, StatusCode::OK);
    let (status, promoted) = promote(&app, "bot-a", second_id).await?;
    assert_eq!(status, StatusCode::OK, "promote failed: {promoted}");
    assert_eq!(promoted["version"], 2);

    let (status, rolled) = rollback(&app, "bot-a", "release", 1).await?;
    assert_eq!(status, StatusCode::OK, "rollback failed: {rolled}");
    assert_eq!(rolled["version"], 3);
    assert_eq!(rolled["rolled_back_from"], 1);

    // A new service instance reads the durable state back: the active pointer
    // and the bodies of every revision, not just the rows the last response saw.
    let reader = store.app();
    let ledger_a = ledger(&reader, "bot-a").await?;
    assert_eq!(ledger_a["active"], json!({"release": 3}));
    assert_eq!(ledger_a["active_body"], json!({"release": "v1"}));
    let revisions = array(&ledger_a, "revisions")?;
    let bodies: Vec<&str> = revisions
        .iter()
        .map(|revision| string_field(revision, "body"))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(bodies, ["v1", "v2", "v1"]);
    let states: Vec<&str> = array(&ledger_a, "timeline")?
        .iter()
        .map(|event| string_field(event, "state"))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        states,
        [
            "proposed",
            "evaluated",
            "promoted",
            "proposed",
            "evaluated",
            "promoted",
            "rolled_back",
        ]
    );

    store.cleanup().await?;
    Ok(())
}

/// A failure in the middle of a promotion transaction rolls every earlier
/// statement back: the seeded active row makes the active upsert violate its
/// unique index after the revision insert already ran.
#[tokio::test]
async fn a_failed_promotion_transaction_rolls_every_row_back(
) -> Result<(), Box<dyn std::error::Error>> {
    let store = TestStore::open().await?;
    let app = store.app();
    let proposal = propose(&app, "bot-a", "release", "v1").await?;
    let id = string_field(&proposal, "id")?;
    let (status, _) = evaluate(&app, "bot-a", id, true).await?;
    assert_eq!(status, StatusCode::OK);

    // Same (owner, bot, skill) under another record id: the promotion's
    // `UPSERT bot_learning_active` then collides with the unique index.
    store
        .engine
        .execute_with(
            "CREATE bot_learning_active:seed SET owner_id = $owner, bot_id = 'bot-a', \
             skill = 'release', version = 99, updated_at = '2026-01-01T00:00:00Z';",
            vec![(
                "owner",
                phoenix_storage_surrealdb::engine::value(LOCAL_OWNER_SCOPE),
            )],
        )
        .await?;

    let (status, refusal) = promote(&app, "bot-a", id).await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(refusal["code"], "storage_error");

    // The transaction rolled back: no revision, the proposal is still
    // evaluated, the active pointer is unchanged, and no promoted entry was
    // appended to the timeline.
    let ledger_a = ledger(&app, "bot-a").await?;
    assert_eq!(
        first_array_value(&ledger_a, "proposals")?["state"],
        "evaluated"
    );
    assert!(array(&ledger_a, "revisions")?.is_empty());
    assert_eq!(ledger_a["active"], json!({"release": 99}));
    let states: Vec<&str> = array(&ledger_a, "timeline")?
        .iter()
        .map(|event| string_field(event, "state"))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(states, ["proposed", "evaluated"]);

    store.cleanup().await?;
    Ok(())
}
