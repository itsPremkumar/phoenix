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
    #[serde(default)]
    pub company_id: Option<String>,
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

/// Resolve the operator owner through the single canonical resolver
/// (`config/owner.json` plus the `PHOENIX_LOCAL_OWNER_SCOPE` override).
///
/// A compile-time owner literal here would silently point at the
/// wrong owner on any install that customises the owner scope (HC-03).
fn local_owner() -> String {
    phoenix_storage_surrealdb::configured_owner()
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
        "version": env!("CARGO_PKG_VERSION"),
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
        .list_projects(&local_owner(), query.status.as_deref())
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
            &local_owner(),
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
    match state.service.get_project(&local_owner(), &project_id).await {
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
        .patch_project(&local_owner(), &project_id, patch)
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
        .archive_project(&local_owner(), &project_id)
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
        .restore_project(&local_owner(), &project_id)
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
        .delete_project(&local_owner(), &project_id)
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
            &local_owner(),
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
        Err(err @ phoenix_core::PhoenixError::Conflict(_)) => (
            StatusCode::CONFLICT,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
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

#[derive(Debug, Deserialize)]
pub struct AssignHomeProjectRequest {
    pub project_id: String,
}

pub async fn get_home_project(
    State(state): State<ProjectsApiState>,
    Path(bot_id): Path<String>,
) -> Response {
    match state
        .service
        .resolve_home_project(&local_owner(), &bot_id)
        .await
    {
        Ok(resolution) => Json(resolution).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn assign_home_project(
    State(state): State<ProjectsApiState>,
    Path(bot_id): Path<String>,
    Json(body): Json<AssignHomeProjectRequest>,
) -> Response {
    match state
        .service
        .assign_home_project(&local_owner(), &bot_id, &body.project_id)
        .await
    {
        Ok(home) => Json(home).into_response(),
        Err(err @ phoenix_core::PhoenixError::NotFound { .. }) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn clear_home_project(
    State(state): State<ProjectsApiState>,
    Path(bot_id): Path<String>,
) -> Response {
    match state.service.clear_home_project(&bot_id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Bot '{bot_id}' has no home project")})),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serializes tests that change or observe the process owner environment.
    /// The storage tests construct their store under this lock too.
    pub(crate) static OWNER_ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn project_handlers_resolve_the_configured_owner() {
        let _guard = OWNER_ENV_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        std::env::set_var("PHOENIX_LOCAL_OWNER_SCOPE", "qa_projects_owner");
        let resolved = local_owner();
        std::env::remove_var("PHOENIX_LOCAL_OWNER_SCOPE");
        assert_eq!(
            resolved, "qa_projects_owner",
            "handlers must use the resolver, not a compile-time owner literal"
        );
    }
}
