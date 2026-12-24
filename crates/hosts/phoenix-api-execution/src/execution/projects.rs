use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use phoenix_storage_surrealdb::{
    ProjectApprovalRow, ProjectCheckpointRow, ProjectClaimRow, ProjectConflictRow, ProjectCrewRow,
    ProjectDecisionRow, ProjectEventRow, ProjectEvidenceRow, ProjectGoalRow, ProjectHandoffRow,
    ProjectLockRequestRow, ProjectLockRow, ProjectPresenceRow, ProjectRepository, ProjectRow,
    ProjectTrajectoryRow, ThreadRow,
};

use phoenix_api_kernel::{memory_owner_for_principal, AppState, Principal};

fn project_repository(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn ProjectRepository> {
    state
        .project_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(principal))
}

/// The directory a project owns, when it has one configured.
///
/// A conversation is associated with a project through this folder: the
/// thread's `workspace` is the agent's filesystem jail, so it must stay a real
/// directory, and the project folder is the one project-owned directory that
/// is also a valid jail. The project *name* is deliberately not a key: a name
/// written to `workspace` would break the next turn's jail.
fn project_folder(project: &ProjectRow) -> Option<&str> {
    project
        .folder
        .as_deref()
        .map(str::trim)
        .filter(|folder| !folder.is_empty())
}

/// Whether a conversation belongs to the project that owns `folder`.
fn thread_in_project(folder: &str, workspace: Option<&str>) -> bool {
    workspace.map(str::trim) == Some(folder.trim())
}

/// The default workspace for a project that has no folder of its own.
///
/// Derived from the configured `[security] workspace_roots` - never a
/// hardcoded absolute path - as `<first root>/projects/<project id>`. That
/// keeps the folder inside the same jail the workspace file routes use, and
/// the project id keeps it unique. `None` when no workspace root is
/// configured: there is no honest default then, and the operator must pick a
/// folder explicitly.
fn default_project_folder(roots: &[std::path::PathBuf], project_id: &str) -> Option<String> {
    let root = roots.first()?;
    // Anchor a relative configured root (e.g. ".") to the server's working
    // directory: the stored folder is the thread's workspace and the agent's
    // jail, so it must not change meaning if a later process starts elsewhere.
    let root = std::path::absolute(root).unwrap_or_else(|_| root.clone());
    Some(root.join("projects").join(project_id).display().to_string())
}

/// Create a project folder on disk so it is immediately a real workspace.
///
/// The folder doubles as the agent's filesystem jail, so a path that does not
/// exist is not usable even though it can be stored. Only the derived default
/// is created here; an operator-chosen folder is used as typed (the picker
/// already validates it).
fn create_project_folder(folder: &str) -> Result<(), String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("the project folder {folder} could not be created: {error}"))
}

async fn list_project_rows<T: DeserializeOwned>(
    state: &AppState,
    principal: &Principal,
    kind: &str,
    project_id: &str,
) -> phoenix_core::Result<Vec<T>> {
    list_project_rows_from(
        project_repository(state, principal).as_ref(),
        kind,
        project_id,
    )
    .await
}

/// The repository-level form of [`list_project_rows`], for commands that own a
/// repository handle instead of the whole [`AppState`].
async fn list_project_rows_from<T: DeserializeOwned>(
    repository: &dyn ProjectRepository,
    kind: &str,
    project_id: &str,
) -> phoenix_core::Result<Vec<T>> {
    repository
        .list_domain_rows(kind, project_id)
        .await?
        .into_iter()
        .map(|row| {
            serde_json::from_value(row)
                .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))
        })
        .collect()
}

async fn put_project_row<T: Serialize>(
    state: &AppState,
    principal: &Principal,
    kind: &str,
    row: &T,
) -> phoenix_core::Result<()> {
    put_project_row_in(project_repository(state, principal).as_ref(), kind, row).await
}

/// The repository-level form of [`put_project_row`].
async fn put_project_row_in<T: Serialize>(
    repository: &dyn ProjectRepository,
    kind: &str,
    row: &T,
) -> phoenix_core::Result<()> {
    let row = serde_json::to_value(row)
        .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
    repository.put_domain_row(kind, row).await
}

async fn update_project_row(
    state: &AppState,
    principal: &Principal,
    kind: &str,
    project_id: &str,
    id: &str,
    patch: Value,
) -> phoenix_core::Result<bool> {
    project_repository(state, principal)
        .update_domain_row(kind, project_id, id, patch)
        .await
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects", get(list_projects).post(create_project))
        .route(
            "/api/projects/{project_id}",
            get(get_project)
                .patch(update_project)
                .delete(delete_project),
        )
        .route("/api/projects/{project_id}/archive", post(archive_project))
        .route("/api/projects/{project_id}/restore", post(restore_project))
        .route("/api/projects/{project_id}/threads", get(project_threads))
        .route(
            "/api/projects/{project_id}/agents",
            get(list_agents).post(add_agent),
        )
        .route(
            "/api/projects/{project_id}/agents/{agent}",
            delete(remove_agent),
        )
        .route(
            "/api/projects/{project_id}/collaboration",
            get(get_collaboration).patch(update_collaboration),
        )
        .route("/api/projects/{project_id}/join", post(join_project))
        .route("/api/projects/{project_id}/leave", post(leave_project))
        .route("/api/projects/{project_id}/heartbeat", post(heartbeat))
        .route("/api/projects/{project_id}/presence", get(list_presence))
        .route("/api/projects/{project_id}/crew", get(list_crew))
        .route("/api/projects/{project_id}/state", get(project_state))
        .route(
            "/api/projects/{project_id}/constitution",
            get(get_constitution).put(set_constitution),
        )
        .route("/api/projects/{project_id}/context", get(project_context))
        .route(
            "/api/projects/{project_id}/decisions",
            get(list_decisions).post(create_decision),
        )
        .route("/api/projects/{project_id}/events", get(list_events))
        .route(
            "/api/projects/{project_id}/goals",
            get(list_goals).post(create_goal),
        )
        .route("/api/projects/{project_id}/goals/{goal_id}", get(get_goal))
        .route(
            "/api/projects/{project_id}/goals/{goal_id}/nodes/{node_id}/status",
            post(set_goal_node_status),
        )
        .route(
            "/api/projects/{project_id}/goals/{goal_id}/subgoals",
            post(create_subgoal),
        )
        .route("/api/projects/{project_id}/approvals", get(list_approvals))
        .route(
            "/api/projects/{project_id}/approvals/{approval_id}/resolve",
            post(resolve_approval),
        )
        .route(
            "/api/projects/{project_id}/locks",
            get(list_locks).post(create_lock),
        )
        .route(
            "/api/projects/{project_id}/locks/{lock_id}",
            delete(release_lock),
        )
        .route(
            "/api/projects/{project_id}/lock-requests",
            get(list_lock_requests).post(create_lock_request),
        )
        .route(
            "/api/projects/{project_id}/lock-requests/{request_id}/resolve",
            post(resolve_lock_request),
        )
        .route(
            "/api/projects/{project_id}/handoffs",
            get(list_handoffs).post(create_handoff),
        )
        .route(
            "/api/projects/{project_id}/handoffs/{handoff_id}/accept",
            post(accept_handoff),
        )
        .route(
            "/api/projects/{project_id}/epistemics/claims",
            get(list_claims).post(create_claim),
        )
        .route(
            "/api/projects/{project_id}/epistemics/claims/{claim_id}/evidence",
            post(create_evidence),
        )
        .route(
            "/api/projects/{project_id}/checkpoints",
            get(list_checkpoints).post(create_checkpoint),
        )
        .route(
            "/api/projects/{project_id}/checkpoints/{checkpoint_id}/restore",
            post(restore_checkpoint),
        )
        .route(
            "/api/projects/{project_id}/conflicts",
            get(list_conflicts).post(create_conflict),
        )
        .route(
            "/api/projects/{project_id}/conflicts/detect",
            post(detect_conflicts),
        )
        .route(
            "/api/projects/{project_id}/conflicts/resolve",
            post(resolve_conflict),
        )
        .route("/api/projects/{project_id}/phase", post(set_phase))
        .route(
            "/api/projects/{project_id}/completion-check",
            post(completion_check),
        )
        .route(
            "/api/projects/{project_id}/benchmarks/leaderboard",
            get(benchmarks_leaderboard),
        )
        .route(
            "/api/projects/{project_id}/canary/probe",
            post(canary_probe),
        )
        .route(
            "/api/projects/{project_id}/trajectories",
            get(list_trajectories),
        )
        .route(
            "/api/projects/{project_id}/trajectories/{goal_id}",
            get(goal_trajectory),
        )
        .route(
            "/api/projects/{project_id}/trajectories/{goal_id}/step",
            post(trajectory_step),
        )
        .route(
            "/api/projects/{project_id}/trajectories/{goal_id}/replay",
            post(replay_trajectory),
        )
        .route("/api/projects/{project_id}/war-room", get(war_room))
}

pub fn memory_router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project_id}/memory", get(project_memory))
        .route(
            "/api/projects/{project_id}/memory/compact",
            post(compact_memory),
        )
}

