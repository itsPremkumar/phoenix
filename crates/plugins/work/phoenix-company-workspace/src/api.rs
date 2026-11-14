//! HTTP surface for the workspace.
//!
//! The router is contributed through the host's route seam; it owns no listener
//! and no authentication policy of its own. Path segments keep the company in
//! every URL so a handler can never read across tenants by omission.

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use phoenix_kanban::CardStatus;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    AutomationRule, CompanyBundle, CompanyPatch, CompanyPolicy, CompanyWorkspace, Member, NewCard,
    NewProject, ProvisionRequest, WorkspaceError,
};

/// Why an HTTP call failed.
pub struct ApiError(pub WorkspaceError);

impl From<WorkspaceError> for ApiError {
    fn from(error: WorkspaceError) -> Self {
        Self(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            WorkspaceError::UnknownCompany(_)
            | WorkspaceError::UnknownBot(_)
            | WorkspaceError::UnknownProject(_)
            | WorkspaceError::UnknownRoom(_)
            | WorkspaceError::UnknownCard(_)
            | WorkspaceError::UnknownMember(_)
            | WorkspaceError::UnknownRule(_) => StatusCode::NOT_FOUND,
            WorkspaceError::DuplicateCompany(_)
            | WorkspaceError::WipLimit { .. }
            | WorkspaceError::Blocked { .. } => StatusCode::CONFLICT,
            WorkspaceError::ForeignResource { .. } | WorkspaceError::Denied { .. } => {
                StatusCode::FORBIDDEN
            }
            WorkspaceError::Invalid(_) => StatusCode::BAD_REQUEST,
            WorkspaceError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, Json(json!({"error": self.0.to_string()}))).into_response()
    }
}

#[derive(Clone)]
struct ApiState {
    workspace: Arc<CompanyWorkspace>,
}

