//! The capability mesh routes.
//!
//! The mesh records which capability each bot has, how well it performs, and how a piece of
//! work should be routed to a team. A capability is *declared*: recording one narrows what a
//! bot may do and never widens the host's tool policy.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_storage::{CapabilityCompositionRow, CapabilityProfileRow, CapabilityRecordRow};

use crate::AppState;

/// The capability mesh routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/capability-mesh/capability", get(list_capabilities))
        .route(
            "/api/capability-mesh/records",
            get(list_records).post(record),
        )
        .route("/api/capability-mesh/profiles", get(list_profiles))
        .route("/api/capability-mesh/profiles/{bot_name}", get(get_profile))
        .route("/api/capability-mesh/calibration", get(calibration))
        .route("/api/capability-mesh/drift", get(drift))
        .route("/api/capability-mesh/independence", get(independence))
        .route("/api/capability-mesh/memory", get(memory))
        .route("/api/capability-mesh/policy", get(policy))
        .route("/api/capability-mesh/shadow", get(shadow))
        .route("/api/capability-mesh/compose", post_compose())
        .route("/api/capability-mesh/route", post_route())
        .route("/api/capability-mesh/team", post_team())
}

/// Body of `POST /api/capability-mesh/records`.
#[derive(Debug, Deserialize)]
pub struct RecordRequest {
    pub bot_name: String,
    pub capability: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub detail: Option<String>,
}

/// Body of `POST /api/capability-mesh/compose`.
#[derive(Debug, Deserialize)]
pub struct ComposeRequest {
    pub name: String,
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default)]
    pub intent: Option<String>,
}

/// Body of `POST /api/capability-mesh/route`.
#[derive(Debug, Deserialize)]
pub struct RouteRequest {
    pub capability: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Body of `POST /api/capability-mesh/team`.
#[derive(Debug, Deserialize)]
pub struct TeamRequest {
    pub capability: String,
    #[serde(default)]
    pub size: Option<usize>,
}

/// Query for `GET /api/capability-mesh/records`.
#[derive(Debug, Deserialize)]
pub struct RecordsQuery {
    #[serde(default)]
    pub bot: Option<String>,
}

async fn list_capabilities(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let mut catalogue: Vec<String> = records
        .iter()
        .map(|record| record.capability.clone())
        .collect();
    catalogue.sort();
    catalogue.dedup();
    Json(json!({"data": catalogue})).into_response()
}

async fn list_records(
    State(state): State<AppState>,
    Query(query): Query<RecordsQuery>,
) -> Response {
    match state
        .store
        .list_capability_records(query.bot.as_deref())
        .await
    {
        Ok(records) => Json(json!({"data": records.iter().map(record_json).collect::<Vec<_>>()}))
            .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn record(State(state): State<AppState>, Json(body): Json<RecordRequest>) -> Response {
    if body.bot_name.trim().is_empty() || body.capability.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "bot_name and capability must not be empty",
        );
    }
    let status = body.status.clone().unwrap_or_else(|| "observed".into());
    if !matches!(
        status.as_str(),
        "observed" | "assigned" | "shadowed" | "retired"
    ) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "status must be observed, assigned, shadowed or retired",
        );
    }
    let record = CapabilityRecordRow {
        id: format!("cap_{}", uuid::Uuid::now_v7().simple()),
        bot_name: body.bot_name.trim().to_string(),
        capability: body.capability.trim().to_string(),
        status,
        score: body.score.unwrap_or(0.0).clamp(0.0, 1.0),
        samples: 0,
        detail: body.detail.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.store.upsert_capability_record(&record).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(record_json(&record))).into_response()
}

async fn list_profiles(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let mut profiles: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for record in &records {
        if seen.contains(&record.bot_name) {
            continue;
        }
        seen.push(record.bot_name.clone());
        let capabilities = records
            .iter()
            .filter(|entry| entry.bot_name == record.bot_name)
            .map(|entry| {
                json!({
                    "capability": entry.capability,
                    "status": entry.status,
                    "score": entry.score,
                })
            })
            .collect::<Vec<_>>();
        profiles.push(json!({"bot_name": record.bot_name, "capabilities": capabilities}));
    }
    Json(json!({"data": profiles})).into_response()
}

