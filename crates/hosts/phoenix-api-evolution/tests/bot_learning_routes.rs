// End-to-end tests for the bot-keyed learning routes.
//
// Every case runs through the real axum router (no handlers called directly),
// with a fresh `BotLearningHub` per test, so one test's ledger never leaks into
// another. The negative case comes first in each test: another bot must never
// see, promote or roll back rows it does not own.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt as _;

use phoenix_api_evolution::evolution::bot_learning::{routes, BotLearningHub};

fn app() -> Router {
    routes::<()>(Arc::new(BotLearningHub::new()))
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    let body = match body {
        Some(body) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).expect("a valid request"))
        .await
        .expect("the router answered");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("a readable body");
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("a JSON body")
    };
    (status, value)
}

async fn propose(app: &Router, bot: &str, name: &str, body: &str) -> Value {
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
    .await;
    assert_eq!(status, StatusCode::CREATED, "propose failed: {value}");
    value
}

async fn evaluate(app: &Router, bot: &str, proposal_id: &str, passed: bool) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        &format!("/api/bots/{bot}/learning/proposals/{proposal_id}/evaluate"),
        Some(json!({"score": 0.9, "passed": passed, "reasons": "holdout passed", "actor": "tester"})),
    )
    .await
}

async fn promote(app: &Router, bot: &str, proposal_id: &str) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        &format!("/api/bots/{bot}/learning/proposals/{proposal_id}/promote"),
        Some(json!({"actor": "tester"})),
    )
    .await
}

async fn rollback(app: &Router, bot: &str, skill: &str, revision: u64) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        &format!("/api/bots/{bot}/learning/rollback"),
        Some(json!({"skill": skill, "revision": revision, "actor": "tester"})),
    )
    .await
}

async fn ledger(app: &Router, bot: &str) -> Value {
    let (status, value) =
        call(app, Method::GET, &format!("/api/bots/{bot}/learning/ledger"), None).await;
    assert_eq!(status, StatusCode::OK, "ledger failed: {value}");
    value
}

fn array<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    value[field].as_array().expect("an array field").as_slice()
}

#[tokio::test]
async fn a_bots_proposal_never_appears_in_another_bots_list_or_ledger() {
    let app = app();
    let a = propose(&app, "bot-a", "release", "A-ONLY-PATTERN").await;
    let a_id = a["id"].as_str().expect("a proposal id");

    let (status, b_list) =
        call(&app, Method::GET, "/api/bots/bot-b/learning/proposals", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        array(&b_list, "proposals").is_empty(),
        "bot b must not list bot a's proposal"
    );

    let b_ledger = ledger(&app, "bot-b").await;
    assert!(array(&b_ledger, "proposals").is_empty());
    assert!(array(&b_ledger, "revisions").is_empty());
    assert!(array(&b_ledger, "timeline").is_empty());
    assert!(
        !b_ledger.to_string().contains(a_id),
        "bot b's ledger must not name bot a's proposal"
    );

    let (status, a_list) =
        call(&app, Method::GET, "/api/bots/bot-a/learning/proposals", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(array(&a_list, "proposals").len(), 1);
    assert_eq!(array(&a_list, "proposals")[0]["body"], "A-ONLY-PATTERN");
}

#[tokio::test]
async fn promoting_one_bots_proposal_never_creates_a_revision_for_another_bot() {
    let app = app();
    let a = propose(&app, "bot-a", "release", "a body").await;
    let a_id = a["id"].as_str().expect("a proposal id");
    let (status, _) = evaluate(&app, "bot-a", a_id, true).await;
    assert_eq!(status, StatusCode::OK);
    let (status, promoted) = promote(&app, "bot-a", a_id).await;
    assert_eq!(status, StatusCode::OK, "promote failed: {promoted}");

    let b_ledger = ledger(&app, "bot-b").await;
    assert!(array(&b_ledger, "revisions").is_empty());
    assert_eq!(b_ledger["active"], json!({}));

    let a_ledger = ledger(&app, "bot-a").await;
    assert_eq!(array(&a_ledger, "revisions").len(), 1);
    assert_eq!(a_ledger["active"], json!({"release": 1}));
}

#[tokio::test]
async fn rolling_back_one_bot_leaves_the_other_bots_active_revision_unchanged() {
    let app = app();
    for bot in ["bot-a", "bot-b"] {
        for body in ["v1", "v2"] {
            let proposal = propose(&app, bot, "release", body).await;
            let id = proposal["id"].as_str().expect("a proposal id");
            let (status, _) = evaluate(&app, bot, id, true).await;
            assert_eq!(status, StatusCode::OK);
            let (status, _) = promote(&app, bot, id).await;
            assert_eq!(status, StatusCode::OK);
        }
    }

    let (status, rolled) = rollback(&app, "bot-a", "release", 1).await;
    assert_eq!(status, StatusCode::OK, "rollback failed: {rolled}");

    let a_ledger = ledger(&app, "bot-a").await;
    assert_eq!(a_ledger["active"], json!({"release": 3}));
    assert_eq!(a_ledger["active_body"], json!({"release": "v1"}));

    let b_ledger = ledger(&app, "bot-b").await;
    assert_eq!(
        b_ledger["active"],
        json!({"release": 2}),
        "bot b's active revision must not change"
    );
    assert_eq!(array(&b_ledger, "revisions").len(), 2);
}

#[tokio::test]
async fn promote_before_evaluate_is_refused_with_a_typed_message() {
    let app = app();
    let proposal = propose(&app, "bot-a", "release", "a body").await;
    let id = proposal["id"].as_str().expect("a proposal id");

    let (status, refusal) = promote(&app, "bot-a", id).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal["code"], "not_evaluated");
    assert!(refusal["error"]
        .as_str()
        .expect("a message")
        .contains("has not passed evaluation"));

    let ledger_a = ledger(&app, "bot-a").await;
    assert!(array(&ledger_a, "revisions").is_empty());
    assert_eq!(array(&ledger_a, "proposals")[0]["state"], "pending");
}