#[derive(Debug, Deserialize)]
struct BoardQuery {
    #[serde(default)]
    project: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MoveRequest {
    status: String,
}

#[derive(Debug, Deserialize)]
struct MessageRequest {
    #[serde(default)]
    sender: Option<String>,
    content: String,
}

/// Build the workspace router. Mount it under a plugin namespace.
pub fn create_router(workspace: Arc<CompanyWorkspace>) -> Router {
    let state = ApiState { workspace };
    Router::new()
        .route("/companies", get(list_companies).post(create_company))
        .route("/companies/seed", post(seed_companies))
        .route(
            "/companies/{company}",
            get(get_company).put(update_company).delete(delete_company),
        )
        .route("/companies/{company}/workspace", get(get_workspace))
        .route("/companies/{company}/bots", get(list_bots))
        .route(
            "/companies/{company}/projects",
            get(list_projects).post(create_project),
        )
        .route("/companies/{company}/board", get(get_board))
        .route("/companies/{company}/cards", post(create_card))
        .route("/companies/{company}/cards/{card}/move", post(move_card))
        .route("/companies/{company}/rooms", get(list_rooms))
        .route("/companies/{company}/rooms/{room}", get(read_room))
        .route("/companies/{company}/direct/{bot}", post(open_direct_room))
        .route(
            "/companies/{company}/rooms/{room}/messages",
            post(post_message),
        )
        .route("/dashboard", get(dashboard))
        .route("/companies/import", post(import_company))
        .route("/companies/{company}/clone", post(clone_company))
        .route("/companies/{company}/analytics", get(analytics))
        .route("/companies/{company}/audit", get(audit))
        .route(
            "/companies/{company}/policy",
            get(get_policy).put(set_policy),
        )
        .route(
            "/companies/{company}/members",
            get(list_members).post(add_member),
        )
        .route("/companies/{company}/rules", get(list_rules).post(add_rule))
        .route(
            "/companies/{company}/rules/{rule}/enabled",
            post(set_rule_enabled),
        )
        .route("/companies/{company}/export", get(export_company))
        .route("/companies/{company}/wip", axum::routing::put(set_wip))
        .with_state(state)
}

async fn list_companies(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    let companies = state.workspace.list_companies().await?;
    Ok(Json(json!({"companies": companies})))
}

async fn create_company(
    State(state): State<ApiState>,
    Json(request): Json<ProvisionRequest>,
) -> Result<Json<Value>, ApiError> {
    let company = state.workspace.provision(request).await?;
    Ok(Json(json!({"company": company})))
}

async fn seed_companies(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    let created = crate::seed::seed_demo(&state.workspace).await?;
    Ok(Json(json!({
        "created": created.len(),
        "companies": created
    })))
}

async fn get_company(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    Ok(Json(json!({"company": resolved})))
}

async fn update_company(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(patch): Json<CompanyPatch>,
) -> Result<Json<Value>, ApiError> {
    let updated = state.workspace.update_company(&company, patch).await?;
    Ok(Json(json!({"company": updated})))
}

async fn delete_company(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    state.workspace.delete_company(&company).await?;
    Ok(Json(json!({"deleted": true, "company": company})))
}

async fn get_workspace(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    state
        .workspace
        .sync_projects_with_store(&resolved.company_id)
        .await?;
    state
        .workspace
        .sync_board_with_store(&resolved.company_id)
        .await?;
    state
        .workspace
        .sync_rooms_with_store(&resolved.company_id)
        .await?;
    let view = state.workspace.workspace(&resolved.company_id, None).await?;
    Ok(Json(json!(view)))
}

async fn list_bots(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    Ok(Json(
        json!({"bots": state.workspace.bots(&resolved.company_id)?}),
    ))
}

async fn list_projects(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    state
        .workspace
        .sync_projects_with_store(&resolved.company_id)
        .await?;
    Ok(Json(json!({
        "projects": state.workspace.projects(&resolved.company_id)?
    })))
}

async fn create_project(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(request): Json<NewProject>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let project = state
        .workspace
        .create_project(&resolved.company_id, request)?;
    state
        .workspace
        .sync_project_row(&resolved.company_id, &project)
        .await?;
    Ok(Json(json!({"project": project})))
}

async fn get_board(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Query(query): Query<BoardQuery>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    state
        .workspace
        .sync_board_with_store(&resolved.company_id)
        .await?;
    let board = state
        .workspace
        .board(&resolved.company_id, query.project.as_deref())?;
    let metrics = board.metrics();
    Ok(Json(json!({"board": board, "metrics": metrics})))
}

async fn create_card(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(request): Json<NewCard>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let card = state.workspace.create_card(&resolved.company_id, request)?;
    state
        .workspace
        .sync_card_row(&resolved.company_id, &card)
        .await?;
    Ok(Json(json!({"card": card})))
}

async fn move_card(
    State(state): State<ApiState>,
    Path((company, card)): Path<(String, String)>,
    Json(request): Json<MoveRequest>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let moved = state.workspace.move_card(
        &resolved.company_id,
        &card,
        CardStatus::parse(&request.status),
    )?;
    state
        .workspace
        .sync_card_row(&resolved.company_id, &moved)
        .await?;
    Ok(Json(json!({"card": moved})))
}

async fn list_rooms(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    state
        .workspace
        .sync_rooms_with_store(&resolved.company_id)
        .await?;
    let rooms = state.workspace.rooms(&resolved.company_id)?;
    Ok(Json(json!({"rooms": rooms})))
}

async fn read_room(
    State(state): State<ApiState>,
    Path((company, room)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    state
        .workspace
        .sync_rooms_with_store(&resolved.company_id)
        .await?;
    let room = state.workspace.room(&resolved.company_id, &room)?;
    Ok(Json(json!(room)))
}

async fn open_direct_room(
    State(state): State<ApiState>,
    Path((company, bot)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let room = state.workspace.direct_room(&resolved.company_id, &bot)?;
    state
        .workspace
        .sync_rooms_with_store(&resolved.company_id)
        .await?;
    Ok(Json(json!({"room": room})))
}

async fn post_message(
    State(state): State<ApiState>,
    Path((company, room)): Path<(String, String)>,
    Json(request): Json<MessageRequest>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let sender = request.sender.unwrap_or_else(|| crate::HUMAN.to_string());
    let message =
        state
            .workspace
            .post_message(&resolved.company_id, &room, &sender, &request.content)?;
    state
        .workspace
        .sync_room_message(&resolved.company_id, &room, &message)
        .await?;
    Ok(Json(json!({"message": message})))
}

#[derive(Debug, Deserialize)]
struct CloneRequest {
    name: String,
}

#[derive(Debug, Deserialize)]
struct EnabledRequest {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
struct WipRequest {
    column: String,
    #[serde(default)]
    limit: usize,
}

async fn dashboard(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    let dashboard = state.workspace.dashboard().await?;
    Ok(Json(json!(dashboard)))
}

async fn import_company(
    State(state): State<ApiState>,
    Json(bundle): Json<CompanyBundle>,
) -> Result<Json<Value>, ApiError> {
    let company = state.workspace.import(bundle).await?;
    Ok(Json(json!({"company": company})))
}

async fn clone_company(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(request): Json<CloneRequest>,
) -> Result<Json<Value>, ApiError> {
    let source = state.workspace.resolve(&company).await?;
    let clone = state
        .workspace
        .clone_company(&source.company_id, &request.name)
        .await?;
    Ok(Json(json!({"company": clone})))
}

async fn analytics(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    Ok(Json(json!(state
        .workspace
        .analytics(&resolved.company_id)?)))
}

async fn audit(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let entries = state.workspace.audit_log(&resolved.company_id, 100)?;
    Ok(Json(json!({"entries": entries})))
}

async fn get_policy(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    Ok(Json(json!({
        "policy": state.workspace.policy(&resolved.company_id)?
    })))
}

async fn set_policy(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(policy): Json<CompanyPolicy>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let stored = state
        .workspace
        .set_policy(&resolved.company_id, "owner", policy)?;
    Ok(Json(json!({"policy": stored})))
}

async fn list_members(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    Ok(Json(json!({
        "members": state.workspace.members(&resolved.company_id)?
    })))
}

async fn add_member(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(member): Json<Member>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let member = state
        .workspace
        .add_member(&resolved.company_id, "owner", member)?;
    Ok(Json(json!({"member": member})))
}

async fn list_rules(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    Ok(Json(json!({
        "rules": state.workspace.automation_rules(&resolved.company_id)?
    })))
}

async fn add_rule(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(rule): Json<AutomationRule>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let set = state
        .workspace
        .add_rule(&resolved.company_id, "owner", rule)?;
    Ok(Json(json!({"rules": set})))
}

async fn set_rule_enabled(
    State(state): State<ApiState>,
    Path((company, rule)): Path<(String, String)>,
    Json(request): Json<EnabledRequest>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let set =
        state
            .workspace
            .set_rule_enabled(&resolved.company_id, "owner", &rule, request.enabled)?;
    Ok(Json(json!({"rules": set})))
}

async fn export_company(
    State(state): State<ApiState>,
    Path(company): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let bundle = state.workspace.export(&resolved.company_id).await?;
    Ok(Json(json!(bundle)))
}

async fn set_wip(
    State(state): State<ApiState>,
    Path(company): Path<String>,
    Json(request): Json<WipRequest>,
) -> Result<Json<Value>, ApiError> {
    let resolved = state.workspace.resolve(&company).await?;
    let limits = state.workspace.set_wip_limit(
        &resolved.company_id,
        "owner",
        &request.column,
        request.limit,
    )?;
    Ok(Json(json!({"wip": limits})))
}
