//! HTTP API handlers for Projects plugin.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::services::{ProjectPatch, ProjectService};

#[derive(Clone)]
pub struct ProjectsApiState {
    pub service: Arc<ProjectService>,
}

#[derive(Debug, Deserialize)]
pub struct ListProjectsQuery {
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub presentation: Option<serde_json::Value>,
    /// The company that owns the project, when one does.
    #[serde(default)]
    pub company_id: Option<String>,
    /// The folder the project's work lives in on this machine.
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct JoinRequest {
    pub bot_name: String,
    #[serde(default = "default_role")]
    pub role_in_project: String,
}

fn default_role() -> String {
    "worker".to_string()
}

#[derive(Debug, Deserialize)]
pub struct LeaveRequest {
    pub bot_name: String,
}

#[derive(Debug, Deserialize)]
pub struct HeartbeatRequest {
    pub bot_name: String,
    pub status: Option<String>,
    pub current_task_id: Option<String>,
    pub blocked_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateDecisionRequest {
    pub title: String,
    pub decision: String,
    #[serde(default = "default_proposed_by")]
    pub proposed_by: String,
}

fn default_proposed_by() -> String {
    "operator".to_string()
}

#[derive(Debug, Deserialize)]
pub struct LockRequest {
    pub resource: String,
    pub holder: String,
}

pub async fn get_plugin_info() -> Response {
    Json(json!({
        "plugin": "phoenix.projects.core",
        "version": "0.1.0",
        "status": "active",
        "capabilities": [
            "projects.manage",
            "projects.membership",
            "projects.crew",
            "projects.decisions",
            "projects.goals",
            "projects.locks",
            "projects.events",
            "projects.approvals"
        ]
    }))
    .into_response()
}

pub async fn list_projects(
    State(state): State<ProjectsApiState>,
    Query(query): Query<ListProjectsQuery>,
) -> Response {
    match state
        .service
        .list_projects("local-user", query.status.as_deref())
        .await
    {
        Ok(projects) => Json(json!({
            "projects": projects,
            "count": projects.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn create_project(
    State(state): State<ProjectsApiState>,
    Json(body): Json<CreateProjectRequest>,
) -> Response {
    match state
        .service
        .create_project_in(
            "local-user",
            &body.name,
            &body.instructions,
            body.presentation,
            body.company_id.as_deref(),
            body.folder.as_deref(),
        )
        .await
    {
        Ok(project) => (StatusCode::CREATED, Json(project)).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn get_project(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state.service.get_project("local-user", &project_id).await {
        Ok(project) => Json(project).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Project '{project_id}' not found")})),
        )
            .into_response(),
    }
}

pub async fn patch_project(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
    Json(patch): Json<ProjectPatch>,
) -> Response {
    match state
        .service
        .patch_project("local-user", &project_id, patch)
        .await
    {
        Ok(project) => Json(project).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Project '{project_id}' not found")})),
        )
            .into_response(),
    }
}

pub async fn archive_project(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state
        .service
        .archive_project("local-user", &project_id)
        .await
    {
        Ok(project) => Json(project).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Project '{project_id}' not found")})),
        )
            .into_response(),
    }
}

pub async fn restore_project(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state
        .service
        .restore_project("local-user", &project_id)
        .await
    {
        Ok(project) => Json(project).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Project '{project_id}' not found")})),
        )
            .into_response(),
    }
}

pub async fn delete_project(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state
        .service
        .delete_project("local-user", &project_id)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) | Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Project '{project_id}' not found")})),
        )
            .into_response(),
    }
}

pub async fn join_project(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
    Json(body): Json<JoinRequest>,
) -> Response {
    match state
        .service
        .join(
            "local-user",
            &project_id,
            &body.bot_name,
            &body.role_in_project,
        )
        .await
    {
        Ok(member) => Json(member).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn leave_project(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
    Json(body): Json<LeaveRequest>,
) -> Response {
    match state.service.leave(&project_id, &body.bot_name).await {
        Ok(true) => Json(json!({"left": true})).into_response(),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Member not found"})),
        )
            .into_response(),
    }
}

pub async fn heartbeat(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
    Json(body): Json<HeartbeatRequest>,
) -> Response {
    match state
        .service
        .heartbeat(
            &project_id,
            &body.bot_name,
            body.status.as_deref(),
            body.current_task_id,
            body.blocked_reason,
        )
        .await
    {
        Ok(member) => Json(member).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Membership not found; join the project first"})),
        )
            .into_response(),
    }
}

pub async fn list_members(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state.service.list_members(&project_id).await {
        Ok(members) => Json(json!({"members": members, "count": members.len()})).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_decisions(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state.service.list_decisions(&project_id).await {
        Ok(decisions) => {
            Json(json!({"decisions": decisions, "count": decisions.len()})).into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn create_decision(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
    Json(body): Json<CreateDecisionRequest>,
) -> Response {
    match state
        .service
        .create_decision(&project_id, &body.title, &body.decision, &body.proposed_by)
        .await
    {
        Ok(decision) => (StatusCode::CREATED, Json(decision)).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_events(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state.service.list_events(&project_id, 100).await {
        Ok(events) => Json(json!({"events": events, "count": events.len()})).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_locks(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
) -> Response {
    match state.service.list_locks(&project_id).await {
        Ok(locks) => Json(json!({"locks": locks, "count": locks.len()})).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn acquire_lock(
    State(state): State<ProjectsApiState>,
    Path(project_id): Path<String>,
    Json(body): Json<LockRequest>,
) -> Response {
    match state
        .service
        .acquire_lock(&project_id, &body.resource, &body.holder)
        .await
    {
        Ok(lock) => (StatusCode::CREATED, Json(lock)).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn release_lock(
    State(state): State<ProjectsApiState>,
    Path((project_id, lock_id)): Path<(String, String)>,
) -> Response {
    match state
        .service
        .release_lock(&project_id, &lock_id, "operator")
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Lock not found"})),
        )
            .into_response(),
    }
}
