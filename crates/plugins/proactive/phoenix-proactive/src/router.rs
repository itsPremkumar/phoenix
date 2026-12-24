use axum::http::StatusCode;
use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{Duration, Timelike, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::attention::AttentionState;
use crate::authority::ProactiveReadiness;
use crate::engine::{EngineStatus, MetricSnapshot, ProactiveEngine, TickInput};
use crate::evals::{self, ReplayCase, ReplayReport};
use crate::feedback::FeedbackDecision;
use crate::inbox::SuggestionInbox;
use crate::insight::InsightStore;
use crate::mandate::{AutonomyLevel, OperatorMandate};
use crate::policy::ProactiveConfig;
use crate::signal::SignalKind;
use crate::trust::TrustLadder;

#[derive(Clone)]
pub struct ProactiveApiState {
    pub inbox: Arc<SuggestionInbox>,
    pub engine: Option<Arc<ProactiveEngine>>,
    pub readiness: ProactiveReadiness,
    /// Serializes full ticks between the HTTP route and the background loop.
    pub tick_lock: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Deserialize)]
pub struct SnoozeRequest {
    pub minutes: i64,
}

#[derive(Deserialize)]
pub struct MandateEvalRequest {
    pub mandate: OperatorMandate,
    pub action_kind: String,
    pub requested_level: AutonomyLevel,
}

#[derive(Deserialize)]
pub struct AttentionRequest {
    pub state: String,
    #[serde(default)]
    pub focus_depth: f64,
}

#[derive(Deserialize)]
pub struct FeedbackRequest {
    pub kind: String,
    pub decision: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Deserialize)]
pub struct BriefRequest {
    pub kind: String,
}

#[derive(Deserialize)]
pub struct KillSwitchRequest {
    pub engaged: bool,
}

#[derive(Deserialize)]
pub struct ApiTickRequest {
    #[serde(default)]
    pub signals: Vec<crate::signal::Signal>,
    #[serde(default)]
    pub metrics: Option<MetricSnapshot>,
    #[serde(default)]
    pub source_id: Option<String>,
}

pub fn create_router(inbox: Arc<SuggestionInbox>) -> Router {
    create_router_with_engine(inbox, None)
}

pub fn create_router_with_engine(
    inbox: Arc<SuggestionInbox>,
    engine: Option<Arc<ProactiveEngine>>,
) -> Router {
    // Without an explicit readiness report no durable control is known to be
    // enforced, so the mutation routes stay gated instead of assuming one.
    let readiness = ProactiveReadiness::evaluate(None, None, None);
    create_router_with_engine_and_readiness(inbox, engine, readiness)
}

pub fn create_router_with_engine_and_readiness(
    inbox: Arc<SuggestionInbox>,
    engine: Option<Arc<ProactiveEngine>>,
    readiness: ProactiveReadiness,
) -> Router {
    // A standalone router has no background loop to contend with. Callers that
    // own a loop share its lock through `create_router_with_tick_lock`.
    create_router_with_tick_lock(
        inbox,
        engine,
        readiness,
        Arc::new(tokio::sync::Mutex::new(())),
    )
}

pub fn create_router_with_tick_lock(
    inbox: Arc<SuggestionInbox>,
    engine: Option<Arc<ProactiveEngine>>,
    readiness: ProactiveReadiness,
    tick_lock: Arc<tokio::sync::Mutex<()>>,
) -> Router {
    let state = ProactiveApiState {
        inbox,
        engine,
        readiness,
        tick_lock,
    };

    Router::new()
        .route("/inbox", get(list_inbox).post(create_suggestion))
        .route("/inbox/{id}/approve", post(approve_suggestion))
        .route("/inbox/{id}/reject", post(reject_suggestion))
        .route("/inbox/{id}/snooze", post(snooze_suggestion))
        .route("/inbox/{id}/ignore", post(ignore_suggestion))
        .route("/mandates/evaluate", post(evaluate_mandate))
        .route("/config", get(get_config).put(put_config))
        .route("/attention", get(get_attention).post(post_attention))
        .route("/feedback", post(post_feedback))
        .route("/insights", get(get_insights))
        .route("/trust", get(get_trust))
        .route("/predict/{signature}", get(get_prediction))
        .route("/brief", post(post_brief))
        .route("/project/{project_id}/status", post(post_project_status))
        .route("/eval/replay", post(post_eval_replay))
        .route("/status", get(get_status))
        .route("/kill-switch", post(post_kill_switch))
        .route("/tick", post(post_tick))
        .with_state(state)
}

/// The router was built without an engine handle attached.
struct EngineUnavailable;