#[derive(Debug, Deserialize)]
pub struct CreateProject {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub constitution: Option<Value>,
    #[serde(default)]
    pub presentation: Option<Value>,
    #[serde(default)]
    pub agents: Vec<Value>,
    #[serde(default)]
    pub company_id: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateDecision {
    pub title: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateLock {
    pub resource: String,
    #[serde(default)]
    pub holder: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateLockRequest {
    pub resource: String,
    #[serde(default)]
    pub requester: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateHandoff {
    pub from_agent: String,
    pub to_agent: String,
    pub summary: String,
    #[serde(default)]
    pub context: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct CreateConflict {
    pub kind: String,
    pub subject: String,
    #[serde(default)]
    pub detail: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct CreateClaim {
    pub claim: String,
    #[serde(default)]
    pub detail: Option<Value>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateEvidence {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub detail: Option<Value>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateGoal {
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
}

async fn list_projects(State(state): State<AppState>, principal: Principal) -> Response {
    let repo = project_repository(&state, &principal);
    match repo.list_projects(500).await {
        Ok(projects) => {
            // Honour the same runtime opt-out as the storage layer: a fresh
            // database stays empty when the operator disables demo data.

            let payload = projects.iter().map(project_json).collect::<Vec<_>>();
            Json(json!({
                "data": payload,
                "projects": payload,
                "count": projects.len(),
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_project(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateProject>,
) -> Response {
    let name = body.name.trim();
    if name.is_empty() || name.len() > 128 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the project name must be 1-128 bytes",
        );
    }
    let desc = body.description.or(body.instructions);
    let project_id = format!("prj_{}", uuid::Uuid::now_v7().simple());
    // A project owns its conversations through its folder, so a project
    // created without one is repaired here instead of being left unable to
    // hold a chat (D-30). An explicit folder wins; otherwise the default under
    // the first configured workspace root is derived and created on disk.
    let folder = match body
        .folder
        .as_deref()
        .map(str::trim)
        .filter(|folder| !folder.is_empty())
    {
        Some(folder) => Some(folder.to_string()),
        None => match default_project_folder(&state.config.security.workspace_roots, &project_id) {
            Some(folder) => {
                if let Err(error) = create_project_folder(&folder) {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
                }
                Some(folder)
            }
            None => None,
        },
    };
    let project = ProjectRow {
        id: project_id,
        name: name.to_string(),
        description: desc.clone(),
        constitution: body
            .constitution
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        phase: "planning".into(),
        state: "active".into(),
        owner_id: Some(memory_owner_for_principal(&principal)),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
        company_id: body.company_id.clone(),
        folder,
        presentation: body.presentation.as_ref().map(|value| value.to_string()),
    };
    if let Err(error) = project_repository(&state, &principal)
        .create_project(&project)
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
    for agent_val in &body.agents {
        let (agent_name, role) = if let Some(s) = agent_val.as_str() {
            (s.to_string(), None)
        } else if let Some(obj) = agent_val.as_object() {
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let role = obj.get("role").and_then(|v| v.as_str()).map(str::to_string);
            (name, role)
        } else {
            continue;
        };
        if agent_name.is_empty() {
            continue;
        }
        let row = ProjectCrewRow {
            project_id: project.id.clone(),
            agent: agent_name,
            role,
            state: "active".into(),
            joined_at: chrono::Utc::now().to_rfc3339(),
        };
        let _ = put_project_row(&state, &principal, "crew", &row).await;
    }
    (StatusCode::CREATED, Json(project_json(&project))).into_response()
}

async fn get_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    principal: Principal,
) -> Response {
    match project_repository(&state, &principal)
        .get_project(&project_id)
        .await
    {
        Ok(Some(project)) => Json(project_json(&project)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "project not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn update_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let repository = project_repository(&state, &principal);
    let Ok(Some(mut project)) = repository.get_project(&project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let name = body.get("name").and_then(Value::as_str);
    let description = body
        .get("description")
        .or_else(|| body.get("instructions"))
        .and_then(Value::as_str);
    let constitution = body.get("constitution").map(|value| value.to_string());
    let phase = body.get("phase").and_then(Value::as_str);
    let state_value = body.get("state").and_then(Value::as_str);
    let has_company_id = body.get("company_id").is_some();
    let has_folder = body.get("folder").is_some();
    // An explicit "give this project its default workspace" request. This is
    // the one-click repair for a project created before folders were derived
    // (D-30): the folder is `<first workspace root>/projects/<project id>`,
    // never a hardcoded absolute path. A project that already has a folder
    // keeps it, so the request is idempotent.
    let wants_default_folder = body
        .get("use_default_folder")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if has_company_id || has_folder || wants_default_folder {
        if let Some(n) = name {
            project.name = n.to_string();
        }
        if let Some(d) = description {
            project.description = Some(d.to_string());
        }
        if let Some(c) = constitution.as_deref() {
            project.constitution = c.to_string();
        }
        if let Some(p) = phase {
            project.phase = p.to_string();
        }
        if let Some(s) = state_value {
            project.state = s.to_string();
        }
        if has_company_id {
            project.company_id = body
                .get("company_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        if wants_default_folder && !has_folder && project_folder(&project).is_none() {
            let Some(folder) =
                default_project_folder(&state.config.security.workspace_roots, &project.id)
            else {
                return api_error(
                    StatusCode::CONFLICT,
                    "no [security] workspace_roots are configured, so a default project folder cannot be derived; set a folder explicitly",
                );
            };
            if let Err(error) = create_project_folder(&folder) {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
            }
            project.folder = Some(folder);
        } else if has_folder {
            project.folder = body
                .get("folder")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        project.updated_at = Some(chrono::Utc::now().to_rfc3339());
        return match repository.upsert_project(&project).await {
            Ok(()) => Json(json!({
                "id": project.id,
                "name": project.name,
                "instructions": project.description.unwrap_or_default(),
                "status": project.state,
                "company_id": project.company_id,
                "folder": project.folder,
                "created_at": project.created_at,
                "updated_at": project.updated_at.unwrap_or_default(),
                "updated": true,
            }))
            .into_response(),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };
    }
    match repository
        .update_project(
            &project.id,
            name,
            description,
            constitution.as_deref(),
            phase,
            state_value,
        )
        .await
    {
        Ok(true) => Json(json!({"id": project.id, "updated": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "project not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn delete_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    principal: Principal,
) -> Response {
    delete_project_row(project_repository(&state, &principal).as_ref(), &project_id).await
}

/// `DELETE` removes the project; archiving is the separate `/archive` route.
///
/// The repository deletes the project row and its dependent rows in one
/// transaction, so a partial aggregate cannot survive a failure. A missing
/// project is a 404, never a silent success.
async fn delete_project_row(repository: &dyn ProjectRepository, project_id: &str) -> Response {
    match repository.remove_project(project_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "project not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn archive_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    principal: Principal,
) -> Response {
    set_archived(&state, &principal, &project_id, true).await
}

async fn restore_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    principal: Principal,
) -> Response {
    set_archived(&state, &principal, &project_id, false).await
}

#[derive(Debug, Deserialize)]
pub struct ProjectThreadsQuery {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

async fn project_threads(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Query(query): Query<ProjectThreadsQuery>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let Some(folder) = project_folder(&project) else {
        // Moves into a folder-less project are refused, so it honestly owns
        // no conversations and there is nothing to scan for.
        return Json(json!({"data": [], "total": 0})).into_response();
    };
    let repository = state
        .conversation_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(&principal));
    // Filter over the whole owner list before paging: a project's
    // conversations are scattered through the global list, so slicing first
    // would hide rows - including a conversation moved into the project late.
    let mut matching = Vec::new();
    let mut offset = 0;
    let mut previous_boundary = String::new();
    loop {
        let page = match repository.list_threads_page(offset, 500).await {
            Ok(page) => page,
            Err(error) => {
                // A failed read is not "the project has no conversations".
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
            }
        };
        let page_len = page.len();
        if page_len == 0 {
            break;
        }
        let page_first = page
            .first()
            .map(|thread| thread.id.clone())
            .unwrap_or_default();
        let page_last = page
            .last()
            .map(|thread| thread.id.clone())
            .unwrap_or_default();
        let boundary = format!("{page_first}:{page_last}");
        if page_len == 500 && boundary == previous_boundary {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "project conversation pagination did not advance",
            );
        }
        previous_boundary = boundary;
        matching.extend(
            page.into_iter()
                .filter(|thread| thread_in_project(folder, thread.workspace.as_deref())),
        );
        if page_len < 500 {
            break;
        }
        offset = offset.saturating_add(page_len);
    }
    let total = matching.len();
    let limit = query.limit.unwrap_or(500).clamp(1, 1000);
    let offset = query.offset.unwrap_or(0);
    // The two per-thread facts the Conversations tab shows. Both are cheap
    // point reads - an indexed bot binding and a stored count aggregate - never
    // a full message read. A failed read is not folded into null/zero below:
    // "unknown" and "no bot / no messages" are different answers.
    let context_windows = state.context_windows();
    let mut data = Vec::new();
    for thread in matching.into_iter().skip(offset).take(limit) {
        let thread_id = match thread.id.parse::<phoenix_core::ThreadId>() {
            Ok(id) => id,
            Err(error) => {
                tracing::warn!(%error, thread = %thread.id, "project conversation id is unreadable");
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "a project conversation has an unreadable thread id",
                );
            }
        };
        let bot_name = match repository.thread_bot(thread_id).await {
            Ok(bot) => bot,
            Err(error) => {
                tracing::warn!(%error, thread = %thread.id, "project conversation bot binding could not be read");
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
            }
        };
        let message_count = match context_windows.count_thread_messages(&thread.id).await {
            Ok(count) => count,
            Err(error) => {
                tracing::warn!(%error, thread = %thread.id, "project conversation message count could not be read");
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
            }
        };
        data.push(project_thread_row(thread, bot_name, message_count));
    }
    Json(json!({"data": data, "total": total})).into_response()
}

/// One conversation row of a project: the stored thread fields plus the
/// per-thread facts the Conversations tab shows.
///
/// Typed rather than an ad-hoc `json!` map so a field cannot silently disappear
/// from the projection while the frontend keeps reading it.
#[derive(Debug, Serialize)]
struct ProjectThreadRow {
    id: String,
    title: Option<String>,
    workspace: Option<String>,
    created_at: String,
    updated_at: String,
    /// The bot binding stored on the thread, or null when none is bound.
    bot_name: Option<String>,
    /// Stored messages on the thread. `0` is a real count, not "unknown".
    message_count: i64,
}

fn project_thread_row(
    thread: ThreadRow,
    bot_name: Option<String>,
    message_count: i64,
) -> ProjectThreadRow {
    ProjectThreadRow {
        id: thread.id,
        title: thread.title,
        workspace: thread.workspace,
        created_at: thread.created_at,
        updated_at: thread.updated_at,
        bot_name,
        message_count,
    }
}

async fn list_agents(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let crew = list_project_rows::<ProjectCrewRow>(&state, &principal, "crew", &project.id)
        .await
        .unwrap_or_default();
    Json(json!({"data": crew.iter().map(crew_json).collect::<Vec<_>>()})).into_response()
}

async fn add_agent(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let added_agents = match add_crew_rows(
        project_repository(&state, &principal).as_ref(),
        &project.id,
        &body,
    )
    .await
    {
        Ok(agents) => agents,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    if added_agents.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the agent or agents is required");
    }
    (
        StatusCode::CREATED,
        Json(json!({"agents": added_agents, "added": true})),
    )
        .into_response()
}

/// Write the crew rows named by an add-agent request body, returning the agent
/// names only once each row is stored. A failed write surfaces as the repository
/// error, so the handler cannot report `added: true` for rows that were not
/// written.
async fn add_crew_rows(
    repository: &dyn ProjectRepository,
    project_id: &str,
    body: &Value,
) -> phoenix_core::Result<Vec<String>> {
    let default_role = body.get("role").and_then(Value::as_str);
    let mut added_agents = Vec::new();

    if let Some(agent) = body.get("agent").and_then(Value::as_str) {
        if !agent.is_empty() {
            let row = ProjectCrewRow {
                project_id: project_id.to_owned(),
                agent: agent.to_owned(),
                role: default_role.map(str::to_owned),
                state: "active".into(),
                joined_at: chrono::Utc::now().to_rfc3339(),
            };
            put_project_row_in(repository, "crew", &row).await?;
            added_agents.push(agent.to_owned());
        }
    }
    if let Some(agents_arr) = body.get("agents").and_then(Value::as_array) {
        for a in agents_arr {
            let (name, role) = if let Some(s) = a.as_str() {
                (s.to_string(), default_role.map(str::to_string))
            } else if let Some(obj) = a.as_object() {
                let name = obj
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let role = obj
                    .get("role")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| default_role.map(str::to_string));
                (name, role)
            } else {
                continue;
            };
            if !name.is_empty() {
                let row = ProjectCrewRow {
                    project_id: project_id.to_owned(),
                    agent: name.clone(),
                    role,
                    state: "active".into(),
                    joined_at: chrono::Utc::now().to_rfc3339(),
                };
                put_project_row_in(repository, "crew", &row).await?;
                added_agents.push(name);
            }
        }
    }
    Ok(added_agents)
}

async fn remove_agent(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, agent)): Path<(String, String)>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    match project_repository(&state, &principal)
        .remove_domain_row("crew", &project.id, &agent)
        .await
    {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "agent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn get_collaboration(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let crew = list_project_rows::<ProjectCrewRow>(&state, &principal, "crew", &project.id)
        .await
        .unwrap_or_default();
    let collaboration = collaboration_settings(&state, &principal, &project.id).await;
    Json(json!({
        "crew": crew.len(),
        "members": crew.iter().map(crew_json).collect::<Vec<_>>(),
        "collaboration": collaboration,
    }))
    .into_response()
}

/// The default collaboration policy (the values the settings form binds to).
fn collaboration_defaults() -> Value {
    json!({
        "version": 0,
        "orchestration_mode": "mention",
        "moderator": null,
        "max_concurrent_speakers": 3,
        "mention_policy": "strict",
        "auto_handoff": true,
        "conflict_policy": "moderator",
        "lock_policy": "advisory",
        "require_evidence": false,
        "memory_budget_chars": 0,
        "transcript_digest_n": 0,
        "standup_interval_turns": 0,
    })
}

/// The optimistic-concurrency version carried inside the collaboration row.
const COLLABORATION_VERSION_KEY: &str = "version";

fn collaboration_version(settings: &Value) -> u64 {
    settings
        .get(COLLABORATION_VERSION_KEY)
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// Overlay one persisted row onto the defaults (row metadata keys excluded).
fn merge_collaboration_row(settings: &mut Value, row: Value) {
    let Some(target) = settings.as_object_mut() else {
        return;
    };
    for (key, value) in row.as_object().cloned().unwrap_or_default() {
        if key != "id" && key != "record_id" && key != "project_id" {
            target.insert(key, value);
        }
    }
}

/// The persisted collaboration row, if one exists.
async fn collaboration_row(
    repository: &dyn ProjectRepository,
    project_id: &str,
) -> phoenix_core::Result<Option<Value>> {
    Ok(repository
        .list_domain_rows("collaboration", project_id)
        .await?
        .into_iter()
        .next())
}

/// Read the persisted collaboration settings (defaults when never saved).
async fn collaboration_settings_from(
    repository: &dyn ProjectRepository,
    project_id: &str,
) -> Value {
    let mut settings = collaboration_defaults();
    if let Ok(Some(row)) = collaboration_row(repository, project_id).await {
        merge_collaboration_row(&mut settings, row);
    }
    settings
}

/// Read the persisted collaboration settings (defaults when never saved).
async fn collaboration_settings(
    state: &AppState,
    principal: &Principal,
    project_id: &str,
) -> Value {
    collaboration_settings_from(project_repository(state, principal).as_ref(), project_id).await
}

const COLLABORATION_KEYS: &[&str] = &[
    "orchestration_mode",
    "moderator",
    "max_concurrent_speakers",
    "mention_policy",
    "auto_handoff",
    "conflict_policy",
    "lock_policy",
    "require_evidence",
    "memory_budget_chars",
    "transcript_digest_n",
    "standup_interval_turns",
];

/// What happened to one part of a collaboration command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CollaborationPartStatus {
    Committed,
    Failed,
    NotRequested,
}

/// The outcome of one sub-operation (crew membership or settings).
#[derive(Debug, Clone, Serialize)]
struct CollaborationPartOutcome {
    status: CollaborationPartStatus,
    /// What the store holds after the command for this part. On success this is
    /// the committed value; on failure it records the writes that did apply.
    #[serde(skip_serializing_if = "Option::is_none")]
    committed: Option<Value>,
    /// The first store failure, verbatim, when the part failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl CollaborationPartOutcome {
    fn committed(value: Value) -> Self {
        Self {
            status: CollaborationPartStatus::Committed,
            committed: Some(value),
            error: None,
        }
    }

    fn failed(error: impl Into<String>, committed: Option<Value>) -> Self {
        Self {
            status: CollaborationPartStatus::Failed,
            committed,
            error: Some(error.into()),
        }
    }

    fn not_requested() -> Self {
        Self {
            status: CollaborationPartStatus::NotRequested,
            committed: None,
            error: None,
        }
    }

    fn failed_status(&self) -> bool {
        self.status == CollaborationPartStatus::Failed
    }
}

/// The typed result of one collaboration command.
#[derive(Debug, Clone)]
struct CollaborationUpdate {
    project_id: String,
    version: u64,
    crew_count: usize,
    crew: CollaborationPartOutcome,
    settings: CollaborationPartOutcome,
    /// The settings a read after the command returns.
    effective_settings: Value,
}

impl CollaborationUpdate {
    fn succeeded(&self) -> bool {
        !self.crew.failed_status() && !self.settings.failed_status()
    }

    /// The parts that failed, in operator terms.
    fn failed_parts(&self) -> Vec<&'static str> {
        let mut parts = Vec::new();
        if self.crew.failed_status() {
            parts.push("crew membership");
        }
        if self.settings.failed_status() {
            parts.push("settings");
        }
        parts
    }
}

/// The command's verdict: applied (complete or partial) or refused untouched.
#[derive(Debug)]
enum CollaborationCommand {
    Applied(Box<CollaborationUpdate>),
    /// The caller's `expected_version` is not the stored version; nothing was written.
    StaleVersion {
        expected: u64,
        current: u64,
    },
    /// A prerequisite read failed; nothing was written.
    Unreadable(String),
}

/// Crew membership: reconcile the roster to exactly `members`, recording what
/// the store actually accepted before the first failure.
async fn crew_part(
    repository: &dyn ProjectRepository,
    project: &ProjectRow,
    crew: &[ProjectCrewRow],
    requested: Option<&[String]>,
) -> CollaborationPartOutcome {
    let Some(requested) = requested else {
        return CollaborationPartOutcome::not_requested();
    };
    let mut added: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut error: Option<String> = None;
    for agent in requested {
        if crew.iter().any(|member| &member.agent == agent) {
            continue;
        }
        let row = ProjectCrewRow {
            project_id: project.id.clone(),
            agent: agent.clone(),
            role: None,
            state: "active".into(),
            joined_at: chrono::Utc::now().to_rfc3339(),
        };
        match put_project_row_in(repository, "crew", &row).await {
            Ok(()) => added.push(agent.clone()),
            Err(failure) => {
                error = Some(format!("could not add {agent}: {failure}"));
                break;
            }
        }
    }
    if error.is_none() {
        for member in crew {
            if requested.contains(&member.agent) {
                continue;
            }
            match repository
                .remove_domain_row("crew", &project.id, &member.agent)
                .await
            {
                Ok(removed_now) => {
                    if removed_now {
                        removed.push(member.agent.clone());
                    }
                }
                Err(failure) => {
                    error = Some(format!("could not remove {}: {failure}", member.agent));
                    break;
                }
            }
        }
    }
    let committed = json!({"added": added, "removed": removed});
    match error {
        Some(error) => CollaborationPartOutcome::failed(error, Some(committed)),
        None => CollaborationPartOutcome::committed(committed),
    }
}

/// Settings: merge the supplied collaboration keys into the persisted policy and
/// write it with the next version.
async fn settings_part(
    repository: &dyn ProjectRepository,
    project: &ProjectRow,
    current: &Value,
    patch: &Value,
) -> CollaborationPartOutcome {
    let keys = COLLABORATION_KEYS
        .iter()
        .copied()
        .filter(|key| patch.get(*key).is_some())
        .collect::<Vec<_>>();
    if keys.is_empty() {
        return CollaborationPartOutcome::not_requested();
    }
    let mut next = current.clone();
    let version = collaboration_version(current).saturating_add(1);
    if let Some(target) = next.as_object_mut() {
        for key in keys {
            if let Some(value) = patch.get(key) {
                target.insert(key.to_string(), value.clone());
            }
        }
        target.insert(COLLABORATION_VERSION_KEY.to_string(), json!(version));
        target.insert("id".to_string(), json!("settings"));
        target.insert("project_id".to_string(), json!(project.id));
    }
    match repository
        .put_domain_row("collaboration", next.clone())
        .await
    {
        Ok(()) => CollaborationPartOutcome::committed(next),
        Err(error) => CollaborationPartOutcome::failed(error.to_string(), None),
    }
}

/// Apply one collaboration update to an ownership-scoped repository.
///
/// Both sub-operations are attempted even when the first fails, so the typed
/// outcome can name every part and its committed value instead of discarding
/// the one that succeeded. A stale `expected_version` refuses before any write.
async fn apply_collaboration_update(
    repository: &dyn ProjectRepository,
    project: &ProjectRow,
    members: Option<&[String]>,
    patch: &Value,
    expected_version: Option<u64>,
) -> CollaborationCommand {
    let current_row = match collaboration_row(repository, &project.id).await {
        Ok(row) => row,
        Err(error) => {
            return CollaborationCommand::Unreadable(format!(
                "could not read the collaboration settings: {error}"
            ));
        }
    };
    let mut current_settings = collaboration_defaults();
    if let Some(row) = current_row {
        merge_collaboration_row(&mut current_settings, row);
    }
    let current_version = collaboration_version(&current_settings);
    if let Some(expected) = expected_version {
        if expected != current_version {
            return CollaborationCommand::StaleVersion {
                expected,
                current: current_version,
            };
        }
    }
    let crew = match list_project_rows_from::<ProjectCrewRow>(repository, "crew", &project.id).await
    {
        Ok(rows) => rows,
        Err(error) => {
            return CollaborationCommand::Unreadable(format!("could not read the crew: {error}"));
        }
    };
    let crew_outcome = crew_part(repository, project, &crew, members).await;
    let settings_outcome = settings_part(repository, project, &current_settings, patch).await;
    let effective_settings = settings_outcome
        .committed
        .clone()
        .unwrap_or_else(|| current_settings.clone());
    CollaborationCommand::Applied(Box::new(CollaborationUpdate {
        project_id: project.id.clone(),
        version: collaboration_version(&effective_settings),
        crew_count: crew.len(),
        crew: crew_outcome,
        settings: settings_outcome,
        effective_settings,
    }))
}

/// `members` is optional: absent leaves the roster alone, a non-array or an
/// empty name is a client error rather than a silently ignored field.
fn requested_members(body: &Value) -> Result<Option<Vec<String>>, String> {
    match body.get("members") {
        None => Ok(None),
        Some(Value::Array(items)) => {
            let mut members: Vec<String> = Vec::with_capacity(items.len());
            for item in items {
                let Some(name) = item.as_str().map(str::trim).filter(|name| !name.is_empty())
                else {
                    return Err("members must be an array of non-empty agent names".into());
                };
                if !members.iter().any(|existing| existing == name) {
                    members.push(name.to_string());
                }
            }
            Ok(Some(members))
        }
        Some(_) => Err("members must be an array of non-empty agent names".into()),
    }
}

/// The caller's optimistic-concurrency token, when supplied.
fn expected_collaboration_version(body: &Value) -> Result<Option<u64>, String> {
    match body.get("expected_version") {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| "expected_version must be a non-negative integer".to_string()),
    }
}

async fn update_collaboration(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let members = match requested_members(&body) {
        Ok(members) => members,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, message),
    };
    let expected_version = match expected_collaboration_version(&body) {
        Ok(version) => version,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, message),
    };
    let has_settings = COLLABORATION_KEYS
        .iter()
        .any(|key| body.get(*key).is_some());
    if members.is_none() && !has_settings {
        return api_error(
            StatusCode::BAD_REQUEST,
            "nothing to update: supply members or a collaboration setting",
        );
    }
    let repository = project_repository(&state, &principal);
    match apply_collaboration_update(
        repository.as_ref(),
        &project,
        members.as_deref(),
        &body,
        expected_version,
    )
    .await
    {
        CollaborationCommand::StaleVersion { expected, current } => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!(
                    "the collaboration settings changed: expected version {expected}, current version {current}"
                ),
                "code": "version_conflict",
                "expected_version": expected,
                "current_version": current,
            })),
        )
            .into_response(),
        CollaborationCommand::Unreadable(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error, "code": "read_failed"})),
        )
            .into_response(),
        CollaborationCommand::Applied(update) if update.succeeded() => {
            let settings = update.effective_settings;
            if members.is_some() {
                Json(json!({"updated": true, "collaboration": settings})).into_response()
            } else {
                Json(json!({
                    "updated": true,
                    "crew": update.crew_count,
                    "collaboration": settings,
                }))
                .into_response()
            }
        }
        CollaborationCommand::Applied(update) => {
            let failed = update.failed_parts().join(", ");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": format!("the collaboration update partially failed: {failed}"),
                    "code": "partial_failure",
                    "project_id": update.project_id,
                    "version": update.version,
                    "parts": {
                        "crew": update.crew,
                        "settings": update.settings,
                    },
                })),
            )
                .into_response()
        }
    }
}

async fn join_project(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let agent = body
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or("operator");
    let crew = ProjectCrewRow {
        project_id: project.id.clone(),
        agent: agent.to_owned(),
        role: None,
        state: "active".into(),
        joined_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = put_project_row(&state, &principal, "crew", &crew).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let presence = ProjectPresenceRow {
        project_id: project.id.clone(),
        agent: agent.to_owned(),
        status: "online".into(),
        last_seen_at: chrono::Utc::now().to_rfc3339(),
    };
    let _ = put_project_row(&state, &principal, "presence", &presence).await;
    (
        StatusCode::CREATED,
        Json(json!({"agent": agent, "joined": true})),
    )
        .into_response()
}

async fn leave_project(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let agent = body
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or("operator");
    let removed = project_repository(&state, &principal)
        .remove_domain_row("crew", &project.id, agent)
        .await
        .unwrap_or(false);
    Json(json!({"agent": agent, "left": removed})).into_response()
}

async fn heartbeat(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let agent = body
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or("operator");
    let status = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("online");
    let presence = ProjectPresenceRow {
        project_id: project.id.clone(),
        agent: agent.to_owned(),
        status: status.to_owned(),
        last_seen_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = put_project_row(&state, &principal, "presence", &presence).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(json!({"agent": agent, "status": status})).into_response()
}

async fn list_presence(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let crew = list_project_rows::<ProjectCrewRow>(&state, &principal, "crew", &project.id)
        .await
        .unwrap_or_default();
    let presence =
        list_project_rows::<ProjectPresenceRow>(&state, &principal, "presence", &project.id)
            .await
            .unwrap_or_default();

    let members: Vec<Value> = crew
        .iter()
        .map(|c| {
            let status = presence
                .iter()
                .find(|p| p.agent == c.agent)
                .map(|p| p.status.clone())
                .unwrap_or_else(|| "active".into());
            json!({
                "project_id": project.id,
                "bot_name": c.agent,
                "agent": c.agent,
                "role_in_project": c.role.as_deref().unwrap_or("worker"),
                "role": c.role.as_deref().unwrap_or("worker"),
                "status": status,
                "current_task_id": Value::Null,
                "blocked_reason": Value::Null,
                "joined_at": c.joined_at,
                "last_activity": c.joined_at,
            })
        })
        .collect();

    let legacy_presence: Vec<Value> = presence.iter().map(presence_json).collect();

    Json(json!({
        "project_id": project.id,
        "members": members,
        "count": members.len(),
        "data": legacy_presence,
    }))
    .into_response()
}

async fn list_crew(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let crew = list_project_rows::<ProjectCrewRow>(&state, &principal, "crew", &project.id)
        .await
        .unwrap_or_default();
    let presence =
        list_project_rows::<ProjectPresenceRow>(&state, &principal, "presence", &project.id)
            .await
            .unwrap_or_default();
    let locks = list_project_rows::<ProjectLockRow>(&state, &principal, "locks", &project.id)
        .await
        .unwrap_or_default();
    let events = list_project_rows::<ProjectEventRow>(&state, &principal, "events", &project.id)
        .await
        .unwrap_or_default();
    let collaboration = collaboration_settings(&state, &principal, &project.id).await;
    Json(crew_envelope(
        &project,
        &crew,
        &presence,
        collaboration,
        &locks,
        &events,
    ))
    .into_response()
}

async fn project_state(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    let conflicts =
        list_project_rows::<ProjectConflictRow>(&state, &principal, "conflicts", &project.id)
            .await
            .unwrap_or_default();
    let approvals =
        list_project_rows::<ProjectApprovalRow>(&state, &principal, "approvals", &project.id)
            .await
            .unwrap_or_default();
    Json(json!({
        "id": project.id,
        "phase": project.phase,
        "state": project.state,
        "goals": goals.len(),
        "open_conflicts": conflicts.iter().filter(|c| c.state == "open").count(),
        "pending_approvals": approvals.iter().filter(|a| a.state == "pending").count(),
    }))
    .into_response()
}

async fn project_memory(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let decisions =
        match list_project_rows::<ProjectDecisionRow>(&state, &principal, "decisions", &project.id)
            .await
        {
            Ok(rows) => rows,
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };
    let locks =
        match list_project_rows::<ProjectLockRow>(&state, &principal, "locks", &project.id).await {
            Ok(rows) => rows,
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };
    let events =
        match list_project_rows::<ProjectEventRow>(&state, &principal, "events", &project.id).await
        {
            Ok(rows) => rows,
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };

    let scope = project_memory_scope(&principal, &project.id);
    let memories = match state.memory.list_all(&scope, 100).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let mut ordered_decisions = decisions;
    ordered_decisions.sort_by(|left, right| left.created_at.cmp(&right.created_at));
    let recent_decisions: Vec<Value> = ordered_decisions
        .iter()
        .rev()
        .take(3)
        .map(decision_json)
        .collect();
    let active_locks: Vec<String> = locks
        .iter()
        .filter(|lock| lock.state == "held" && lock.released_at.is_none())
        .map(|lock| format!("{} (by {})", lock.resource, lock.holder))
        .collect();
    let open_questions: Vec<Value> = ordered_decisions
        .iter()
        .filter(|decision| matches!(decision.state.as_str(), "proposed" | "open" | "pending"))
        .map(decision_json)
        .collect();
    let mut member_briefs = BTreeMap::new();
    for event in events {
        if let (Some(actor), Some(message)) = (event.actor, event.message) {
            if !message.trim().is_empty() {
                member_briefs.insert(actor, message);
            }
        }
    }
    let constitution = serde_json::from_str::<Value>(&project.constitution)
        .ok()
        .and_then(|value| {
            value
                .get("markdown")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| project.constitution.clone());
    let constitution_hash = if constitution.is_empty() {
        "none".to_owned()
    } else {
        hex::encode(Sha256::digest(constitution.as_bytes()))[..16].to_owned()
    };
    Json(json!({
        "project_id": project.id,
        "goal": project.description,
        "phase": project.phase,
        "recent_decisions": recent_decisions,
        "active_locks": active_locks,
        "constitution_hash": constitution_hash,
        "transcript_digest": Value::Null,
        "open_questions": open_questions,
        "member_briefs": member_briefs,
        "pending_mentions": {},
        "updated_at": project.updated_at.unwrap_or(project.created_at),
        "scope": scope,
        "items": memories.len(),
    }))
    .into_response()
}

async fn compact_memory(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let scope = project_memory_scope(&principal, &project.id);
    let memories = match state.memory.list_all(&scope, 500).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let service = match crate::parity_compat::consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let proposal = match service.plan(&scope).await {
        Ok(proposal) => proposal,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let report = match service
        .apply(&proposal.id, Some("project memory compact request"))
        .await
    {
        Ok(report) => report,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    Json(json!({
        "project_id": project.id,
        "scope": scope,
        "considered": memories.len(),
        "pruned": report.expired,
        "promoted": report.promoted,
        "superseded": report.superseded,
        "linked": report.linked,
        "skipped": report.skipped,
        "proposal_id": proposal.id,
        "compacted": report.expired + report.promoted,
        "memory_consolidated": true,
        "transcript_compaction": false,
    }))
    .into_response()
}

pub fn project_memory_scope(principal: &Principal, project_id: &str) -> String {
    format!(
        "project:{}:{project_id}",
        memory_owner_for_principal(principal)
    )
}

async fn get_constitution(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    Json(json!({
        "project_id": project.id,
        "constitution": serde_json::from_str::<Value>(&project.constitution)
            .unwrap_or(Value::Null),
    }))
    .into_response()
}

async fn set_constitution(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let constitution = body.to_string();
    if constitution.len() > 64 * 1024 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the constitution must be at most 64 KiB",
        );
    }
    match project_repository(&state, &principal)
        .update_project(&project.id, None, None, Some(&constitution), None, None)
        .await
    {
        Ok(true) => Json(json!({"project_id": project.id, "updated": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "project not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn project_context(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    let decisions =
        list_project_rows::<ProjectDecisionRow>(&state, &principal, "decisions", &project.id)
            .await
            .unwrap_or_default();
    Json(json!({
        "project_id": project.id,
        "phase": project.phase,
        "goals": goals.iter().map(goal_json).collect::<Vec<_>>(),
        "decisions": decisions.iter().map(decision_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn list_decisions(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let decisions =
        list_project_rows::<ProjectDecisionRow>(&state, &principal, "decisions", &project.id)
            .await
            .unwrap_or_default();
    Json(json!({"data": decisions.iter().map(decision_json).collect::<Vec<_>>()})).into_response()
}

async fn create_decision(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<CreateDecision>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if body.title.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the title must not be empty");
    }
    let decision = ProjectDecisionRow {
        id: format!("pdec_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        title: body.title.clone(),
        detail: body.detail.clone(),
        options: serde_json::to_string(&body.options).unwrap_or_else(|_| "[]".into()),
        state: "proposed".into(),
        author: body.author.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        decided_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "decisions", &decision).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(decision_json(&decision))).into_response()
}

async fn list_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let events = list_project_rows::<ProjectEventRow>(&state, &principal, "events", &project.id)
        .await
        .unwrap_or_default();
    Json(json!({"data": events.iter().map(event_json).collect::<Vec<_>>()})).into_response()
}

async fn list_goals(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    Json(json!({"data": goals.iter().map(goal_json).collect::<Vec<_>>()})).into_response()
}

async fn create_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<CreateGoal>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if body.title.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the title must not be empty");
    }
    let goal = ProjectGoalRow {
        id: format!("pgoal_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        title: body.title.clone(),
        description: body.description.clone(),
        state: "draft".into(),
        parent_id: body.parent_id.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "goals", &goal).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(goal_json(&goal))).into_response()
}

async fn get_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, goal_id)): Path<(String, String)>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    match goals.into_iter().find(|goal| goal.id == goal_id) {
        Some(goal) => Json(goal_json(&goal)).into_response(),
        None => api_error(StatusCode::NOT_FOUND, "goal not found"),
    }
}

async fn set_goal_node_status(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, goal_id, node_id)): Path<(String, String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    let Some(goal) = goals.into_iter().find(|goal| goal.id == goal_id) else {
        return api_error(StatusCode::NOT_FOUND, "goal not found");
    };
    let status = body.get("status").and_then(Value::as_str).unwrap_or("");
    if status.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the status is required");
    }
    let _ = put_project_row(
        &state,
        &principal,
        "events",
        &ProjectEventRow {
            id: format!("pevt_{}", uuid::Uuid::now_v7().simple()),
            project_id: project.id.clone(),
            seq: 0,
            kind: "goal.node_status".into(),
            actor: None,
            message: Some(format!("{node_id} -> {status}")),
            payload: json!({"goal_id": goal.id, "node": node_id, "status": status}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        },
    )
    .await;
    Json(json!({"goal_id": goal.id, "node": node_id, "status": status})).into_response()
}

async fn create_subgoal(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, goal_id)): Path<(String, String)>,
    Json(body): Json<CreateGoal>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    if !goals.iter().any(|goal| goal.id == goal_id) {
        return api_error(StatusCode::NOT_FOUND, "goal not found");
    }
    if body.title.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the title must not be empty");
    }
    let goal = ProjectGoalRow {
        id: format!("pgoal_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        title: body.title.clone(),
        description: body.description.clone(),
        state: "draft".into(),
        parent_id: Some(goal_id.clone()),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "goals", &goal).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(goal_json(&goal))).into_response()
}

async fn list_approvals(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let approvals =
        list_project_rows::<ProjectApprovalRow>(&state, &principal, "approvals", &project.id)
            .await
            .unwrap_or_default();
    Json(json!({"data": approvals.iter().map(approval_json).collect::<Vec<_>>()})).into_response()
}

async fn resolve_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, approval_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    if resolve(&state, &principal, &project_id).await.is_err() {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    }
    let decision = body
        .get("decision")
        .and_then(Value::as_str)
        .unwrap_or("approved");
    if !matches!(decision, "approved" | "rejected") {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the decision must be approved or rejected",
        );
    }
    let decided_by = body
        .get("decided_by")
        .and_then(Value::as_str)
        .unwrap_or("operator");
    match update_project_row(
        &state,
        &principal,
        "approvals",
        &project_id,
        &approval_id,
        json!({"decision": decision, "decided_by": decided_by}),
    )
    .await
    {
        Ok(true) => Json(json!({"id": approval_id, "decision": decision})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "approval not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_locks(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let locks = list_project_rows::<ProjectLockRow>(&state, &principal, "locks", &project.id)
        .await
        .unwrap_or_default();
    Json(json!({"data": locks.iter().map(lock_json).collect::<Vec<_>>()})).into_response()
}

async fn create_lock(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<CreateLock>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if body.resource.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the resource must not be empty");
    }
    let lock = ProjectLockRow {
        id: format!("plck_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        resource: body.resource.clone(),
        holder: body.holder.clone().unwrap_or_else(|| "operator".into()),
        state: "held".into(),
        detail: body.detail.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        released_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "locks", &lock).await {
        let message = error.to_string();
        let status = if message.contains("already locked") {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        return api_error(status, &message);
    }
    (StatusCode::CREATED, Json(lock_json(&lock))).into_response()
}

async fn release_lock(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, lock_id)): Path<(String, String)>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let locks = list_project_rows::<ProjectLockRow>(&state, &principal, "locks", &project.id)
        .await
        .unwrap_or_default();
    if !locks.iter().any(|lock| lock.id == lock_id) {
        return api_error(StatusCode::NOT_FOUND, "lock not found");
    }
    match update_project_row(
        &state,
        &principal,
        "locks",
        &project.id,
        &lock_id,
        json!({"state": "released"}),
    )
    .await
    {
        Ok(true) => Json(json!({"id": lock_id, "released": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "lock not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_lock_requests(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let requests = list_project_rows::<ProjectLockRequestRow>(
        &state,
        &principal,
        "lock_requests",
        &project.id,
    )
    .await
    .unwrap_or_default();
    Json(json!({"data": requests.iter().map(lock_request_json).collect::<Vec<_>>()}))
        .into_response()
}

async fn create_lock_request(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<CreateLockRequest>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if body.resource.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the resource must not be empty");
    }
    let request = ProjectLockRequestRow {
        id: format!("plrq_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        resource: body.resource.clone(),
        requester: body.requester.clone().unwrap_or_else(|| "operator".into()),
        state: "pending".into(),
        reason: body.reason.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        resolved_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "lock_requests", &request).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(lock_request_json(&request))).into_response()
}

async fn resolve_lock_request(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, request_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let decision = body
        .get("decision")
        .and_then(Value::as_str)
        .unwrap_or("granted");
    if !matches!(decision, "granted" | "denied") {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the decision must be granted or denied",
        );
    }
    let requests = list_project_rows::<ProjectLockRequestRow>(
        &state,
        &principal,
        "lock_requests",
        &project.id,
    )
    .await
    .unwrap_or_default();
    let Some(request) = requests.into_iter().find(|entry| entry.id == request_id) else {
        return api_error(StatusCode::NOT_FOUND, "lock request not found");
    };
    match update_project_row(
        &state,
        &principal,
        "lock_requests",
        &project.id,
        &request_id,
        json!({"state": decision}),
    )
    .await
    {
        Ok(true) => {
            if decision == "granted" {
                let lock = ProjectLockRow {
                    id: format!("plck_{}", uuid::Uuid::now_v7().simple()),
                    project_id: project.id.clone(),
                    resource: request.resource.clone(),
                    holder: request.requester.clone(),
                    state: "held".into(),
                    detail: request.reason.clone(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                    released_at: None,
                };
                let _ = put_project_row(&state, &principal, "locks", &lock).await;
            }
            Json(json!({"id": request_id, "decision": decision})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "lock request not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_handoffs(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let handoffs =
        list_project_rows::<ProjectHandoffRow>(&state, &principal, "handoffs", &project.id)
            .await
            .unwrap_or_default();
    Json(json!({"data": handoffs.iter().map(handoff_json).collect::<Vec<_>>()})).into_response()
}

async fn create_handoff(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<CreateHandoff>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if body.summary.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the summary must not be empty");
    }
    let handoff = ProjectHandoffRow {
        id: format!("phnd_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        from_agent: body.from_agent.clone(),
        to_agent: body.to_agent.clone(),
        summary: body.summary.clone(),
        context: body
            .context
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        state: "pending".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        accepted_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "handoffs", &handoff).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(handoff_json(&handoff))).into_response()
}

async fn accept_handoff(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, handoff_id)): Path<(String, String)>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let handoffs =
        list_project_rows::<ProjectHandoffRow>(&state, &principal, "handoffs", &project.id)
            .await
            .unwrap_or_default();
    if !handoffs.iter().any(|handoff| handoff.id == handoff_id) {
        return api_error(StatusCode::NOT_FOUND, "handoff not found");
    }
    match update_project_row(
        &state,
        &principal,
        "handoffs",
        &project.id,
        &handoff_id,
        json!({"state": "accepted"}),
    )
    .await
    {
        Ok(true) => Json(json!({"id": handoff_id, "accepted": true})).into_response(),
        Ok(false) => api_error(StatusCode::CONFLICT, "the handoff was already resolved"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_claims(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let claims = list_project_rows::<ProjectClaimRow>(&state, &principal, "claims", &project.id)
        .await
        .unwrap_or_default();
    Json(json!({"data": claims.iter().map(claim_json).collect::<Vec<_>>()})).into_response()
}

async fn create_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<CreateClaim>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if body.claim.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the claim must not be empty");
    }
    let claim = ProjectClaimRow {
        id: format!("pclm_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        claim: body.claim.clone(),
        detail: body
            .detail
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        state: "asserted".into(),
        author: body.author.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "claims", &claim).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(claim_json(&claim))).into_response()
}

async fn create_evidence(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, claim_id)): Path<(String, String)>,
    Json(body): Json<CreateEvidence>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let claims = list_project_rows::<ProjectClaimRow>(&state, &principal, "claims", &project.id)
        .await
        .unwrap_or_default();
    if !claims.iter().any(|claim| claim.id == claim_id) {
        return api_error(StatusCode::NOT_FOUND, "claim not found");
    }
    let evidence = ProjectEvidenceRow {
        id: format!("pevd_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        claim_id: claim_id.clone(),
        kind: body.kind.clone().unwrap_or_else(|| "note".into()),
        detail: body
            .detail
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        author: body.author.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = put_project_row(&state, &principal, "evidence", &evidence).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(evidence_json(&evidence))).into_response()
}

async fn list_checkpoints(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let checkpoints =
        list_project_rows::<ProjectCheckpointRow>(&state, &principal, "checkpoints", &project.id)
            .await
            .unwrap_or_default();
    Json(json!({"data": checkpoints.iter().map(checkpoint_json).collect::<Vec<_>>()}))
        .into_response()
}

async fn create_checkpoint(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let checkpoint = ProjectCheckpointRow {
        id: format!("pckp_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        label: body
            .get("label")
            .and_then(Value::as_str)
            .map(str::to_string),
        state: body
            .get("state")
            .cloned()
            .unwrap_or_else(|| json!({}))
            .to_string(),
        diff: body
            .get("diff")
            .cloned()
            .unwrap_or_else(|| json!({}))
            .to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = put_project_row(&state, &principal, "checkpoints", &checkpoint).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(checkpoint_json(&checkpoint))).into_response()
}

async fn restore_checkpoint(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, checkpoint_id)): Path<(String, String)>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let checkpoints =
        list_project_rows::<ProjectCheckpointRow>(&state, &principal, "checkpoints", &project.id)
            .await
            .unwrap_or_default();
    let Some(checkpoint) = checkpoints
        .into_iter()
        .find(|entry| entry.id == checkpoint_id)
    else {
        return api_error(StatusCode::NOT_FOUND, "checkpoint not found");
    };
    let _ = put_project_row(
        &state,
        &principal,
        "events",
        &ProjectEventRow {
            id: format!("pevt_{}", uuid::Uuid::now_v7().simple()),
            project_id: project.id.clone(),
            seq: 0,
            kind: "project.restored".into(),
            actor: None,
            message: Some(checkpoint.label.clone().unwrap_or_default()),
            payload: json!({"checkpoint_id": checkpoint.id}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        },
    )
    .await;
    Json(json!({"checkpoint_id": checkpoint.id, "restored": true})).into_response()
}

async fn list_conflicts(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let conflicts =
        list_project_rows::<ProjectConflictRow>(&state, &principal, "conflicts", &project.id)
            .await
            .unwrap_or_default();
    Json(json!({"data": conflicts.iter().map(conflict_json).collect::<Vec<_>>()})).into_response()
}

async fn create_conflict(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<CreateConflict>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if body.subject.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the subject must not be empty");
    }
    let conflict = ProjectConflictRow {
        id: format!("pcfl_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        kind: body.kind.clone(),
        subject: body.subject.clone(),
        detail: body
            .detail
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        state: "open".into(),
        resolution: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        resolved_at: None,
    };
    if let Err(error) = put_project_row(&state, &principal, "conflicts", &conflict).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(conflict_json(&conflict))).into_response()
}

async fn detect_conflicts(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let locks = list_project_rows::<ProjectLockRow>(&state, &principal, "locks", &project.id)
        .await
        .unwrap_or_default();
    let mut seen: Vec<&str> = Vec::new();
    let mut conflicts = Vec::new();
    for lock in locks.iter().filter(|lock| lock.state == "held") {
        if seen.contains(&lock.resource.as_str()) {
            conflicts.push(lock.resource.clone());
        } else {
            seen.push(&lock.resource);
        }
    }
    Json(json!({"project_id": project.id, "conflicts": conflicts})).into_response()
}

async fn resolve_conflict(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let conflict_id = body
        .get("conflict_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if conflict_id.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the conflict id is required");
    }
    let resolution = body
        .get("resolution")
        .and_then(Value::as_str)
        .unwrap_or("resolved");
    let conflicts =
        list_project_rows::<ProjectConflictRow>(&state, &principal, "conflicts", &project.id)
            .await
            .unwrap_or_default();
    if !conflicts.iter().any(|conflict| conflict.id == conflict_id) {
        return api_error(StatusCode::NOT_FOUND, "conflict not found");
    }
    match update_project_row(
        &state,
        &principal,
        "conflicts",
        &project.id,
        conflict_id,
        json!({"resolution": resolution}),
    )
    .await
    {
        Ok(true) => Json(json!({"id": conflict_id, "resolution": resolution})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "conflict not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn set_phase(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let phase = body.get("phase").and_then(Value::as_str).unwrap_or("");
    if !matches!(phase, "planning" | "building" | "verifying" | "complete") {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the phase must be planning, building, verifying or complete",
        );
    }
    match project_repository(&state, &principal)
        .update_project(&project.id, None, None, None, Some(phase), None)
        .await
    {
        Ok(true) => {
            let _ = put_project_row(
                &state,
                &principal,
                "events",
                &ProjectEventRow {
                    id: format!("pevt_{}", uuid::Uuid::now_v7().simple()),
                    project_id: project.id.clone(),
                    seq: 0,
                    kind: "project.phase".into(),
                    actor: None,
                    message: Some(phase.to_string()),
                    payload: json!({"phase": phase}).to_string(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                },
            )
            .await;
            Json(json!({"project_id": project.id, "phase": phase})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "project not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn completion_check(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    let conflicts =
        list_project_rows::<ProjectConflictRow>(&state, &principal, "conflicts", &project.id)
            .await
            .unwrap_or_default();
    let approvals =
        list_project_rows::<ProjectApprovalRow>(&state, &principal, "approvals", &project.id)
            .await
            .unwrap_or_default();
    let open_conflicts = conflicts.iter().filter(|c| c.state == "open").count();
    let pending_approvals = approvals.iter().filter(|a| a.state == "pending").count();
    let completed = goals
        .iter()
        .filter(|goal| goal.state == "completed")
        .count();
    let total = goals.len();
    let complete = total > 0 && completed == total && open_conflicts == 0 && pending_approvals == 0;
    Json(json!({
        "project_id": project.id,
        "complete": complete,
        "goals": {"total": total, "completed": completed},
        "open_conflicts": open_conflicts,
        "pending_approvals": pending_approvals,
    }))
    .into_response()
}

async fn benchmarks_leaderboard(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let workflow_repository = state
        .workflow_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    let runs = workflow_repository
        .list_workflow_runs(None, 500)
        .await
        .unwrap_or_default();
    let data = runs
        .iter()
        .filter(|run| run.project_id.as_deref() == Some(project.id.as_str()))
        .map(|run| {
            json!({
                "run_id": run.id,
                "state": run.state,
                "created_at": run.created_at,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn canary_probe(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    Json(json!({
        "project_id": project.id,
        "healthy": project.state == "active",
        "goals": goals.len(),
        "probed_at": chrono::Utc::now().to_rfc3339(),
    }))
    .into_response()
}

async fn list_trajectories(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let goals = list_project_rows::<ProjectGoalRow>(&state, &principal, "goals", &project.id)
        .await
        .unwrap_or_default();
    let mut data = Vec::new();
    for goal in goals {
        let steps = list_project_rows::<ProjectTrajectoryRow>(
            &state,
            &principal,
            "trajectories",
            &project.id,
        )
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|step| step.goal_id == goal.id)
        .collect::<Vec<_>>();
        data.push(json!({
            "goal_id": goal.id,
            "title": goal.title,
            "steps": steps.len(),
        }));
    }
    Json(json!({"data": data})).into_response()
}

async fn goal_trajectory(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, goal_id)): Path<(String, String)>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let steps =
        list_project_rows::<ProjectTrajectoryRow>(&state, &principal, "trajectories", &project.id)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|step| step.goal_id == goal_id)
            .collect::<Vec<_>>();
    Json(json!({
        "goal_id": goal_id,
        "data": steps.iter().map(trajectory_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn trajectory_step(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, goal_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let existing =
        list_project_rows::<ProjectTrajectoryRow>(&state, &principal, "trajectories", &project.id)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|step| step.goal_id == goal_id)
            .collect::<Vec<_>>();
    let step = existing.last().map(|entry| entry.step + 1).unwrap_or(0);
    let trajectory = ProjectTrajectoryRow {
        id: format!("ptrj_{}", uuid::Uuid::now_v7().simple()),
        project_id: project.id.clone(),
        goal_id: goal_id.clone(),
        step,
        state: body.to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = put_project_row(&state, &principal, "trajectories", &trajectory).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(trajectory_json(&trajectory))).into_response()
}

async fn replay_trajectory(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, goal_id)): Path<(String, String)>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let steps =
        list_project_rows::<ProjectTrajectoryRow>(&state, &principal, "trajectories", &project.id)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|step| step.goal_id == goal_id)
            .collect::<Vec<_>>();
    Json(json!({
        "goal_id": goal_id,
        "steps": steps.len(),
        "replayable": !steps.is_empty(),
        "data": steps.iter().map(trajectory_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn war_room(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let Ok(project) = resolve(&state, &principal, &project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    let conflicts =
        list_project_rows::<ProjectConflictRow>(&state, &principal, "conflicts", &project.id)
            .await
            .unwrap_or_default();
    let handoffs =
        list_project_rows::<ProjectHandoffRow>(&state, &principal, "handoffs", &project.id)
            .await
            .unwrap_or_default();
    let events = list_project_rows::<ProjectEventRow>(&state, &principal, "events", &project.id)
        .await
        .unwrap_or_default();
    Json(json!({
        "project_id": project.id,
        "phase": project.phase,
        "open_conflicts": conflicts.iter().filter(|c| c.state == "open").count(),
        "pending_handoffs": handoffs.iter().filter(|h| h.state == "pending").count(),
        "recent_events": events.iter().rev().take(20).map(event_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn set_archived(
    state: &AppState,
    principal: &Principal,
    project_id: &str,
    archived: bool,
) -> Response {
    let repository = project_repository(state, principal);
    let Ok(Some(project)) = repository.get_project(project_id).await else {
        return api_error(StatusCode::NOT_FOUND, "project not found");
    };
    if project.archived_at.is_some() == archived {
        return Json(json!({"id": project.id, "archived": archived})).into_response();
    }
    match repository.set_project_archived(&project.id, archived).await {
        Ok(true) => Json(json!({"id": project.id, "archived": archived})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "project not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

pub async fn resolve(
    state: &AppState,
    principal: &Principal,
    project_id: &str,
) -> Result<ProjectRow, Response> {
    match project_repository(state, principal)
        .get_project(project_id)
        .await
    {
        Ok(Some(project)) => Ok(project),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "project not found")),
        Err(error) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.to_string(),
        )),
    }
}

fn project_json(project: &ProjectRow) -> Value {
    let presentation = match project.presentation.as_deref() {
        Some(stored) => serde_json::from_str::<Value>(stored).unwrap_or_else(|_| json!({})),
        None => json!({}),
    };
    json!({
        "id": project.id,
        "project_id": project.id,
        "name": project.name,
        "description": project.description,
        "instructions": project.description.as_deref().unwrap_or(""),
        "presentation": presentation,
        "status": project.state,
        "constitution": serde_json::from_str::<Value>(&project.constitution)
            .unwrap_or(Value::Null),
        "phase": project.phase,
        "state": project.state,
        "owner_id": project.owner_id,
        "company_id": project.company_id,
        "folder": project.folder,
        "created_at": project.created_at,
        "updated_at": project.updated_at,
        "archived_at": project.archived_at,
    })
}

fn decision_json(decision: &ProjectDecisionRow) -> Value {
    json!({
        "id": decision.id,
        "title": decision.title,
        "detail": decision.detail,
        "options": serde_json::from_str::<Value>(&decision.options).unwrap_or(json!([])),
        "state": decision.state,
        "author": decision.author,
        "created_at": decision.created_at,
        "decided_at": decision.decided_at,
    })
}

fn goal_json(goal: &ProjectGoalRow) -> Value {
    json!({
        "id": goal.id,
        "title": goal.title,
        "description": goal.description,
        "state": goal.state,
        "parent_id": goal.parent_id,
        "created_at": goal.created_at,
        "updated_at": goal.updated_at,
        "completed_at": goal.completed_at,
    })
}

fn approval_json(approval: &ProjectApprovalRow) -> Value {
    json!({
        "id": approval.id,
        "kind": approval.kind,
        "subject": approval.subject,
        "detail": serde_json::from_str::<Value>(&approval.detail).unwrap_or(Value::Null),
        "state": approval.state,
        "decided_by": approval.decided_by,
        "decision": approval.decision,
        "created_at": approval.created_at,
        "decided_at": approval.decided_at,
    })
}

fn lock_json(lock: &ProjectLockRow) -> Value {
    json!({
        "id": lock.id,
        "resource": lock.resource,
        "holder": lock.holder,
        "state": lock.state,
        "detail": lock.detail,
        "created_at": lock.created_at,
        "released_at": lock.released_at,
    })
}

fn lock_request_json(request: &ProjectLockRequestRow) -> Value {
    json!({
        "id": request.id,
        "resource": request.resource,
        "requester": request.requester,
        "state": request.state,
        "reason": request.reason,
        "created_at": request.created_at,
        "resolved_at": request.resolved_at,
    })
}

fn handoff_json(handoff: &ProjectHandoffRow) -> Value {
    json!({
        "id": handoff.id,
        "from_agent": handoff.from_agent,
        "to_agent": handoff.to_agent,
        "summary": handoff.summary,
        "context": serde_json::from_str::<Value>(&handoff.context).unwrap_or(Value::Null),
        "state": handoff.state,
        "created_at": handoff.created_at,
        "accepted_at": handoff.accepted_at,
    })
}

fn claim_json(claim: &ProjectClaimRow) -> Value {
    json!({
        "id": claim.id,
        "claim": claim.claim,
        "detail": serde_json::from_str::<Value>(&claim.detail).unwrap_or(Value::Null),
        "state": claim.state,
        "author": claim.author,
        "created_at": claim.created_at,
        "updated_at": claim.updated_at,
    })
}

fn evidence_json(evidence: &ProjectEvidenceRow) -> Value {
    json!({
        "id": evidence.id,
        "claim_id": evidence.claim_id,
        "kind": evidence.kind,
        "detail": serde_json::from_str::<Value>(&evidence.detail).unwrap_or(Value::Null),
        "author": evidence.author,
        "created_at": evidence.created_at,
    })
}

fn conflict_json(conflict: &ProjectConflictRow) -> Value {
    json!({
        "id": conflict.id,
        "kind": conflict.kind,
        "subject": conflict.subject,
        "detail": serde_json::from_str::<Value>(&conflict.detail).unwrap_or(Value::Null),
        "state": conflict.state,
        "resolution": conflict.resolution,
        "created_at": conflict.created_at,
        "resolved_at": conflict.resolved_at,
    })
}

fn checkpoint_json(checkpoint: &ProjectCheckpointRow) -> Value {
    json!({
        "id": checkpoint.id,
        "label": checkpoint.label,
        "state": serde_json::from_str::<Value>(&checkpoint.state).unwrap_or(Value::Null),
        "diff": serde_json::from_str::<Value>(&checkpoint.diff).unwrap_or(Value::Null),
        "created_at": checkpoint.created_at,
    })
}

fn crew_json(member: &ProjectCrewRow) -> Value {
    json!({
        "agent": member.agent,
        "role": member.role,
        "state": member.state,
        "joined_at": member.joined_at,
    })
}

/// The crew read the operator UI consumes.
///
/// `members` is the documented shape (`bot_name`, `role_in_project`, `status`,
/// ...), while the older `data` array is kept so clients written against the
/// first Rust port keep working. Presence wins over the crew row's own state,
/// and a member without a presence row is reported `offline` rather than
/// pretending to be live. `room` stays null: the per-project group room is not
/// reachable from this state, and null is the UI's "no room" answer.
fn crew_envelope(
    project: &ProjectRow,
    crew: &[ProjectCrewRow],
    presence: &[ProjectPresenceRow],
    collaboration: Value,
    locks: &[ProjectLockRow],
    events: &[ProjectEventRow],
) -> Value {
    let members = crew
        .iter()
        .map(|member| {
            let status = presence
                .iter()
                .find(|entry| entry.agent == member.agent)
                .map(|entry| entry.status.clone())
                .unwrap_or_else(|| "offline".into());
            json!({
                "bot_name": member.agent,
                "agent": member.agent,
                "role_in_project": member.role,
                "role": member.role,
                "status": status,
                "state": member.state,
                "current_task_id": Value::Null,
                "blocked_reason": Value::Null,
                "last_activity": member.joined_at,
                "joined_at": member.joined_at,
            })
        })
        .collect::<Vec<_>>();
    let active_locks: Vec<String> = locks
        .iter()
        .filter(|lock| lock.state == "held" && lock.released_at.is_none())
        .map(|lock| format!("{} (by {})", lock.resource, lock.holder))
        .collect();
    let recent_events: Vec<Value> = events.iter().rev().take(20).map(event_json).collect();
    json!({
        "project_id": project.id,
        "phase": project.phase,
        "members": members,
        "room": Value::Null,
        "collaboration": collaboration,
        "shared_memory": {},
        "state": {"phase": project.phase, "state": project.state},
        "active_locks": active_locks,
        "recent_events": recent_events,
        "updated_at": project.updated_at.clone().unwrap_or_else(|| project.created_at.clone()),
        "data": members,
    })
}

fn presence_json(presence: &ProjectPresenceRow) -> Value {
    json!({
        "agent": presence.agent,
        "status": presence.status,
        "last_seen_at": presence.last_seen_at,
    })
}

fn event_json(event: &ProjectEventRow) -> Value {
    json!({
        "id": event.id,
        "seq": event.seq,
        "kind": event.kind,
        "actor": event.actor,
        "message": event.message,
        "payload": serde_json::from_str::<Value>(&event.payload).unwrap_or(Value::Null),
        "created_at": event.created_at,
    })
}

fn trajectory_json(trajectory: &ProjectTrajectoryRow) -> Value {
    json!({
        "id": trajectory.id,
        "goal_id": trajectory.goal_id,
        "step": trajectory.step,
        "state": serde_json::from_str::<Value>(&trajectory.state).unwrap_or(Value::Null),
        "created_at": trajectory.created_at,
    })
}

use phoenix_api_kernel::api_error_json as api_error;

#[cfg(test)]
mod crew_envelope_tests {
    use super::*;

    fn project() -> ProjectRow {
        ProjectRow {
            id: "p1".into(),
            name: "Demo".into(),
            description: None,
            constitution: String::new(),
            phase: "planning".into(),
            state: "active".into(),
            owner_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: Some("2026-01-02T00:00:00Z".into()),
            archived_at: None,
            company_id: None,
            folder: None,
            presentation: None,
        }
    }

    fn crew(agent: &str, role: Option<&str>) -> ProjectCrewRow {
        ProjectCrewRow {
            project_id: "p1".into(),
            agent: agent.into(),
            role: role.map(str::to_owned),
            state: "active".into(),
            joined_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn presence(agent: &str, status: &str) -> ProjectPresenceRow {
        ProjectPresenceRow {
            project_id: "p1".into(),
            agent: agent.into(),
            status: status.into(),
            last_seen_at: "2026-01-03T00:00:00Z".into(),
        }
    }

    fn lock(
        resource: &str,
        holder: &str,
        state: &str,
        released_at: Option<&str>,
    ) -> ProjectLockRow {
        ProjectLockRow {
            id: format!("lock-{resource}"),
            project_id: "p1".into(),
            resource: resource.into(),
            holder: holder.into(),
            state: state.into(),
            detail: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            released_at: released_at.map(str::to_owned),
        }
    }

    fn event(seq: i64, message: &str) -> ProjectEventRow {
        ProjectEventRow {
            id: format!("event-{seq}"),
            project_id: "p1".into(),
            seq,
            kind: "note".into(),
            actor: Some("alice".into()),
            message: Some(message.into()),
            payload: "{}".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn the_crew_envelope_carries_the_fields_the_inspector_reads() {
        let envelope = crew_envelope(
            &project(),
            &[crew("alice", Some("lead"))],
            &[presence("alice", "online")],
            json!({"orchestration_mode": "mention"}),
            &[
                lock("repo", "alice", "held", None),
                lock("db", "bob", "held", Some("2026-01-01T00:00:00Z")),
            ],
            &[event(1, "started"), event(2, "shipped")],
        );
        assert_eq!(envelope["project_id"], "p1");
        assert_eq!(envelope["members"][0]["bot_name"], "alice");
        assert_eq!(envelope["members"][0]["role_in_project"], "lead");
        assert_eq!(envelope["members"][0]["status"], "online");
        // The legacy envelope still names the same member.
        assert_eq!(envelope["data"][0]["agent"], "alice");
        assert_eq!(envelope["collaboration"]["orchestration_mode"], "mention");
        // Only the unreleased lock is active.
        assert_eq!(envelope["active_locks"].as_array().unwrap().len(), 1);
        assert_eq!(envelope["active_locks"][0], "repo (by alice)");
        // Recent events are newest first.
        assert_eq!(envelope["recent_events"][0]["seq"], 2);
        assert_eq!(envelope["updated_at"], "2026-01-02T00:00:00Z");
    }

    #[test]
    fn a_member_without_presence_is_offline_and_a_missing_stamp_falls_back_to_created_at() {
        let mut project = project();
        project.updated_at = None;
        let envelope = crew_envelope(
            &project,
            &[crew("bob", None)],
            &[],
            json!({"orchestration_mode": "mention"}),
            &[],
            &[],
        );
        assert_eq!(envelope["members"][0]["status"], "offline");
        assert!(envelope["members"][0]["role_in_project"].is_null());
        assert_eq!(envelope["updated_at"], "2026-01-01T00:00:00Z");
        assert_eq!(envelope["room"], Value::Null);
    }
}

#[cfg(test)]
mod project_projection_tests {
    use super::*;

    fn stored_project() -> ProjectRow {
        ProjectRow {
            id: "prj_1".into(),
            name: "Demo".into(),
            description: Some("details".into()),
            constitution: "{}".into(),
            phase: "planning".into(),
            state: "active".into(),
            owner_id: Some("owner".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
            company_id: Some("company-1".into()),
            folder: Some("sandbox/demo".into()),
            presentation: Some(r#"{"theme":"dark"}"#.into()),
        }
    }

    #[test]
    fn the_projection_reports_the_fields_the_row_stores() {
        let body = project_json(&stored_project());
        assert_eq!(body["folder"], "sandbox/demo");
        assert_eq!(body["company_id"], "company-1");
        assert_eq!(body["presentation"]["theme"], "dark");
        // Keys existing consumers already read keep their meaning.
        assert_eq!(body["project_id"], "prj_1");
        assert_eq!(body["instructions"], "details");
    }

    #[test]
    fn a_row_without_stored_company_or_folder_projects_them_as_null() {
        let mut project = stored_project();
        project.company_id = None;
        project.folder = None;
        let body = project_json(&project);
        assert!(body["company_id"].is_null());
        assert!(body["folder"].is_null());
    }

    #[test]
    fn missing_or_unparsable_presentation_projects_as_an_empty_object() {
        let mut project = stored_project();
        project.presentation = None;
        assert_eq!(project_json(&project)["presentation"], json!({}));
        project.presentation = Some("not-json".into());
        assert_eq!(project_json(&project)["presentation"], json!({}));
    }
}

#[cfg(test)]
mod project_conversation_tests {
    use super::*;

    fn project(folder: Option<&str>) -> ProjectRow {
        ProjectRow {
            id: "prj_1".into(),
            name: "Demo".into(),
            description: None,
            constitution: String::new(),
            phase: "planning".into(),
            state: "active".into(),
            owner_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
            company_id: None,
            folder: folder.map(str::to_owned),
            presentation: None,
        }
    }

    #[test]
    fn only_a_non_empty_folder_is_a_project_key() {
        assert_eq!(
            project_folder(&project(Some(" C:/work/demo "))),
            Some("C:/work/demo")
        );
        assert_eq!(project_folder(&project(Some("   "))), None);
        assert_eq!(project_folder(&project(None)), None);
    }

    #[test]
    fn a_project_lists_the_conversations_recorded_under_its_folder() {
        assert!(thread_in_project("C:/work/demo", Some("C:/work/demo")));
        assert!(thread_in_project("C:/work/demo", Some(" C:/work/demo ")));
        assert!(!thread_in_project("C:/work/demo", Some("C:/work/other")));
        assert!(!thread_in_project("C:/work/demo", Some("")));
        assert!(!thread_in_project("C:/work/demo", None));
    }

    fn thread(id: &str, title: Option<&str>, updated_at: &str) -> ThreadRow {
        ThreadRow {
            id: id.into(),
            title: title.map(str::to_owned),
            workspace: Some("C:/work/demo".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: updated_at.into(),
        }
    }

    #[test]
    fn a_conversation_row_keeps_the_stored_fields_and_adds_bot_and_count() {
        let row = project_thread_row(
            thread("thr_1", Some("Plan"), "2026-01-02T00:00:00Z"),
            Some("coder".into()),
            4,
        );
        let value = serde_json::to_value(&row).unwrap();
        // The fields existing consumers read keep their meaning...
        assert_eq!(value["id"], "thr_1");
        assert_eq!(value["title"], "Plan");
        assert_eq!(value["workspace"], "C:/work/demo");
        assert_eq!(value["created_at"], "2026-01-01T00:00:00Z");
        assert_eq!(value["updated_at"], "2026-01-02T00:00:00Z");
        // ...and the two new facts are on the same row.
        assert_eq!(value["bot_name"], "coder");
        assert_eq!(value["message_count"], 4);
        let object = value.as_object().unwrap();
        assert_eq!(
            object.len(),
            7,
            "the projection is exactly the seven documented fields"
        );
    }

    #[test]
    fn an_unbound_empty_conversation_reports_null_bot_and_zero_messages() {
        let row = project_thread_row(thread("thr_2", None, ""), None, 0);
        let value = serde_json::to_value(&row).unwrap();
        // Null is "no bot bound", and 0 is a measured count - neither is an
        // unknown smuggled in as a default.
        assert!(value["bot_name"].is_null());
        assert_eq!(value["message_count"], 0);
        assert!(value["title"].is_null());
        assert_eq!(value["updated_at"], "");
    }

    #[test]
    fn the_default_project_folder_sits_under_the_first_workspace_root() {
        let roots = vec![
            std::path::PathBuf::from("C:/allowed/one"),
            std::path::PathBuf::from("C:/allowed/two"),
        ];
        let folder = default_project_folder(&roots, "prj_1");
        assert!(
            folder.is_some(),
            "a configured root yields a default folder"
        );
        if let Some(folder) = folder {
            let path = std::path::PathBuf::from(&folder);
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some("prj_1")
            );
            assert_eq!(
                path.parent()
                    .and_then(|parent| parent.file_name())
                    .and_then(|name| name.to_str()),
                Some("projects")
            );
            // The second root is not silently mixed in: one project, one folder.
            assert!(!folder.contains("two"));
        }
    }

    #[test]
    fn no_workspace_root_means_no_default_project_folder() {
        // Without a configured root there is no honest default, so the project
        // stays folder-less until the operator picks one - never a hardcoded path.
        assert_eq!(default_project_folder(&[], "prj_1"), None);
    }

    #[test]
    fn a_relative_configured_root_is_anchored_to_an_absolute_folder() {
        let roots = vec![std::path::PathBuf::from(".")];
        let folder = default_project_folder(&roots, "prj_1");
        assert!(folder.is_some(), "a relative root is still a usable root");
        if let Some(folder) = folder {
            assert!(std::path::Path::new(&folder).is_absolute());
            assert!(folder.replace('\\', "/").ends_with("projects/prj_1"));
        }
    }
}

#[cfg(test)]
mod collaboration_command_tests {
    use super::*;
    use async_trait::async_trait;
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex, MutexGuard};

    /// In-memory [`ProjectRepository`] that can fail one row family's writes on
    /// demand, so a partial collaboration failure is reproducible without a
    /// datastore. Crew and presence rows are keyed the way the real repository
    /// keys them (`{project_id}:{agent}`); every other family uses `id`.
    #[derive(Debug, Clone, Default)]
    struct FakeProjectRepository {
        rows: Arc<Mutex<HashMap<(String, String), Value>>>,
        projects: Arc<Mutex<HashSet<String>>>,
        fail_put: Option<&'static str>,
    }

    impl FakeProjectRepository {
        fn failing_puts(kind: &'static str) -> Self {
            Self {
                fail_put: Some(kind),
                ..Self::default()
            }
        }

        fn rows(&self) -> MutexGuard<'_, HashMap<(String, String), Value>> {
            self.rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        fn projects(&self) -> MutexGuard<'_, HashSet<String>> {
            self.projects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        fn key(kind: &str, project_id: &str, id: &str) -> (String, String) {
            let id = if matches!(kind, "crew" | "presence") {
                format!("{project_id}:{id}")
            } else {
                id.to_owned()
            };
            (kind.to_owned(), id)
        }

        fn row_key(kind: &str, row: &Value) -> (String, String) {
            let project_id = row
                .get("project_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let id = row
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| row.get("agent").and_then(Value::as_str))
                .unwrap_or("row");
            Self::key(kind, project_id, id)
        }
    }

    #[async_trait]
    impl ProjectRepository for FakeProjectRepository {
        fn scoped_to(&self, _owner_id: &str) -> Arc<dyn ProjectRepository> {
            Arc::new(self.clone())
        }

        async fn create_project(&self, _project: &ProjectRow) -> phoenix_core::Result<()> {
            Ok(())
        }

        async fn upsert_project(&self, _project: &ProjectRow) -> phoenix_core::Result<()> {
            Ok(())
        }

        async fn get_project(&self, id: &str) -> phoenix_core::Result<Option<ProjectRow>> {
            if !self.projects().contains(id) {
                return Ok(None);
            }
            let mut project = project();
            project.id = id.to_owned();
            Ok(Some(project))
        }

        async fn get_project_by_name(
            &self,
            _name: &str,
        ) -> phoenix_core::Result<Option<ProjectRow>> {
            Ok(None)
        }

        async fn list_projects(&self, _limit: usize) -> phoenix_core::Result<Vec<ProjectRow>> {
            Ok(Vec::new())
        }

        async fn update_project(
            &self,
            _id: &str,
            _name: Option<&str>,
            _description: Option<&str>,
            _constitution: Option<&str>,
            _phase: Option<&str>,
            _state: Option<&str>,
        ) -> phoenix_core::Result<bool> {
            Ok(false)
        }

        async fn set_project_archived(
            &self,
            _id: &str,
            _archived: bool,
        ) -> phoenix_core::Result<bool> {
            Ok(false)
        }

        async fn remove_project(&self, id: &str) -> phoenix_core::Result<bool> {
            Ok(self.projects().remove(id))
        }

        async fn list_domain_rows(
            &self,
            kind: &str,
            _project_id: &str,
        ) -> phoenix_core::Result<Vec<Value>> {
            let rows = self.rows();
            let mut matching = rows
                .iter()
                .filter(|((stored_kind, _), _)| stored_kind == kind)
                .map(|((_, id), row)| (id.clone(), row.clone()))
                .collect::<Vec<_>>();
            matching.sort_by(|left, right| left.0.cmp(&right.0));
            Ok(matching.into_iter().map(|(_, row)| row).collect())
        }

        async fn put_domain_row(&self, kind: &str, row: Value) -> phoenix_core::Result<()> {
            if self.fail_put == Some(kind) {
                return Err(phoenix_core::PhoenixError::Storage(format!(
                    "injected {kind} write failure"
                )));
            }
            let key = Self::row_key(kind, &row);
            self.rows().insert(key, row);
            Ok(())
        }

        async fn update_domain_row(
            &self,
            kind: &str,
            project_id: &str,
            id: &str,
            patch: Value,
        ) -> phoenix_core::Result<bool> {
            let key = Self::key(kind, project_id, id);
            let mut rows = self.rows();
            let Some(row) = rows.get_mut(&key) else {
                return Ok(false);
            };
            if let (Some(target), Some(source)) = (row.as_object_mut(), patch.as_object()) {
                for (key, value) in source {
                    target.insert(key.clone(), value.clone());
                }
            }
            Ok(true)
        }

        async fn remove_domain_row(
            &self,
            kind: &str,
            project_id: &str,
            id: &str,
        ) -> phoenix_core::Result<bool> {
            Ok(self
                .rows()
                .remove(&Self::key(kind, project_id, id))
                .is_some())
        }
    }

    fn project() -> ProjectRow {
        ProjectRow {
            id: "p1".into(),
            name: "Demo".into(),
            description: None,
            constitution: String::new(),
            phase: "planning".into(),
            state: "active".into(),
            owner_id: Some("owner".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
            company_id: None,
            folder: None,
            presentation: None,
        }
    }

    fn members(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    fn applied(command: CollaborationCommand) -> CollaborationUpdate {
        match command {
            CollaborationCommand::Applied(update) => *update,
            other => panic!("expected an applied command, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_crew_write_failure_names_crew_failed_and_settings_committed() {
        let repository = FakeProjectRepository::failing_puts("crew");
        let patch = json!({"members": ["alice"], "orchestration_mode": "quorum"});
        let update = applied(
            apply_collaboration_update(
                &repository,
                &project(),
                Some(&members(&["alice"])),
                &patch,
                None,
            )
            .await,
        );
        assert!(!update.succeeded());
        assert_eq!(update.crew.status, CollaborationPartStatus::Failed);
        assert!(update
            .crew
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("injected crew"));
        // Nothing was added, and that is what the part reports.
        assert_eq!(update.crew.committed.as_ref().unwrap()["added"], json!([]));
        assert_eq!(update.settings.status, CollaborationPartStatus::Committed);
        assert_eq!(
            update.settings.committed.as_ref().unwrap()["orchestration_mode"],
            "quorum"
        );
        assert_eq!(update.version, 1);
    }

    #[tokio::test]
    async fn a_settings_write_failure_names_settings_failed_and_crew_committed() {
        let repository = FakeProjectRepository::failing_puts("collaboration");
        let patch = json!({"members": ["alice"], "mention_policy": "advisory"});
        let update = applied(
            apply_collaboration_update(
                &repository,
                &project(),
                Some(&members(&["alice"])),
                &patch,
                None,
            )
            .await,
        );
        assert!(!update.succeeded());
        assert_eq!(update.crew.status, CollaborationPartStatus::Committed);
        assert_eq!(
            update.crew.committed.as_ref().unwrap()["added"],
            json!(["alice"])
        );
        // The crew row really is in the store after the partial failure.
        assert!(repository
            .rows()
            .contains_key(&FakeProjectRepository::key("crew", "p1", "alice")));
        assert_eq!(update.settings.status, CollaborationPartStatus::Failed);
        assert!(update
            .settings
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("injected collaboration"));
        // The failed settings write did not advance the version.
        assert_eq!(update.version, 0);
    }

    #[tokio::test]
    async fn a_stale_version_is_a_typed_conflict_and_writes_nothing() {
        let repository = FakeProjectRepository::default();
        repository
            .put_domain_row(
                "collaboration",
                json!({"id": "settings", "project_id": "p1", "version": 3, "orchestration_mode": "mention"}),
            )
            .await
            .unwrap();
        let patch = json!({"members": ["bob"], "orchestration_mode": "parallel"});
        let command = apply_collaboration_update(
            &repository,
            &project(),
            Some(&members(&["bob"])),
            &patch,
            Some(2),
        )
        .await;
        match command {
            CollaborationCommand::StaleVersion { expected, current } => {
                assert_eq!(expected, 2);
                assert_eq!(current, 3);
            }
            other => panic!("expected a stale-version conflict, got {other:?}"),
        }
        // No crew write and no settings write happened.
        assert!(repository.rows().keys().all(|(kind, _)| kind != "crew"));
        let settings = repository
            .list_domain_rows("collaboration", "p1")
            .await
            .unwrap();
        assert_eq!(settings[0]["orchestration_mode"], "mention");
        assert_eq!(settings[0]["version"], 3);
    }

    #[tokio::test]
    async fn a_fully_successful_update_commits_both_parts_and_bumps_the_version() {
        let repository = FakeProjectRepository::default();
        let patch = json!({"members": ["alice"], "orchestration_mode": "quorum"});
        let update = applied(
            apply_collaboration_update(
                &repository,
                &project(),
                Some(&members(&["alice"])),
                &patch,
                Some(0),
            )
            .await,
        );
        assert!(update.succeeded());
        assert_eq!(update.crew.status, CollaborationPartStatus::Committed);
        assert_eq!(update.settings.status, CollaborationPartStatus::Committed);
        assert_eq!(update.version, 1);
        let settings = repository
            .list_domain_rows("collaboration", "p1")
            .await
            .unwrap();
        assert_eq!(settings[0]["orchestration_mode"], "quorum");
        // Untouched keys keep the documented defaults.
        assert_eq!(settings[0]["mention_policy"], "strict");
        assert_eq!(settings[0]["version"], 1);
        assert!(repository
            .rows()
            .contains_key(&FakeProjectRepository::key("crew", "p1", "alice")));
    }

    #[tokio::test]
    async fn adding_agents_returns_a_name_only_for_each_stored_row() {
        let repository = FakeProjectRepository::default();
        let body = json!({
            "role": "member",
            "agent": "alice",
            "agents": ["bob", {"name": "carol", "role": "lead"}],
        });
        let added = add_crew_rows(&repository, "p1", &body).await.unwrap();
        assert_eq!(added, vec!["alice", "bob", "carol"]);
        let rows = repository.rows();
        for agent in ["alice", "bob", "carol"] {
            assert!(rows.contains_key(&FakeProjectRepository::key("crew", "p1", agent)));
        }
        assert_eq!(rows.len(), 3);
    }

    #[tokio::test]
    async fn a_crew_write_failure_is_returned_instead_of_a_false_success() {
        let repository = FakeProjectRepository::failing_puts("crew");
        let body = json!({"agent": "alice"});
        let error = add_crew_rows(&repository, "p1", &body).await.unwrap_err();
        assert!(error.to_string().contains("injected crew"));
        // The handler only answers added:true on Ok; a failed write stores nothing.
        assert!(repository.rows().is_empty());
    }

    #[tokio::test]
    async fn an_empty_add_agent_request_writes_nothing() {
        let repository = FakeProjectRepository::default();
        let added = add_crew_rows(&repository, "p1", &json!({})).await.unwrap();
        assert!(added.is_empty());
        assert!(repository.rows().is_empty());
    }

    #[tokio::test]
    async fn a_settings_only_update_never_touches_the_crew() {
        let repository = FakeProjectRepository::default();
        repository
            .put_domain_row(
                "crew",
                json!({"project_id": "p1", "agent": "alice", "role": null, "state": "active", "joined_at": "2026-01-01T00:00:00Z"}),
            )
            .await
            .unwrap();
        let update = applied(
            apply_collaboration_update(
                &repository,
                &project(),
                None,
                &json!({"lock_policy": "strict"}),
                None,
            )
            .await,
        );
        assert!(update.succeeded());
        assert_eq!(update.crew.status, CollaborationPartStatus::NotRequested);
        assert_eq!(update.settings.status, CollaborationPartStatus::Committed);
        assert!(repository
            .rows()
            .contains_key(&FakeProjectRepository::key("crew", "p1", "alice")));
    }

    #[tokio::test]
    async fn delete_removes_the_project_and_a_second_delete_is_not_found() {
        let repository = FakeProjectRepository::default();
        repository.projects().insert("p1".into());
        let response = delete_project_row(&repository, "p1").await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        // The row is gone, so the project cannot reappear in the list.
        assert!(!repository.projects().contains("p1"));
        let response = delete_project_row(&repository, "p1").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