async fn get_profile(State(state): State<AppState>, Path(bot_name): Path<String>) -> Response {
    let records = state
        .store
        .list_capability_records(Some(&bot_name))
        .await
        .unwrap_or_default();
    if records.is_empty() {
        return api_error(StatusCode::NOT_FOUND, "capability profile not found");
    }
    let capabilities = records
        .iter()
        .map(|record| {
            json!({
                "capability": record.capability,
                "status": record.status,
                "score": record.score,
                "samples": record.samples,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({
        "bot_name": bot_name,
        "capabilities": capabilities,
    }))
    .into_response()
}

async fn calibration(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let mut averages: std::collections::BTreeMap<String, (f64, i64)> =
        std::collections::BTreeMap::new();
    for record in &records {
        let entry = averages
            .entry(record.capability.clone())
            .or_insert((0.0, 0));
        entry.0 += record.score;
        entry.1 += 1;
    }
    let data = averages
        .into_iter()
        .map(|(capability, (total, count))| {
            json!({
                "capability": capability,
                "mean_score": if count > 0 { total / count as f64 } else { 0.0 },
                "samples": count,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn drift(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let data = records
        .iter()
        .filter(|record| record.status == "assigned" && record.score < 0.5)
        .map(|record| {
            json!({
                "bot_name": record.bot_name,
                "capability": record.capability,
                "score": record.score,
                "drift": 0.5 - record.score,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn independence(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let mut owners: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for record in &records {
        if record.status == "retired" {
            continue;
        }
        owners
            .entry(record.capability.clone())
            .or_default()
            .push(record.bot_name.clone());
    }
    let data = owners
        .into_iter()
        .map(|(capability, bots)| {
            json!({
                "capability": capability,
                "holders": bots.len(),
                "independent": bots.len() <= 1,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn memory(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let data = records
        .iter()
        .map(|record| {
            json!({
                "bot_name": record.bot_name,
                "capability": record.capability,
                "samples": record.samples,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn policy(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    // A declared capability may only narrow what a bot may do. The policy therefore reports
    // the declared set and never a grant.
    let data = records
        .iter()
        .filter(|record| record.status == "assigned")
        .map(|record| {
            json!({
                "bot_name": record.bot_name,
                "capability": record.capability,
                "effect": "narrow",
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data, "grants": false})).into_response()
}

async fn shadow(State(state): State<AppState>) -> Response {
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let data = records
        .iter()
        .filter(|record| record.status == "shadowed")
        .map(|record| {
            json!({
                "bot_name": record.bot_name,
                "capability": record.capability,
                "score": record.score,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

fn post_compose() -> axum::routing::MethodRouter<AppState> {
    axum::routing::post(compose)
}

fn post_route() -> axum::routing::MethodRouter<AppState> {
    axum::routing::post(route)
}

fn post_team() -> axum::routing::MethodRouter<AppState> {
    axum::routing::post(team)
}

async fn compose(State(state): State<AppState>, Json(body): Json<ComposeRequest>) -> Response {
    if body.name.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the composition name must not be empty",
        );
    }
    if body.members.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "a composition must name at least one member",
        );
    }
    let composition = CapabilityCompositionRow {
        id: format!("cmp_{}", uuid::Uuid::now_v7().simple()),
        name: body.name.trim().to_string(),
        members: serde_json::to_string(&body.members).unwrap_or_else(|_| "[]".into()),
        intent: body.intent.clone(),
        state: "active".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state
        .store
        .insert_capability_composition(&composition)
        .await
    {
        let message = error.to_string();
        let status = if message.contains("already exists") {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        return api_error(status, &message);
    }
    (StatusCode::CREATED, Json(composition_json(&composition))).into_response()
}

async fn route(State(state): State<AppState>, Json(body): Json<RouteRequest>) -> Response {
    let limit = body.limit.unwrap_or(5).clamp(1, 50);
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let mut candidates: Vec<&CapabilityRecordRow> = records
        .iter()
        .filter(|record| record.capability == body.capability && record.status != "retired")
        .collect();
    candidates.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let routed = candidates
        .into_iter()
        .take(limit)
        .map(|record| {
            json!({
                "bot_name": record.bot_name,
                "capability": record.capability,
                "score": record.score,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": routed})).into_response()
}

async fn team(State(state): State<AppState>, Json(body): Json<TeamRequest>) -> Response {
    let size = body.size.unwrap_or(3).clamp(1, 20);
    let records = state
        .store
        .list_capability_records(None)
        .await
        .unwrap_or_default();
    let mut candidates: Vec<&CapabilityRecordRow> = records
        .iter()
        .filter(|record| record.capability == body.capability && record.status != "retired")
        .collect();
    candidates.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let members = candidates
        .into_iter()
        .take(size)
        .map(|record| {
            json!({
                "bot_name": record.bot_name,
                "score": record.score,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": members})).into_response()
}

fn record_json(record: &CapabilityRecordRow) -> Value {
    json!({
        "id": record.id,
        "bot_name": record.bot_name,
        "capability": record.capability,
        "status": record.status,
        "score": record.score,
        "samples": record.samples,
        "detail": record.detail,
        "created_at": record.created_at,
        "updated_at": record.updated_at,
    })
}

fn composition_json(composition: &CapabilityCompositionRow) -> Value {
    json!({
        "id": composition.id,
        "name": composition.name,
        "members": serde_json::from_str::<Value>(&composition.members).unwrap_or(json!([])),
        "intent": composition.intent,
        "state": composition.state,
        "created_at": composition.created_at,
    })
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}