impl IntoResponse for EngineUnavailable {
    fn into_response(self) -> Response {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "the engine handle is not attached to this router" })),
        )
            .into_response()
    }
}

fn engine_or_503(state: &ProactiveApiState) -> Result<Arc<ProactiveEngine>, EngineUnavailable> {
    state.engine.clone().ok_or(EngineUnavailable)
}

/// Runs one full tick while holding the shared tick lock.
///
/// A tick is a read-modify-write pass over the daily counters, the trust
/// ladder, the attention ledger and the anomaly detector. The background loop
/// and the HTTP route must therefore never run two of them at once, or both
/// can spend the same budget, lose a counter update or learn one anomaly
/// twice.
pub(crate) async fn serialized_tick(
    engine: &ProactiveEngine,
    tick_lock: &tokio::sync::Mutex<()>,
    input: TickInput,
) -> crate::engine::TickReport {
    let _tick = tick_lock.lock().await;
    engine.tick_full(input).await
}

/// A proactive route that cannot enforce approval, deduplication and quiet
/// hours must not act. It reports a typed degraded state instead, so the UI
/// can distinguish "nothing to do" from "this install cannot do it safely".
fn controls_gate(state: &ProactiveApiState) -> Result<(), Box<Response>> {
    if state.readiness.mutation_allowed() {
        return Ok(());
    }
    Err(Box::new(
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": "the proactive route cannot enforce its required controls",
                "code": "proactive_controls_unavailable",
                "readiness": state.readiness.to_json(),
            })),
        )
            .into_response(),
    ))
}

async fn list_inbox(State(state): State<ProactiveApiState>) -> Response {
    let cards = state.inbox.list_pending().await;
    Json(json!(cards)).into_response()
}

