//! The council routes: open review cases and collect reviews.
//!
//! A council case is a question the operator wants several specialist eyes on before
//! it is settled. Opening a case names the subject and the requested reviewers;
//! submitting a review records one reviewer's verdict with a note. The case is closed
//! automatically once every requested reviewer has answered.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The council routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/council/cases", get(list_cases).post(open_case))
        .route("/api/council/cases/{case_id}", get(get_case))
        .route(
            "/api/council/cases/{case_id}/reviews",
            post(submit_review),
        )
}

#[derive(Deserialize)]
struct OpenCaseRequest {
    subject: String,
    question: String,
    reviewers: Vec<String>,
}

#[derive(Deserialize)]
struct ReviewRequest {
    reviewer: String,
    verdict: String,
    note: Option<String>,
}

fn case_closed(case: &Value) -> bool {
    let reviewers = case["reviewers"].as_array().cloned().unwrap_or_default();
    let reviews = case["reviews"].as_array().cloned().unwrap_or_default();
    !reviewers.is_empty()
        && reviewers.iter().all(|reviewer| {
            reviews
                .iter()
                .any(|review| review["reviewer"] == *reviewer)
        })
}

async fn list_cases(State(state): State<AppState>) -> Response {
    let cases = state.council_cases.read().await;
    let rows: Vec<Value> = cases
        .values()
        .map(|case| {
            let mut case = case.clone();
            case["closed"] = Value::Bool(case_closed(&case));
            case
        })
        .collect();
    Json(json!({"cases": rows, "count": rows.len()})).into_response()
}

async fn open_case(
    State(state): State<AppState>,
    Json(request): Json<OpenCaseRequest>,
) -> Response {
    if request.question.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "question must not be empty"})),
        )
            .into_response();
    }
    if request.reviewers.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "at least one reviewer is required"})),
        )
            .into_response();
    }
    let case_id = format!("case_{}", uuid::Uuid::now_v7().simple());
    let case = json!({
        "case_id": case_id,
        "subject": request.subject,
        "question": request.question,
        "reviewers": request.reviewers,
        "reviews": [],
        "created_at": chrono::Utc::now().to_rfc3339(),
    });
    state
        .council_cases
        .write()
        .await
        .insert(case_id.clone(), case.clone());
    (StatusCode::CREATED, Json(case)).into_response()
}

async fn get_case(State(state): State<AppState>, Path(case_id): Path<String>) -> Response {
    let cases = state.council_cases.read().await;
    match cases.get(&case_id) {
        Some(case) => {
            let mut case = case.clone();
            case["closed"] = Value::Bool(case_closed(&case));
            Json(case).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("council case `{case_id}` not found")})),
        )
            .into_response(),
    }
}

async fn submit_review(
    State(state): State<AppState>,
    Path(case_id): Path<String>,
    Json(request): Json<ReviewRequest>,
) -> Response {
    if !matches!(request.verdict.as_str(), "approve" | "reject" | "abstain") {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "verdict must be approve, reject or abstain"})),
        )
            .into_response();
    }
    let mut cases = state.council_cases.write().await;
    let Some(case) = cases.get_mut(&case_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("council case `{case_id}` not found")})),
        )
            .into_response();
    };
    let reviewers = case["reviewers"].as_array().cloned().unwrap_or_default();
    if !reviewers
        .iter()
        .any(|reviewer| reviewer.as_str() == Some(request.reviewer.as_str()))
    {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": format!("`{}` is not a requested reviewer for this case", request.reviewer)
            })),
        )
            .into_response();
    }
    let review = json!({
        "reviewer": request.reviewer,
        "verdict": request.verdict,
        "note": request.note,
        "reviewed_at": chrono::Utc::now().to_rfc3339(),
    });
    case["reviews"]
        .as_array_mut()
        .expect("reviews is always an array")
        .push(review);
    let mut case = case.clone();
    case["closed"] = Value::Bool(case_closed(&case));
    Json(case).into_response()
}

/// The council case registry carried on the app state.
pub(crate) type CouncilRegistry = Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;