#[tokio::test]
async fn a_rejected_proposal_cannot_be_promoted() {
    let app = app();
    let proposal = propose(&app, "bot-a", "release", "a body").await;
    let id = proposal["id"].as_str().expect("a proposal id");
    let (status, _) = evaluate(&app, "bot-a", id, false).await;
    assert_eq!(status, StatusCode::OK);

    let (status, refusal) = promote(&app, "bot-a", id).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal["code"], "not_evaluated");
}

#[tokio::test]
async fn evaluate_then_promote_then_rollback_restores_the_previous_active() {
    let app = app();
    for body in ["v1", "v2"] {
        let proposal = propose(&app, "bot-a", "release", body).await;
        let id = proposal["id"].as_str().expect("a proposal id");
        let (status, evaluated) = evaluate(&app, "bot-a", id, true).await;
        assert_eq!(status, StatusCode::OK, "evaluate failed: {evaluated}");
        assert_eq!(evaluated["state"], "evaluated");
        assert_eq!(evaluated["evaluation"]["score"], 0.9);
        assert_eq!(evaluated["evaluation"]["reasons"], "holdout passed");
        let (status, _) = promote(&app, "bot-a", id).await;
        assert_eq!(status, StatusCode::OK);
    }

    let before = ledger(&app, "bot-a").await;
    assert_eq!(before["active_body"], json!({"release": "v2"}));

    let (status, _) = rollback(&app, "bot-a", "release", 1).await;
    assert_eq!(status, StatusCode::OK);

    let after = ledger(&app, "bot-a").await;
    assert_eq!(after["active_body"], json!({"release": "v1"}));
    assert_eq!(after["active"], json!({"release": 3}));

    let states: Vec<&str> = array(&after, "timeline")
        .iter()
        .map(|event| event["state"].as_str().expect("a state"))
        .collect();
    assert_eq!(
        states,
        [
            "proposed", "evaluated", "promoted", "proposed", "evaluated", "promoted",
            "rolled_back",
        ]
    );
}

#[tokio::test]
async fn a_failed_evaluation_write_is_an_error_status_not_a_silent_success() {
    let app = app();
    let proposal = propose(&app, "bot-a", "release", "a body").await;
    let id = proposal["id"].as_str().expect("a proposal id");

    // bot b cannot evaluate bot a's proposal, even though it knows the id.
    let (status, refusal) = evaluate(&app, "bot-b", id, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(refusal["code"], "proposal_not_found");

    // A missing proposal is an error too, never a 200.
    let (status, _) = evaluate(&app, "bot-a", "proposal-99", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The refused write persisted nothing: bot a's proposal is still pending.
    let ledger_a = ledger(&app, "bot-a").await;
    assert_eq!(array(&ledger_a, "proposals")[0]["state"], "pending");
    assert!(array(&ledger_a, "timeline")
        .iter()
        .all(|event| event["state"] != "evaluated"));
}

#[tokio::test]
async fn every_transition_appends_to_the_bots_timeline_with_actor_time_and_outcome() {
    let app = app();
    let proposal = propose(&app, "bot-a", "release", "v1").await;
    let id = proposal["id"].as_str().expect("a proposal id");
    let (status, _) = evaluate(&app, "bot-a", id, true).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = promote(&app, "bot-a", id).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = rollback(&app, "bot-a", "release", 1).await;
    assert_eq!(status, StatusCode::OK);

    let (status, timeline) =
        call(&app, Method::GET, "/api/bots/bot-a/learning/timeline", None).await;
    assert_eq!(status, StatusCode::OK);
    let events = array(&timeline, "timeline");
    assert_eq!(events.len(), 4);
    for event in events {
        assert_eq!(event["bot_id"], "bot-a");
        assert_eq!(event["actor"], "tester");
        assert!(event["at"].as_str().expect("a time").contains('T'));
        assert!(!event["outcome"].as_str().expect("an outcome").is_empty());
    }

    let (_, b_timeline) =
        call(&app, Method::GET, "/api/bots/bot-b/learning/timeline", None).await;
    assert!(array(&b_timeline, "timeline").is_empty());
}

#[tokio::test]
async fn an_unknown_state_filter_is_a_bad_request() {
    let app = app();
    let (status, refusal) = call(
        &app,
        Method::GET,
        "/api/bots/bot-a/learning/proposals?state=imaginary",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(refusal["code"], "invalid_request");
}