async fn create_suggestion(
    State(state): State<ProactiveApiState>,
    Json(card): Json<crate::inbox::SuggestionCard>,
) -> Response {
    if let Err(response) = controls_gate(&state) {
        return *response;
    }
    match state.inbox.push(card).await {
        Ok(crate::inbox::PushOutcome::Stored { card, deduplicated }) => Json(json!({
            "status": "created",
            "deduplicated": deduplicated,
            "card": card,
        }))
        .into_response(),
        Ok(crate::inbox::PushOutcome::Suppressed) => Json(json!({
            "status": "suppressed",
            "reason": "the owner previously dismissed this signal",
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": error, "code": "proactive_store_failed" })),
        )
            .into_response(),
    }
}

async fn approve_suggestion(
    State(state): State<ProactiveApiState>,
    Path(id): Path<String>,
) -> Response {
    if let Err(response) = controls_gate(&state) {
        return *response;
    }
    match state.inbox.approve(&id).await {
        Ok(card) => {
            record_card_decision(&state, &card, FeedbackDecision::Accept).await;
            Json(json!(card)).into_response()
        }
        Err(err) => (StatusCode::NOT_FOUND, Json(json!({ "error": err }))).into_response(),
    }
}

async fn reject_suggestion(
    State(state): State<ProactiveApiState>,
    Path(id): Path<String>,
) -> Response {
    if let Err(response) = controls_gate(&state) {
        return *response;
    }
    let card = state
        .inbox
        .list_all()
        .await
        .into_iter()
        .find(|card| card.id == id);
    match state.inbox.reject(&id).await {
        Ok(()) => {
            if let Some(card) = card {
                record_card_decision(&state, &card, FeedbackDecision::Reject).await;
            }
            Json(json!({ "status": "rejected" })).into_response()
        }
        Err(err) => (StatusCode::NOT_FOUND, Json(json!({ "error": err }))).into_response(),
    }
}

async fn ignore_suggestion(
    State(state): State<ProactiveApiState>,
    Path(id): Path<String>,
) -> Response {
    if let Err(response) = controls_gate(&state) {
        return *response;
    }
    match state
        .inbox
        .decide(&id, crate::inbox::SuggestionStatus::Ignored)
        .await
    {
        Ok(Some(card)) => {
            record_card_decision(&state, &card, FeedbackDecision::Ignore).await;
            Json(json!({ "status": "ignored" })).into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response(),
        Err(err) => (StatusCode::NOT_FOUND, Json(json!({ "error": err }))).into_response(),
    }
}

async fn snooze_suggestion(
    State(state): State<ProactiveApiState>,
    Path(id): Path<String>,
    Json(req): Json<SnoozeRequest>,
) -> Response {
    if let Err(response) = controls_gate(&state) {
        return *response;
    }
    let until = Utc::now() + Duration::minutes(req.minutes.max(1));
    let card = state
        .inbox
        .list_all()
        .await
        .into_iter()
        .find(|card| card.id == id);
    match state.inbox.snooze(&id, until).await {
        Ok(()) => {
            if let Some(card) = card {
                record_card_decision(&state, &card, FeedbackDecision::Snooze).await;
            }
            Json(json!({ "snoozed_until": until })).into_response()
        }
        Err(err) => (StatusCode::NOT_FOUND, Json(json!({ "error": err }))).into_response(),
    }
}

async fn record_card_decision(
    state: &ProactiveApiState,
    card: &crate::inbox::SuggestionCard,
    decision: FeedbackDecision,
) {
    let Some(engine) = state.engine.as_ref() else {
        return;
    };
    let kind = card
        .signal_kind
        .as_deref()
        .and_then(SignalKind::parse)
        .unwrap_or(SignalKind::Custom);
    engine.record_feedback(kind, decision, &card.title).await;
}

async fn evaluate_mandate(Json(req): Json<MandateEvalRequest>) -> Response {
    match req
        .mandate
        .authorizes(&req.action_kind, req.requested_level)
    {
        Ok(()) => Json(json!({ "authorized": true })).into_response(),
        Err(reason) => (
            StatusCode::FORBIDDEN,
            Json(json!({ "authorized": false, "reason": reason })),
        )
            .into_response(),
    }
}

async fn get_config(State(state): State<ProactiveApiState>) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let config = engine.config_handle().read().await.clone();
            Json(json!(config)).into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn put_config(
    State(state): State<ProactiveApiState>,
    Json(mut config): Json<ProactiveConfig>,
) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let handle = engine.config_handle();
            let mut guard = handle.write().await;
            if config.policy_version <= guard.policy_version {
                config.policy_version = guard.policy_version.saturating_add(1);
            }
            *guard = config.clone();
            drop(guard);
            Json(json!({ "status": "updated", "config": config })).into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn get_attention(State(state): State<ProactiveApiState>) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let attention = engine.attention().await;
            Json(json!({
                "state": attention.state.as_str(),
                "focus_depth": attention.focus_depth,
            }))
            .into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn post_attention(
    State(state): State<ProactiveApiState>,
    Json(req): Json<AttentionRequest>,
) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let Some(parsed) = AttentionState::parse(&req.state) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("unknown attention state `{}`", req.state) })),
                )
                    .into_response();
            };
            engine.set_attention(parsed, req.focus_depth).await;
            Json(json!({ "state": parsed.as_str(), "focus_depth": req.focus_depth }))
                .into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn post_feedback(
    State(state): State<ProactiveApiState>,
    Json(req): Json<FeedbackRequest>,
) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let (Some(kind), Some(decision)) = (
                SignalKind::parse(&req.kind),
                FeedbackDecision::parse(&req.decision),
            ) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "kind and decision must be valid wire names" })),
                )
                    .into_response();
            };
            engine.record_feedback(kind, decision, &req.title).await;
            Json(json!({ "recorded": true })).into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn get_insights(State(state): State<ProactiveApiState>) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let store: InsightStore = engine.insights_snapshot().await;
            let now = Utc::now();
            let insights: Vec<Value> = store
                .live(now)
                .iter()
                .map(|insight| {
                    json!({
                        "id": insight.id,
                        "kind": insight.kind.as_str(),
                        "subject": insight.subject,
                        "statement": insight.statement,
                        "confidence": insight.confidence,
                        "support": insight.support,
                    })
                })
                .collect();
            Json(json!({ "insights": insights, "count": insights.len() })).into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn get_trust(State(state): State<ProactiveApiState>) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let trust: TrustLadder = engine.trust_snapshot().await;
            Json(json!({
                "levels": trust.levels(),
                "events": trust.events(),
            }))
            .into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn get_prediction(
    State(state): State<ProactiveApiState>,
    Path(signature): Path<String>,
) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let habits = engine.habits_snapshot().await;
            let hour = chrono::Local::now().hour();
            Json(json!({
                "signature": signature,
                "strength": habits.strength(&signature),
                "preferred_hour": habits.preferred_hour(&signature),
                "moment_score": habits.moment_score(&signature, hour),
                "next_expected": habits.next_expected_hour(&signature, hour),
            }))
            .into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn post_brief(
    State(state): State<ProactiveApiState>,
    Json(req): Json<BriefRequest>,
) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let Some(kind) = crate::brief::BriefKind::parse(&req.kind) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("unknown brief kind `{}`", req.kind) })),
                )
                    .into_response();
            };
            let brief = engine
                .generate_brief(kind, &MetricSnapshot::default())
                .await;
            Json(json!(brief)).into_response()
        }
        Err(response) => response.into_response(),
    }
}

