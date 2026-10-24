//! Team report routes: the specialist roster and per-swarm team reports.
//!
//! A team is a swarm viewed through its people. The roster answers "who could work
//! this?", the team report answers "who is working it and how far along is it?" —
//! both read the same workforce tables the swarm runtime dispatches against.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::AppState;

/// The team routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/teams/roster", get(roster))
        .route("/api/teams/{swarm_id}", get(team_report))
        .route("/api/teams/{swarm_id}/report.md", get(team_markdown))
        .route("/api/teams/{swarm_id}/roster", get(team_roster))
}

/// The specialist roster for team composition, grouped by role.
async fn roster(State(state): State<AppState>) -> Response {
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return error_response(error.to_string()),
    };
    let mut by_role: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
    for bot in &bots {
        let skills: Vec<String> = serde_json::from_str(&bot.skills).unwrap_or_default();
        by_role.entry(bot.role.clone()).or_default().push(json!({
            "bot_id": bot.id,
            "name": bot.name,
            "display_name": bot.display_name,
            "state": bot.state,
            "paused": bot.paused_at.is_some(),
            "skills": skills,
            "load": bot.max_concurrency,
        }));
    }
    Json(json!({
        "roles": by_role,
        "total": bots.len(),
        "dispatchable": bots
            .iter()
            .filter(|bot| bot.state == "active" && bot.paused_at.is_none())
            .count(),
    }))
    .into_response()
}

fn error_response(message: String) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": message})),
    )
        .into_response()
}

async fn team_payload(state: &AppState, swarm_id: &str) -> Result<Value, String> {
    let swarm = state
        .store
        .get_swarm(swarm_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("swarm `{swarm_id}` not found"))?;
    let members = state
        .store
        .list_swarm_members(swarm_id)
        .await
        .map_err(|error| error.to_string())?;
    let tasks = state
        .store
        .list_swarm_tasks(swarm_id)
        .await
        .map_err(|error| error.to_string())?;
    let mut member_rows = Vec::new();
    for member in &members {
        let bot = state.store.get_bot(&member.bot_id).await.ok().flatten();
        let assigned: usize = tasks
            .iter()
            .filter(|task| task.assigned_bot.as_deref() == Some(member.bot_id.as_str()))
            .count();
        let state_now = tasks
            .iter()
            .filter(|task| task.assigned_bot.as_deref() == Some(member.bot_id.as_str()))
            .filter(|task| task.task.state == "running")
            .count();
        member_rows.push(json!({
            "bot_id": member.bot_id,
            "name": bot.as_ref().map(|bot| bot.name.clone()),
            "role": member.role,
            "member_state": member.state,
            "assigned_tasks": assigned,
            "running_tasks": state_now,
        }));
    }
    let completed = tasks
        .iter()
        .filter(|task| matches!(task.task.state.as_str(), "completed" | "skipped"))
        .count();
    Ok(json!({
        "swarm_id": swarm.id,
        "name": swarm.name,
        "state": swarm.state,
        "strategy": swarm.strategy,
        "goal_id": swarm.goal_id,
        "members": member_rows,
        "task_totals": {
            "total": tasks.len(),
            "completed": completed,
            "failed": tasks.iter().filter(|t| t.task.state == "failed").count(),
            "running": tasks.iter().filter(|t| t.task.state == "running").count(),
        },
    }))
}

/// The team report for one swarm.
async fn team_report(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    match team_payload(&state, &swarm_id).await {
        Ok(report) => Json(report).into_response(),
        Err(message) if message.contains("not found") => {
            (StatusCode::NOT_FOUND, Json(json!({"error": message}))).into_response()
        }
        Err(message) => error_response(message),
    }
}

/// The same report rendered as markdown, for operators who read.
async fn team_markdown(
    State(state): State<AppState>,
    Path(swarm_id): Path<String>,
) -> Response {
    let report = match team_payload(&state, &swarm_id).await {
        Ok(report) => report,
        Err(message) => {
            return (
                StatusCode::NOT_FOUND,
                [(axum::http::header::CONTENT_TYPE, "text/plain")],
                message,
            )
                .into_response()
        }
    };
    let totals = &report["task_totals"];
    let mut markdown = String::new();
    markdown.push_str(&format!(
        "# Team report: {}\n\nState: `{}` · Strategy: `{}`\n\n",
        report["name"].as_str().unwrap_or(&swarm_id),
        report["state"].as_str().unwrap_or_default(),
        report["strategy"].as_str().unwrap_or_default()
    ));
    markdown.push_str(&format!(
        "## Tasks\n\n- total: {}\n- completed: {}\n- failed: {}\n- running: {}\n\n",
        totals["total"], totals["completed"], totals["failed"], totals["running"]
    ));
    markdown.push_str("## Members\n\n");
    for member in report["members"].as_array().cloned().unwrap_or_default() {
        markdown.push_str(&format!(
            "- **{}** ({}) — {} assigned, {} running\n",
            member["name"].as_str().unwrap_or("unnamed"),
            member["role"].as_str().unwrap_or("no role"),
            member["assigned_tasks"],
            member["running_tasks"],
        ));
    }
    (
        [(axum::http::header::CONTENT_TYPE, "text/markdown")],
        markdown,
    )
        .into_response()
}

/// The assigned specialists with their measured load.
async fn team_roster(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    match team_payload(&state, &swarm_id).await {
        Ok(mut report) => {
            let members = report["members"].take();
            Json(json!({"swarm_id": swarm_id, "members": members})).into_response()
        }
        Err(message) if message.contains("not found") => {
            (StatusCode::NOT_FOUND, Json(json!({"error": message}))).into_response()
        }
        Err(message) => error_response(message),
    }
}
