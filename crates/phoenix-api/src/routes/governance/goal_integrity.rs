//! The goal-integrity route: audit a goal's task plan for drift.
//!
//! Decomposition is where goals quietly rot: a task graph accrets work that no longer
//! serves the objective, chains grow past any reasonable depth, and leaves sit in
//! states nothing depends on. The audit measures the plan against the goal it claims
//! to serve and reports what bends — without changing anything.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

#[derive(Deserialize)]
struct AuditRequest {
    goal_id: String,
}

/// The goal-integrity routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/goal-integrity/audit", post(audit))
}

fn error_response(message: String) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": message})),
    )
        .into_response()
}

/// Audit a goal's task plan for drift and over-engineering.
async fn audit(State(state): State<AppState>, Json(request): Json<AuditRequest>) -> Response {
    let goal_id: Result<phoenix_core::GoalId, _> = request.goal_id.parse();
    let Ok(goal_id) = goal_id else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "goal_id is not a valid goal id"})),
        )
            .into_response();
    };
    let goal = match state.store.get_goal(goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => {
            let message = format!("goal `{}` not found", request.goal_id);
            return (StatusCode::NOT_FOUND, Json(json!({"error": message}))).into_response();
        }
        Err(error) => return error_response(error.to_string()),
    };
    let tasks = match state.store.list_tasks_by_goal(goal_id).await {
        Ok(tasks) => tasks,
        Err(error) => return error_response(error.to_string()),
    };

    // Vocabulary overlap between the objective and each task title. A task that
    // shares no word with the objective is not evidence of drift by itself, but a
    // plan where many do is a plan that decomposed into something else.
    let objective_words: std::collections::HashSet<String> = goal
        .title
        .split_whitespace()
        .chain(
            goal.description
                .as_deref()
                .unwrap_or_default()
                .split_whitespace(),
        )
        .filter(|word| word.len() > 3)
        .map(|word| {
            word.trim_matches(|ch: char| !ch.is_alphanumeric())
                .to_lowercase()
        })
        .collect();

    let mut findings: Vec<Value> = Vec::new();
    let mut related = 0usize;
    for task in &tasks {
        let title_words: Vec<String> = task
            .title
            .split_whitespace()
            .filter(|word| word.len() > 3)
            .map(|word| {
                word.trim_matches(|ch: char| !ch.is_alphanumeric())
                    .to_lowercase()
            })
            .collect();
        let overlap = title_words
            .iter()
            .filter(|word| objective_words.contains(*word))
            .count();
        let related_to_objective = !objective_words.is_empty() && overlap > 0;
        if related_to_objective {
            related += 1;
        }
        let is_meta = title_words
            .iter()
            .any(|word| matches!(word.as_str(), "review" | "report" | "summary" | "document"));
        if is_meta && !related_to_objective {
            findings.push(json!({
                "task_id": task.id,
                "title": task.title,
                "finding": "meta-work",
                "detail": "the task produces documentation rather than goal progress",
            }));
        } else if !related_to_objective && !title_words.is_empty() {
            findings.push(json!({
                "task_id": task.id,
                "title": task.title,
                "finding": "unrelated",
                "detail": "the task title shares no vocabulary with the objective",
            }));
        }
        if task.state == "failed" && task.attempts >= task.max_attempts {
            findings.push(json!({
                "task_id": task.id,
                "title": task.title,
                "finding": "exhausted",
                "detail": format!("{} attempts of {} allowed", task.attempts, task.max_attempts),
            }));
        }
    }

    let total = tasks.len();
    let relation_ratio = if total == 0 {
        1.0
    } else {
        related as f64 / total as f64
    };
    if total > 24 {
        findings.push(json!({
            "finding": "over-decomposed",
            "detail": format!("{total} tasks is a large plan; consider merging related leaves"),
        }));
    }
    let verdict = if relation_ratio >= 0.6 && findings.is_empty() {
        "healthy"
    } else if relation_ratio >= 0.4 || findings.len() <= 3 {
        "watch"
    } else {
        "drifted"
    };

    Json(json!({
        "goal_id": request.goal_id,
        "objective": goal.title,
        "tasks_total": total,
        "tasks_related_to_objective": related,
        "relation_ratio": relation_ratio,
        "verdict": verdict,
        "findings": findings,
    }))
    .into_response()
}