fn board_unavailable(error: String) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": error, "code": "proactive_board_unavailable" })),
    )
        .into_response()
}

fn cards_for_project(
    cards: impl IntoIterator<Item = crate::board::BoardCard>,
    project_id: &str,
) -> Vec<crate::board::BoardCard> {
    cards
        .into_iter()
        .filter(|card| {
            card.project_id
                .as_deref()
                .is_some_and(|owner| owner == project_id)
                || (card.project_id.is_none() && card.board_id == format!("project:{project_id}"))
        })
        .collect()
}

async fn post_project_status(
    State(state): State<ProactiveApiState>,
    Path(project_id): Path<String>,
) -> Response {
    let engine = match engine_or_503(&state) {
        Ok(engine) => engine,
        Err(response) => return response.into_response(),
    };
    let cards = if let Some(source) = engine.board_source_handle().await {
        let board_id = source.board_for_project(&project_id);
        match source.snapshot(&board_id).await {
            Ok(snapshot) => cards_for_project(snapshot.cards, &project_id),
            Err(error) => {
                return board_unavailable(format!(
                    "board source unavailable for project `{project_id}`: {error}"
                ));
            }
        }
    } else {
        let snapshots = engine.board_snapshots().await;
        if snapshots.is_empty() {
            return board_unavailable(format!(
                "no board source or snapshot is available for project `{project_id}`"
            ));
        }
        cards_for_project(
            snapshots.into_iter().flat_map(|snapshot| snapshot.cards),
            &project_id,
        )
    };
    if cards.is_empty() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": format!("no cards found for project `{project_id}`"),
                "code": "proactive_project_not_found",
            })),
        )
            .into_response();
    }
    let brief = crate::brief_project::render(&crate::brief_project::ProjectBriefInputs {
        mode: crate::brief_project::ProjectBriefMode::Status,
        project_id: project_id.clone(),
        project_name: project_id.clone(),
        cards,
        risks: Vec::new(),
        now: Utc::now(),
    });
    Json(json!(brief)).into_response()
}

async fn post_eval_replay(
    State(state): State<ProactiveApiState>,
    Json(cases): Json<Vec<ReplayCase>>,
) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let config = engine.config_handle().read().await.clone();
            let sensitivity = engine.sensitivity_handle().read().await.clone();
            let now = chrono::Local::now();
            let report: ReplayReport = evals::replay(&cases, &config, &sensitivity, now);
            Json(json!({
                "report": report,
                "precision": report.precision(),
                "recall": report.recall(),
                "f1": report.f1(),
                "false_alarm_rate": report.false_alarm_rate(),
                "accuracy": report.accuracy(),
                "cases": cases.len(),
            }))
            .into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn get_status(State(state): State<ProactiveApiState>) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            let status: EngineStatus = engine.status().await;
            Json(json!({
                "engine": status,
                "kill_switch_engaged": engine.kill_switch_engaged(),
                "pending_cards": engine.inbox_handle().pending_count().await,
            }))
            .into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn post_kill_switch(
    State(state): State<ProactiveApiState>,
    Json(req): Json<KillSwitchRequest>,
) -> Response {
    match engine_or_503(&state) {
        Ok(engine) => {
            engine.set_kill_switch(req.engaged);
            Json(json!({ "kill_switch_engaged": engine.kill_switch_engaged() })).into_response()
        }
        Err(response) => response.into_response(),
    }
}

async fn post_tick(
    State(state): State<ProactiveApiState>,
    Json(req): Json<ApiTickRequest>,
) -> Response {
    if let Err(response) = controls_gate(&state) {
        return *response;
    }
    match engine_or_503(&state) {
        Ok(engine) => {
            let report = serialized_tick(
                &engine,
                &state.tick_lock,
                TickInput {
                    signals: req.signals,
                    metrics: req.metrics.unwrap_or_default(),
                    source_id: req.source_id,
                },
            )
            .await;
            Json(json!(report)).into_response()
        }
        Err(response) => response.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(readiness: ProactiveReadiness) -> ProactiveApiState {
        ProactiveApiState {
            inbox: Arc::new(SuggestionInbox::new()),
            engine: None,
            readiness,
            tick_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    #[test]
    fn mutation_routes_are_gated_when_controls_are_missing() {
        let state = state(ProactiveReadiness::evaluate(None, None, None));
        let response = controls_gate(&state).expect_err("gate must deny without a repository");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[test]
    fn reads_are_not_gated_but_an_unresolved_scope_still_blocks_mutations() {
        let state = state(ProactiveReadiness::evaluate(
            None,
            Some("owner-a"),
            Some("workspace-a"),
        ));
        assert!(controls_gate(&state).is_err());
        assert_eq!(state.readiness.state(), "unavailable");
    }

    fn ready_state_with_engine() -> ProactiveApiState {
        let repository: Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository> =
            Arc::new(crate::test_support::FakeCandidateRepository::new());
        let readiness =
            ProactiveReadiness::evaluate(Some(&repository), Some("owner-a"), Some("workspace-a"));
        assert!(readiness.mutation_allowed());
        let inbox = Arc::new(SuggestionInbox::new());
        let engine = Arc::new(ProactiveEngine::new(
            Arc::clone(&inbox),
            Arc::new(tokio::sync::RwLock::new(ProactiveConfig::default())),
            Arc::new(tokio::sync::RwLock::new(
                crate::feedback::SensitivityModel::default(),
            )),
        ));
        ProactiveApiState {
            inbox,
            engine: Some(engine),
            readiness,
            tick_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    fn project_card(id: &str, project_id: &str, status: &str) -> crate::board::BoardCard {
        crate::board::BoardCard {
            id: id.to_string(),
            board_id: format!("project:{project_id}"),
            title: format!("Card {id}"),
            status: status.to_string(),
            assignee: None,
            priority: "medium".to_string(),
            project_id: Some(project_id.to_string()),
            company_id: None,
            dependencies: Vec::new(),
            deadline: None,
            blocked_reason: None,
            evidence: None,
            progress: None,
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
        }
    }

    fn engine_router() -> (Router, Arc<ProactiveEngine>) {
        let inbox = Arc::new(SuggestionInbox::new());
        let engine = Arc::new(ProactiveEngine::new(
            Arc::clone(&inbox),
            Arc::new(tokio::sync::RwLock::new(ProactiveConfig::default())),
            Arc::new(tokio::sync::RwLock::new(
                crate::feedback::SensitivityModel::default(),
            )),
        ));
        let router = create_router_with_engine(inbox, Some(Arc::clone(&engine)));
        (router, engine)
    }

    async fn post_project_status(router: Router, project_id: &str) -> (StatusCode, Value) {
        use axum::body::{to_bytes, Body};
        use axum::http::Request;
        use tower::ServiceExt;

        let request = Request::builder()
            .method("POST")
            .uri(format!("/project/{project_id}/status"))
            .body(Body::empty())
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, body)
    }

    #[tokio::test]
    async fn project_status_requires_an_active_engine_and_returns_the_rendered_brief() {
        let router = create_router(Arc::new(SuggestionInbox::new()));
        let (status, body) = post_project_status(router, "p1").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().is_some_and(|e| e.contains("engine")));

        let (router, engine) = engine_router();
        engine
            .set_board_source(Some(Arc::new(crate::FakeBoardSource::new(vec![
                project_card("c1", "p1", "in_progress"),
            ]))))
            .await;
        let (status, body) = post_project_status(router.clone(), "p1").await;
        assert_eq!(status, StatusCode::OK);
        let brief: crate::brief::Brief = serde_json::from_value(body).unwrap();
        assert_eq!(brief.kind, crate::brief::BriefKind::Project);
        assert!(
            brief.text.contains("## Project status - p1"),
            "{}",
            brief.text
        );
        assert!(brief.text.contains("### Summary"));

        let (status, body) = post_project_status(router, "missing").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body["error"]
            .as_str()
            .is_some_and(|e| e.contains("missing")));
    }

    #[tokio::test]
    async fn project_status_without_a_board_source_or_snapshot_is_unavailable() {
        let (router, _engine) = engine_router();
        let (status, body) = post_project_status(router, "p1").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().is_some_and(|e| e.contains("board")));
    }

    #[tokio::test]
    async fn an_http_tick_waits_for_the_shared_tick_lock() {
        let state = ready_state_with_engine();
        let held = state.tick_lock.lock().await;
        let handle = tokio::spawn(post_tick(
            State(state.clone()),
            Json(ApiTickRequest {
                signals: Vec::new(),
                metrics: None,
                source_id: None,
            }),
        ));
        tokio::task::yield_now().await;
        assert!(
            !handle.is_finished(),
            "a tick must not run while the shared tick lock is held"
        );
        drop(held);
        let response = handle.await.expect("the tick completes");
        assert_eq!(response.status(), StatusCode::OK);
    }
}
