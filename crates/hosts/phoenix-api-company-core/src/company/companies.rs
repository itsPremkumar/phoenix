use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};

use phoenix_company_workspace::work::{CompanyWorkBoard, NewWorkItem};
use phoenix_core::{TaskId, TaskState};
use phoenix_storage_surrealdb::company_os::{
    basis, new_id, now_ts, state as company_state, tier, ApprovalRequest, CompanyDoc,
    CompanyMetrics, Employment, ProjectLink, TickRecord, WorkItemLink,
};
use phoenix_storage_surrealdb::{BotRow, GroupMessageRow, GroupRow};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::company_blueprints::{
    archetype_catalogue_rows, blueprint_for, display_from_handle, Blueprint, BlueprintSpec, Planned,
};
use crate::{api_error, memory_owner_for_principal, AppState, Principal};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/companies/archetypes", get(list_archetypes))
        .route("/api/companies/preview", post(preview_blueprint))
        .route("/api/companies/{slug}/charter", patch(patch_charter))
        .route("/api/companies/{slug}", delete(delete_company))
        .route("/api/companies/{slug}/state", post(set_state))
        .route("/api/companies/{slug}/archive", post(archive_company))
        .route("/api/companies/{slug}/overview", get(overview))
        .route("/api/companies/{slug}/metrics", get(metrics_endpoint))
        .route("/api/companies/{slug}/org", get(org_endpoint))
        .route(
            "/api/companies/{slug}/work",
            get(list_work).post(create_work_item),
        )
        .route(
            "/api/companies/{slug}/work/{task_id}/move",
            post(move_work_item),
        )
        .route(
            "/api/companies/{slug}/loop",
            get(loop_history).patch(set_loop_policy),
        )
        .route("/api/companies/{slug}/loop/tick", post(run_tick))
        .route("/api/companies/{slug}/loop/rituals", get(loop_rituals))
        .route("/api/companies/{slug}/projects", post(attach_project))
        .route("/api/companies/{slug}/projects/index", post(index_projects))
        .route(
            "/api/companies/{slug}/groups",
            get(list_company_groups).post(create_company_group),
        )
        .route(
            "/api/companies/{slug}/announce",
            post(announce_to_company_group),
        )
        .route("/api/companies/{slug}/schedules", post(attach_schedule))
        .route("/api/companies/{slug}/approvals", get(list_approvals))
        .route(
            "/api/companies/{slug}/approvals/{approval_id}",
            get(get_approval),
        )
        .route(
            "/api/companies/{slug}/approvals/{approval_id}/reject",
            post(reject_approval),
        )
        .route(
            "/api/companies/{slug}/approvals/{approval_id}/approve",
            post(approve_approval),
        )
        .route(
            "/api/companies/{slug}/employees/{handle}",
            get(employee_detail),
        )
        .route("/api/companies/{slug}/objectives", post(add_objective))
        .route(
            "/api/companies/{slug}/objectives/{objective_id}",
            delete(delete_objective),
        )
        .route(
            "/api/companies/{slug}/employees/clone",
            post(clone_employee),
        )
        .route(
            "/api/companies/{slug}/employees/terminate",
            post(terminate_employee),
        )
        .route(
            "/api/companies/{slug}/employees/promote",
            post(promote_employee),
        )
        .route(
            "/api/companies/{slug}/employees/review",
            post(review_employee),
        )
}

pub(crate) type RouteError = (StatusCode, String);

#[derive(Debug, Deserialize)]
pub(crate) struct CreateCompanyRequest {
    pub prompt: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub archetype: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub vision: String,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default = "default_tier")]
    pub autonomy_tier: String,
    #[serde(default)]
    pub budget_total_usd: Option<f64>,
    #[serde(default)]
    pub budget_daily_usd: Option<f64>,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default = "default_hire")]
    pub hire: bool,
    #[serde(default)]
    pub legacy_charter: Option<String>,
}

fn fail(status: StatusCode, detail: impl Into<String>) -> RouteError {
    (status, detail.into())
}

fn respond(error: RouteError) -> Response {
    api_error(error.0, error.1)
}

pub(crate) fn owner_of(principal: &Principal) -> String {
    memory_owner_for_principal(principal)
}

fn company_json(doc: &CompanyDoc) -> Value {
    serde_json::to_value(doc).expect("a company document serializes to JSON")
}

pub(crate) fn legacy_company_json(doc: &CompanyDoc) -> Value {
    json!({
        "id": doc.company_id,
        "name": doc.name,
        "slug": doc.company_id,
        "charter": doc.charter.mission,
        "state": if doc.state == company_state::ARCHIVED { "archived" } else { "active" },
        "owner_id": doc.owner_id,
        "created_at": chrono::DateTime::from_timestamp_millis((doc.created_at * 1000.0) as i64)
            .map(|value| value.to_rfc3339()),
        "updated_at": chrono::DateTime::from_timestamp_millis((doc.updated_at * 1000.0) as i64)
            .map(|value| value.to_rfc3339()),
        "archived_at": doc.archived_at,
    })
}

pub async fn list_company_docs(
    state: &AppState,
    owner: &str,
    limit: usize,
) -> Result<Vec<CompanyDoc>, RouteError> {
    let repository = state.company_os().ok_or_else(|| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "SurrealDB Company OS repository is not configured.",
        )
    })?;
    let mut docs = Vec::new();
    for id in repository.list_company_ids(owner).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The company store could not be read: {error}"),
        )
    })? {
        if let Some(doc) = repository
            .get_company_doc(owner, &id)
            .await
            .map_err(|error| {
                fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("The company store could not be read: {error}"),
                )
            })?
        {
            docs.push(doc);
        }
    }
    let legacy = state.store.list_companies(500).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The legacy company store could not be read: {error}"),
        )
    })?;
    for row in legacy {
        let belongs_to_owner = row.owner_id.as_deref() == Some(owner)
            || (owner == phoenix_storage_surrealdb::configured_owner()
                && row.owner_id.as_deref().is_none_or(str::is_empty));
        if !belongs_to_owner || docs.iter().any(|doc| doc.company_id == row.id) {
            continue;
        }
        let doc = CompanyDoc::from_legacy_row(
            &row.id,
            owner,
            &row.name,
            &row.charter,
            &row.state,
            &row.created_at,
        );
        repository.save_company_doc(&doc).await.map_err(|error| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The legacy company could not be imported: {error}"),
            )
        })?;
        docs.push(doc);
    }
    docs.sort_by(|left, right| right.created_at.total_cmp(&left.created_at));
    docs.truncate(limit.clamp(1, 500));
    Ok(docs)
}

pub(crate) async fn create_company_doc(
    state: &AppState,
    owner: &str,
    request: CreateCompanyRequest,
) -> Result<(CompanyDoc, Value), RouteError> {
    if request.prompt.trim().len() < 5 {
        return Err(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "prompt must be at least 5 characters",
        ));
    }
    if !valid_tier(&request.autonomy_tier) {
        return Err(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "autonomy_tier is not recognized",
        ));
    }
    let legacy_charter = request.legacy_charter;
    let name = if request.name.trim().is_empty() {
        default_create_name()
    } else {
        request.name.trim().to_string()
    };
    let blueprint = blueprint_for(BlueprintSpec {
        name,
        mission: request.prompt,
        archetype: request.archetype,
        description: request.description,
        vision: request.vision,
        values: request.values,
        autonomy_tier: request.autonomy_tier,
        budget_total_usd: request.budget_total_usd,
        budget_daily_usd: request.budget_daily_usd,
        currency: request.currency,
    });
    let mut doc = CompanyDoc::default_company();
    doc.company_id = new_id("co");
    doc.owner_id = owner.to_string();
    doc.name = blueprint.name;
    doc.archetype = blueprint.archetype;
    doc.description = blueprint.description;
    doc.charter = blueprint.charter;
    if let Some(legacy_charter) = legacy_charter {
        doc.charter.mission = legacy_charter;
    }
    doc.roles = blueprint.roles;
    doc.units = blueprint.units;
    doc.accountabilities = blueprint.accountabilities;
    doc.objectives = blueprint.objectives;
    doc.cost.budget_total_usd = doc.charter.budget_total_usd;
    doc.cost.budget_daily_usd = doc.charter.budget_daily_usd;
    doc.loop_policy.daily_cost_ceiling_usd = doc.charter.budget_daily_usd;

    let hire_report = json!({
        "skipped": true,
        "requested": request.hire,
        "reason": "Company creation only proposes workforce roles. Create bot profiles through Bots, then assign them from company Workforce.",
        "proposed_roles": blueprint.employees.len(),
    });
    doc.touch();
    let repository = state.company_os().ok_or_else(|| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "SurrealDB Company OS repository is not configured.",
        )
    })?;
    repository.save_company_doc(&doc).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The company could not be saved: {error}"),
        )
    })?;
    Ok((doc, hire_report))
}

fn reachable(work: &Value) -> bool {
    work.get("reachable").and_then(Value::as_bool) == Some(true)
}

/// The company work board over the caller's owner scope.
///
/// The workspace capability owns the work-item commands and their projection;
/// the host only composes it from the shared store.
fn company_work_board(state: &AppState, owner: &str) -> CompanyWorkBoard {
    CompanyWorkBoard::from_store(state.store.scoped_to(owner))
}

/// Refresh `doc.work_items` from the card rows that back them.
///
/// The stored links stay when the board cannot be read: a projection failure
/// degrades to what the document already knew instead of hiding every item.
async fn project_company_work(state: &AppState, doc: &mut CompanyDoc) {
    let board = company_work_board(state, &doc.owner_id);
    match board.project(&doc.company_id, &doc.work_items).await {
        Ok(items) => doc.work_items = items,
        Err(error) => tracing::warn!(
            company = %doc.company_id,
            %error,
            "the company work projection could not be refreshed"
        ),
    }
}

pub(crate) async fn load_company(
    state: &AppState,
    owner: &str,
    key: &str,
) -> Result<CompanyDoc, RouteError> {
    let mut doc = load_stored_company(state, owner, key).await?;
    project_company_work(state, &mut doc).await;
    Ok(doc)
}

async fn load_stored_company(
    state: &AppState,
    owner: &str,
    key: &str,
) -> Result<CompanyDoc, RouteError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "A company_id is required; no default company is assumed.",
        ));
    }
    match state
        .company_os()
        .ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "SurrealDB Company OS repository is not configured.",
            )
        })?
        .get_company_doc(owner, key)
        .await
    {
        Ok(Some(doc)) => return Ok(doc),
        Ok(None) => {}
        Err(error) => {
            return Err(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company store could not be read: {error}"),
            ));
        }
    }
    let row = match state.store.company_by_slug(key).await {
        Ok(Some(row)) => Some(row),
        Ok(None) => {
            let rows = state.store.list_companies(500).await.map_err(|error| {
                fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("The legacy company store could not be read: {error}"),
                )
            })?;
            rows.into_iter().find(|row| row.id == key)
        }
        Err(error) => {
            return Err(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company store could not be read: {error}"),
            ));
        }
    };
    let Some(row) = row else {
        return Err(fail(
            StatusCode::NOT_FOUND,
            format!("Company '{key}' not found."),
        ));
    };
    if let Some(row_owner) = row.owner_id.as_deref().filter(|value| !value.is_empty()) {
        if row_owner != owner {
            return Err(fail(
                StatusCode::NOT_FOUND,
                format!("Company '{key}' not found."),
            ));
        }
    }
    if let Some(doc) = state
        .company_os()
        .ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "SurrealDB Company OS repository is not configured.",
            )
        })?
        .get_company_doc(owner, &row.id)
        .await
        .map_err(|error| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company store could not be read: {error}"),
            )
        })?
    {
        return Ok(doc);
    }
    let doc = CompanyDoc::from_legacy_row(
        &row.id,
        owner,
        &row.name,
        &row.charter,
        &row.state,
        &row.created_at,
    );
    state
        .company_os()
        .ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "SurrealDB Company OS repository is not configured.",
            )
        })?
        .save_company_doc(&doc)
        .await
        .map_err(|error| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company store could not be written: {error}"),
            )
        })?;
    Ok(doc)
}

async fn save_doc(state: &AppState, doc: &CompanyDoc) -> Result<(), RouteError> {
    state
        .company_os()
        .ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "SurrealDB Company OS repository is not configured.",
            )
        })?
        .save_company_doc(doc)
        .await
        .map_err(|error| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company store could not be written: {error}"),
            )
        })
}

async fn append_tick(state: &AppState, owner: &str, tick: &TickRecord) -> Result<(), RouteError> {
    state
        .company_os()
        .ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "SurrealDB Company OS repository is not configured.",
            )
        })?
        .append_company_tick(owner, tick)
        .await
        .map_err(|error| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company ledger could not be written: {error}"),
            )
        })
}

fn parse_json_list(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn bot_profile(bot: &BotRow) -> Value {
    json!({
        "handle": bot.name,
        "display_name": bot.display_name,
        "role": bot.role,
        "department": bot.department,
        "reports_to": Value::Null,
        "status": bot.state,
        "capabilities": parse_json_list(&bot.capabilities),
        "skills": parse_json_list(&bot.skills),
        "toolsets": parse_json_list(&bot.toolsets),
        "model": bot.model,
        "reputation_score": Value::Null,
        "task_stats": json!({}),
        "archived": bot.archived_at.is_some(),
        "version": bot.version,
        "created_at": bot.created_at,
        "updated_at": bot.updated_at,
    })
}

fn hire_outcome(
    handle: &str,
    ok: bool,
    already_existed: bool,
    reason: &str,
    rolled_back: bool,
) -> Value {
    json!({
        "handle": handle,
        "ok": ok,
        "already_existed": already_existed,
        "reason": reason,
        "rolled_back": rolled_back,
    })
}

async fn existing_bot_profile(state: &AppState, planned: &Planned) -> Result<(), Value> {
    let handle = planned.handle.trim().to_lowercase();
    if handle.is_empty() {
        return Err(hire_outcome(
            &handle,
            false,
            false,
            "A hire needs a non-empty handle.",
            false,
        ));
    }
    match state.store.get_bot_by_name(&handle).await {
        Ok(Some(bot)) if bot.state != "archived" => Ok(()),
        Ok(Some(_)) => Err(hire_outcome(
            &handle,
            false,
            false,
            "Archived bot profiles cannot be assigned. Restore the profile through Bots first.",
            false,
        )),
        Ok(None) => Err(hire_outcome(
            &handle,
            false,
            false,
            "No existing bot profile has this handle. Create it through Bots, then assign it to the company.",
            false,
        )),
        Err(error) => Err(hire_outcome(&handle, false, false, &error.to_string(), false)),
    }
}
fn first_backup(doc: &CompanyDoc, unit_id: Option<&str>, handle: &str) -> Option<String> {
    doc.employments
        .iter()
        .find(|peer| {
            peer.unit_id.as_deref() == unit_id
                && peer.agent_handle.trim().to_lowercase() != handle.trim().to_lowercase()
                && peer.is_active()
        })
        .map(|peer| peer.agent_handle.clone())
}

async fn hire_into(state: &AppState, doc: &mut CompanyDoc, planned: &Planned) -> Value {
    let unit_id = {
        let existing = doc
            .units
            .iter()
            .find(|unit| unit.name.eq_ignore_ascii_case(&planned.unit_name));
        match existing {
            Some(unit) => unit.unit_id.clone(),
            None => {
                doc.units
                    .push(phoenix_storage_surrealdb::company_os::OrgUnit {
                        unit_id: new_id("unit"),
                        name: planned.unit_name.clone(),
                        kind: "department".to_string(),
                        parent_unit_id: None,
                        lead_agent_handle: None,
                        purpose: String::new(),
                        room_id: None,
                        board_id: None,
                        role_id: None,
                    });
                doc.units
                    .last()
                    .expect("the unit was just pushed")
                    .unit_id
                    .clone()
            }
        }
    };
    let role_id = {
        let existing = doc
            .roles
            .iter()
            .find(|role| role.title.eq_ignore_ascii_case(&planned.role_title));
        match existing {
            Some(role) => role.role_id.clone(),
            None => {
                doc.roles.push(phoenix_storage_surrealdb::company_os::Role {
                    role_id: new_id("role"),
                    title: planned.role_title.clone(),
                    clearance: planned.clearance.clone(),
                    responsibilities: planned.responsibilities.clone(),
                    capabilities: planned.domain_tags.clone(),
                    decision_authority: planned.decision_authority.clone(),
                    max_concurrent_assignments: planned.max_concurrent_assignments,
                    bot_template: planned.bot_template.clone(),
                });
                doc.roles
                    .last()
                    .expect("the role was just pushed")
                    .role_id
                    .clone()
            }
        }
    };

    let handle = planned.handle.trim().to_lowercase();
    match existing_bot_profile(state, planned).await {
        Err(outcome) => return outcome,
        Ok(()) => {
            if doc.employment(&handle).is_some() {
                return hire_outcome(
                    &handle,
                    false,
                    true,
                    "This bot already has an employment record in this company.",
                    false,
                );
            }
            {
                let backup = first_backup(doc, Some(&unit_id), &handle);
                doc.employments.push(Employment {
                    employment_id: new_id("emp"),
                    agent_handle: handle.clone(),
                    employment_type: planned.employment_type.clone(),
                    status: "active".to_string(),
                    role_id: Some(role_id),
                    unit_id: Some(unit_id.clone()),
                    reports_to_handle: planned.reports_to_handle.clone(),
                    hired_at: now_ts(),
                    backup_agent_handle: backup,
                    review_cadence_days: 30,
                    last_review_at: None,
                    performance_score: None,
                    performance_basis: basis::UNMEASURED.to_string(),
                    notes: String::new(),
                });
            }
            if let Some(unit) = doc.units.iter_mut().find(|unit| unit.unit_id == unit_id) {
                if unit.lead_agent_handle.is_none() {
                    unit.lead_agent_handle = Some(handle.clone());
                }
            }
            return hire_outcome(
                &handle,
                true,
                true,
                "Assigned the existing bot profile.",
                false,
            );
        }
    }
}

async fn workforce_drift(state: &AppState, doc: &CompanyDoc) -> Result<Value, RouteError> {
    let mut missing_profiles: Vec<String> = Vec::new();
    let mut status_counts = Map::new();
    for employment in &doc.employments {
        match state.store.get_bot_by_name(&employment.agent_handle).await {
            Ok(Some(bot)) => {
                let entry = status_counts
                    .entry(bot.state.clone())
                    .or_insert_with(|| json!(0));
                if let Some(count) = entry.as_i64() {
                    *entry = json!(count + 1);
                }
            }
            Ok(None) => missing_profiles.push(employment.agent_handle.clone()),
            Err(error) => {
                return Err(fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("The bot registry could not be read: {error}"),
                ));
            }
        }
    }
    let employed: HashSet<String> = doc
        .employments
        .iter()
        .map(|employment| employment.agent_handle.trim().to_lowercase())
        .collect();
    let bots = state
        .store
        .list_bots(None, None, 500)
        .await
        .map_err(|error| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The bot registry could not be read: {error}"),
            )
        })?;
    let mut unassigned: Vec<String> = bots
        .iter()
        .map(|bot| bot.name.clone())
        .filter(|name| !employed.contains(&name.trim().to_lowercase()))
        .collect();
    unassigned.sort();
    unassigned.truncate(25);
    Ok(json!({
        "employment_count": doc.employments.len(),
        "active_employment_count": doc.active_employments().len(),
        "missing_profile_count": missing_profiles.len(),
        "missing_profiles": missing_profiles,
        "unassigned_bot_count": unassigned.len(),
        "unassigned_bots": unassigned,
        "bot_status_counts": Value::Object(status_counts),
        "measured": true,
    }))
}

pub(crate) async fn list_company_employees(
    state: &AppState,
    owner: &str,
    key: &str,
) -> Result<Value, RouteError> {
    let doc = load_company(state, owner, key).await?;
    let roster = workforce_drift(state, &doc).await?;
    let employments: Vec<Value> = doc
        .employments
        .iter()
        .map(|employment| serde_json::to_value(employment).expect("employment serializes"))
        .collect();
    Ok(json!({
        "employments": employments,
        "count": doc.employments.len(),
        "active_count": doc.active_employments().len(),
        "roster": roster,
    }))
}

async fn employee_detail(
    State(state): State<AppState>,
    Path((slug, handle)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let Some(employment) = doc.employment(&handle) else {
        return respond(fail(
            StatusCode::NOT_FOUND,
            format!("'{handle}' is not an employee of this company."),
        ));
    };
    let profile = match state.store.get_bot_by_name(&employment.agent_handle).await {
        Ok(bot) => bot.as_ref().map(bot_profile),
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The bot registry could not be read: {error}"),
            ));
        }
    };
    Json(json!({
        "employment": employment,
        "role": doc.role(employment.role_id.as_deref()),
        "unit": doc.unit(employment.unit_id.as_deref()),
        "agent_profile": profile,
    }))
    .into_response()
}

const OPEN_COLUMNS: [&str; 7] = [
    "pending",
    "ready",
    "running",
    "waiting_dependency",
    "retrying",
    "verifying",
    "blocked",
];
const READY_COLUMNS: [&str; 2] = ["pending", "ready"];

fn normalize_column(raw: &str) -> Option<TaskState> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "backlog" | "pending" => Some(TaskState::Pending),
        "todo" => Some(TaskState::Ready),
        "in_progress" => Some(TaskState::Running),
        "in_review" => Some(TaskState::Verifying),
        "blocked" => Some(TaskState::Blocked),
        "done" => Some(TaskState::Completed),
        other => TaskState::parse(other),
    }
}

async fn measure_work(state: &AppState, doc: &mut CompanyDoc) -> Value {
    let Some(tasks) = state.tasks() else {
        return json!({
            "reachable": false,
            "error": "The configured work-board database is unavailable.",
        });
    };
    let mut stale: HashSet<String> = HashSet::new();
    for link in doc.work_items.iter_mut() {
        let task_id = match TaskId::from_str(&link.task_id) {
            Ok(task_id) => task_id,
            Err(_) => {
                stale.insert(link.task_id.clone());
                continue;
            }
        };
        match tasks.scoped_to(&doc.owner_id).get_task(task_id).await {
            Err(error) => {
                return json!({
                    "reachable": false,
                    "error": format!("The work board could not be read: {error}"),
                });
            }
            Ok(None) => {
                stale.insert(link.task_id.clone());
            }
            Ok(Some(task)) => {
                link.column = task.state;
                if !task.title.is_empty() {
                    link.title = task.title;
                }
            }
        }
    }
    let measured: Vec<&WorkItemLink> = doc
        .work_items
        .iter()
        .filter(|link| !stale.contains(&link.task_id))
        .collect();
    let count = |predicate: fn(&WorkItemLink) -> bool| {
        measured.iter().filter(|link| predicate(link)).count() as i64
    };
    let open = count(|link| OPEN_COLUMNS.contains(&link.column.as_str()));
    let ready = count(|link| READY_COLUMNS.contains(&link.column.as_str()));
    let blocked = count(|link| link.column == "blocked");
    let in_review = count(|link| link.column == "verifying");
    let done = count(|link| link.column == "completed");
    let unassigned = count(|link| {
        READY_COLUMNS.contains(&link.column.as_str()) && link.assignee_agent_handle.is_none()
    });
    let missing_dod = count(|link| {
        READY_COLUMNS.contains(&link.column.as_str()) && link.definition_of_done.is_empty()
    });
    json!({
        "reachable": true,
        "measured": true,
        "total_items": measured.len() as i64,
        "open_items": open,
        "ready_items": ready,
        "blocked_items": blocked,
        "in_review_items": in_review,
        "done_items": done,
        "unassigned_items": unassigned,
        "items_missing_dod": missing_dod,
        "stale_items": stale.len() as i64,
    })
}

fn company_health(work: &Value) -> Value {
    if !reachable(work) {
        return json!({
            "health_percent": Value::Null,
            "basis": basis::UNMEASURED,
            "reason": "The work board is not readable.",
        });
    }
    let total = work["total_items"].as_i64().unwrap_or(0);
    if total == 0 {
        return json!({
            "health_percent": Value::Null,
            "basis": basis::UNMEASURED,
            "reason": "No work items exist yet, so there is nothing to measure.",
        });
    }
    let total = total as f64;
    let done = work["done_items"].as_i64().unwrap_or(0) as f64;
    let blocked = work["blocked_items"].as_i64().unwrap_or(0) as f64;
    let undod = work["items_missing_dod"].as_i64().unwrap_or(0) as f64;

    let completion = done / total;
    let blocked_ratio = blocked / total;
    let quality = 1.0 - (undod / total);
    let score = 100.0 * (0.5 * completion + 0.25 * quality + 0.25 * (1.0 - blocked_ratio));
    json!({
        "health_percent": (score.clamp(0.0, 100.0) * 10.0).round() / 10.0,
        "basis": basis::DERIVED,
        "components": {
            "completion_ratio": (completion * 10_000.0).round() / 10_000.0,
            "quality_ratio": (quality * 10_000.0).round() / 10_000.0,
            "unblocked_ratio": ((1.0 - blocked_ratio) * 10_000.0).round() / 10_000.0,
        },
        "measured_at": now_ts(),
    })
}

fn cost_status(doc: &CompanyDoc) -> Value {
    let spent = doc.cost.spent_today_usd;
    let ceiling = doc
        .loop_policy
        .daily_cost_ceiling_usd
        .or(doc.cost.budget_daily_usd);
    let utilization = match (spent, ceiling) {
        (Some(spent), Some(ceiling)) if ceiling != 0.0 => {
            Some((spent / ceiling * 100.0 * 100.0).round() / 100.0)
        }
        _ => None,
    };
    json!({
        "spent_today_usd": spent,
        "budget_daily_usd": ceiling,
        "budget_total_usd": doc.cost.budget_total_usd.or(doc.charter.budget_total_usd),
        "utilization_percent": utilization,
        "basis": if spent.is_some() { basis::MEASURED } else { basis::UNMEASURED },
        "measured_run_count": doc.cost.measured_run_count,
        "last_measured_at": doc.cost.last_measured_at,
    })
}

fn build_metrics(doc: &CompanyDoc, work: &Value, health: &Value) -> Value {
    if !reachable(work) {
        let partial = CompanyMetrics {
            headcount: doc.employments.len() as i64,
            measured_at: None,
            ..CompanyMetrics::default()
        };
        return serde_json::to_value(partial).expect("metrics serialize");
    }
    let metrics = CompanyMetrics {
        headcount: doc.employments.len() as i64,
        active_headcount: doc.active_employments().len() as i64,
        project_count: doc.projects.len() as i64,
        active_project_count: doc
            .projects
            .iter()
            .filter(|project| project.status == "active")
            .count() as i64,
        open_work_items: work["open_items"].as_i64().unwrap_or(0),
        blocked_work_items: work["blocked_items"].as_i64().unwrap_or(0),
        in_review_work_items: work["in_review_items"].as_i64().unwrap_or(0),
        completed_work_items: work["done_items"].as_i64().unwrap_or(0),
        room_count: doc.groups.len() as i64,
        schedule_count: doc.schedules.len() as i64,
        objective_count: doc.objectives.len() as i64,
        pending_approvals: doc.pending_approvals().len() as i64,
        health_percent: health["health_percent"].as_f64(),
        health_basis: health["basis"]
            .as_str()
            .unwrap_or(basis::UNMEASURED)
            .to_string(),
        measured_at: Some(now_ts()),
    };
    serde_json::to_value(metrics).expect("metrics serialize")
}

fn run_rituals(doc: &CompanyDoc) -> Value {
    let policy = &doc.loop_policy;
    let configured: [(&str, &str); 4] = [
        ("standup", policy.standup_cadence.as_str()),
        ("review", policy.review_cadence.as_str()),
        ("okr", policy.okr_cadence.as_str()),
        ("board", policy.board_cadence.as_str()),
    ];
    let tables: [&[(&str, f64)]; 4] = [
        &[
            ("hourly", 1.0 / 24.0),
            ("daily", 1.0),
            ("weekly", 7.0),
            ("manual", 0.0),
        ],
        &[
            ("weekly", 7.0),
            ("biweekly", 14.0),
            ("monthly", 30.0),
            ("manual", 0.0),
        ],
        &[("monthly", 30.0), ("quarterly", 91.0), ("manual", 0.0)],
        &[("quarterly", 91.0), ("manual", 0.0)],
    ];
    let mut stamps: Map<String, Value> =
        doc.last_ritual_at.as_object().cloned().unwrap_or_default();
    let mut due: Vec<String> = Vec::new();
    let mut ran: Vec<String> = Vec::new();
    for (index, (name, mode)) in configured.iter().enumerate() {
        let table = tables[index];
        let mut days = 0.0;
        for (cadence, span) in table {
            if *cadence == *mode {
                days = *span;
                break;
            }
        }
        if days <= 0.0 {
            continue;
        }
        let last = stamps.get(*name).and_then(Value::as_f64);
        let is_due = match last {
            None => true,
            Some(last) => (now_ts() - last) >= days * 86_400.0,
        };
        if is_due {
            due.push((*name).to_string());
            stamps.insert((*name).to_string(), json!(now_ts()));
            ran.push((*name).to_string());
        }
    }
    json!({
        "due": due,
        "ran": ran,
        "last_ritual_at": Value::Object(stamps),
        "cadence": {
            "standup": policy.standup_cadence,
            "review": policy.review_cadence,
            "okr": policy.okr_cadence,
            "board": policy.board_cadence,
        },
    })
}

fn org_chart(doc: &CompanyDoc) -> Value {
    let nodes: Vec<Value> = doc
        .employments
        .iter()
        .map(|employment| {
            let role = doc.role(employment.role_id.as_deref());
            let unit = doc.unit(employment.unit_id.as_deref());
            json!({
                "handle": employment.agent_handle,
                "employment_type": employment.employment_type,
                "status": employment.status,
                "reports_to": employment.reports_to_handle,
                "unit_id": employment.unit_id,
                "unit_name": unit.map(|unit| unit.name.clone()),
                "role_title": role.map(|role| role.title.clone()),
                "clearance": role.map(|role| role.clearance.clone()),
                "decision_authority": role.map(|role| role.decision_authority.clone()).unwrap_or_else(Vec::new),
            })
        })
        .collect();
    json!({
        "nodes": nodes,
        "units": doc.units,
        "accountabilities": doc.accountabilities,
    })
}

async fn pre_tick_gate(state: &AppState, doc: &CompanyDoc) -> Option<(String, String)> {
    if !doc.loop_policy.enabled {
        return Some((
            "paused".to_string(),
            "The perpetual loop is not enabled for this company.".to_string(),
        ));
    }
    match doc.state.as_str() {
        company_state::PAUSED | company_state::STOPPED | company_state::ARCHIVED => {
            return Some((
                "paused".to_string(),
                format!("The company is {}.", doc.state),
            ));
        }
        company_state::DRAFT => {
            return Some((
                "paused".to_string(),
                "The company is still a draft; finish setup or set it active.".to_string(),
            ));
        }
        _ => {}
    }
    match state.estop_repository().is_estopped().await {
        Ok(true) => {
            return Some((
                "paused".to_string(),
                "The global kill switch is engaged.".to_string(),
            ));
        }
        Ok(false) => {}
        Err(error) => {
            return Some((
                "paused".to_string(),
                format!(
                    "The emergency-stop state could not be read, so the tick is refused: {error}"
                ),
            ));
        }
    }
    let ceiling = doc
        .loop_policy
        .daily_cost_ceiling_usd
        .or(doc.cost.budget_daily_usd);
    let Some(ceiling) = ceiling else {
        return Some((
            "budget_exhausted".to_string(),
            "No daily spend ceiling is set, so the loop refuses to spend. Declare one to allow autonomous operation."
                .to_string(),
        ));
    };
    if let Some(spent) = doc.cost.spent_today_usd {
        if spent >= ceiling {
            return Some((
                "budget_exhausted".to_string(),
                format!(
                    "Today's measured spend ${spent:.4} has reached the ${ceiling:.4} daily ceiling."
                ),
            ));
        }
    }
    let tolerance = doc.loop_policy.no_progress_tolerance.max(1);
    if doc.consecutive_no_progress_ticks >= tolerance {
        return Some((
            "no_progress".to_string(),
            format!(
                "{} consecutive ticks produced no verified outcome (tolerance {tolerance}). The loop is parked pending a human.",
                doc.consecutive_no_progress_ticks
            ),
        ));
    }
    let window = doc.loop_policy.failure_storm_window.max(1);
    let start = doc.recent_outcomes.len().saturating_sub(window);
    let recent = &doc.recent_outcomes[start..];
    if recent.len() >= 3 {
        let failures = recent.iter().filter(|outcome| *outcome == "failed").count();
        let ratio = failures as f64 / recent.len() as f64;
        if ratio >= doc.loop_policy.failure_storm_threshold {
            return Some((
                "paused".to_string(),
                format!(
                    "{failures}/{} recent actions failed ({:.0}% >= {:.0}%). Autonomy is frozen pending a human.",
                    recent.len(),
                    ratio * 100.0,
                    doc.loop_policy.failure_storm_threshold * 100.0
                ),
            ));
        }
    }
    None
}

struct PlannedAction {
    kind: &'static str,
    reason: String,
    work_item_id: Option<String>,
    agent_handle: Option<String>,
    payload: Value,
}

impl PlannedAction {
    fn deferred_entry(&self) -> Value {
        json!({
            "kind": self.kind,
            "reason": self.reason,
            "work_item_id": self.work_item_id,
        })
    }

    fn dispatched_entry(&self) -> Value {
        json!({
            "kind": self.kind,
            "reason": self.reason,
            "work_item_id": self.work_item_id,
            "agent_handle": self.agent_handle,
        })
    }
}

fn action_tier(kind: &str) -> Option<&'static str> {
    match kind {
        "assign_work" | "claim_work" | "submit_for_review" => Some(tier::T2_EXECUTE_ROUTINE),
        "flag_blocked" | "escalate" => Some(tier::T1_ADVISE),
        "propose_project" => Some(tier::T3_SELF_DIRECT),
        "propose_hire" => Some(tier::T4_AUTONOMOUS),
        _ => None,
    }
}

fn autonomy_refusal(doc: &CompanyDoc, required: &str) -> Option<String> {
    let current = doc.charter.autonomy_tier.as_str();
    match (
        phoenix_storage_surrealdb::company_os::tier_rank(current),
        phoenix_storage_surrealdb::company_os::tier_rank(required),
    ) {
        (Some(current_rank), Some(required_rank)) if current_rank >= required_rank => None,
        (Some(_), Some(_)) => Some(format!(
            "This action needs autonomy {required} but the company is set to {current}."
        )),
        _ => Some(format!(
            "Autonomy tier '{current}' is not a known tier, so the action is refused."
        )),
    }
}

fn idle_agents(doc: &CompanyDoc, in_progress: &[&WorkItemLink]) -> Vec<String> {
    let busy: Vec<String> = in_progress
        .iter()
        .filter_map(|item| item.assignee_agent_handle.clone())
        .map(|handle| handle.to_lowercase())
        .collect();
    let seniority = |employment_type: &str| match employment_type {
        "executive" => 0u8,
        "manager" => 1,
        "employee" => 2,
        "contractor" => 3,
        _ => 9,
    };
    let mut candidates = doc.active_employments();
    candidates.sort_by_key(|employment| seniority(&employment.employment_type));
    candidates
        .into_iter()
        .map(|employment| employment.agent_handle.clone())
        .filter(|handle| !busy.contains(&handle.to_lowercase()))
        .collect()
}

fn plan_tick(doc: &CompanyDoc, work: &Value, workforce: &Value) -> Vec<PlannedAction> {
    let mut actions = Vec::new();
    if !reachable(work) {
        return actions;
    }
    let select = |column: &str| -> Vec<&WorkItemLink> {
        doc.work_items
            .iter()
            .filter(|link| link.column == column)
            .collect()
    };
    let ready: Vec<&WorkItemLink> = doc
        .work_items
        .iter()
        .filter(|link| READY_COLUMNS.contains(&link.column.as_str()))
        .collect();
    let blocked = select("blocked");
    let in_progress: Vec<&WorkItemLink> = doc
        .work_items
        .iter()
        .filter(|link| {
            matches!(
                link.column.as_str(),
                "running" | "waiting_dependency" | "retrying"
            )
        })
        .collect();
    let in_review = select("verifying");

    let mut idle = idle_agents(doc, &in_progress);
    for item in ready {
        if !item.definition_of_done.is_empty() {
            let target = item
                .assignee_agent_handle
                .clone()
                .or_else(|| idle.first().cloned());
            let assignable = match (&item.assignee_agent_handle, &target) {
                (None, Some(_)) => true,
                (Some(_), Some(target)) => idle.iter().any(|handle| handle == target),
                _ => false,
            };
            if let (Some(target), true) = (target, assignable) {
                if item.assignee_agent_handle.as_deref() == Some(target.as_str()) {
                    actions.push(PlannedAction {
                        kind: "assign_work",
                        reason: format!(
                            "Card '{}' is ready and assigned to @{target}.",
                            item.task_id
                        ),
                        work_item_id: Some(item.task_id.clone()),
                        agent_handle: Some(target),
                        payload: json!({}),
                    });
                } else {
                    idle.retain(|handle| handle != &target);
                    actions.push(PlannedAction {
                        kind: "assign_work",
                        reason: format!(
                            "Card '{}' is ready and @{target} has no active work.",
                            item.task_id
                        ),
                        work_item_id: Some(item.task_id.clone()),
                        agent_handle: Some(target),
                        payload: json!({}),
                    });
                }
            }
        } else {
            actions.push(PlannedAction {
                kind: "flag_blocked",
                reason: format!(
                    "Card '{}' has no Definition of Done, so it cannot be verified.",
                    item.task_id
                ),
                work_item_id: Some(item.task_id.clone()),
                agent_handle: None,
                payload: json!({}),
            });
        }
    }
    for item in in_review {
        actions.push(PlannedAction {
            kind: "submit_for_review",
            reason: format!("Card '{}' is awaiting review.", item.task_id),
            work_item_id: Some(item.task_id.clone()),
            agent_handle: None,
            payload: json!({}),
        });
    }
    for item in blocked {
        actions.push(PlannedAction {
            kind: "escalate",
            reason: format!("Card '{}' is blocked and needs a decision.", item.task_id),
            work_item_id: Some(item.task_id.clone()),
            agent_handle: None,
            payload: json!({}),
        });
    }
    if workforce["missing_profile_count"].as_i64().unwrap_or(0) > 0 {
        actions.push(PlannedAction {
            kind: "propose_hire",
            reason: format!(
                "{} employee(s) have no bot profile. Re-hire or re-assign them.",
                workforce["missing_profile_count"].as_i64().unwrap_or(0)
            ),
            work_item_id: None,
            agent_handle: None,
            payload: json!({
                "missing_profile_count": workforce["missing_profile_count"],
                "missing_profiles": workforce["missing_profiles"],
            }),
        });
    }
    actions
}

async fn execute_action(state: &AppState, doc: &mut CompanyDoc, action: &PlannedAction) -> Value {
    let failed =
        |error: String| json!({"ok": false, "skipped": false, "reason": "", "error": error});
    let skipped =
        |reason: String| json!({"ok": true, "skipped": true, "reason": reason, "error": ""});
    let ok = || json!({"ok": true, "skipped": false, "reason": "", "error": ""});

    let Some(required) = action_tier(action.kind) else {
        return failed(format!("Unknown action '{}'.", action.kind));
    };
    if let Some(reason) = autonomy_refusal(doc, required) {
        return skipped(reason);
    }

    match action.kind {
        "assign_work" => {
            let (Some(work_item_id), Some(agent)) =
                (action.work_item_id.clone(), action.agent_handle.clone())
            else {
                return failed("An assignment needs a card and an agent.".to_string());
            };
            let Some(index) = doc
                .work_items
                .iter()
                .position(|link| link.task_id == work_item_id)
            else {
                return failed(format!(
                    "Card '{work_item_id}' is not on this company's board."
                ));
            };
            let task_id = match TaskId::from_str(&doc.work_items[index].task_id) {
                Ok(task_id) => task_id,
                Err(_) => return failed(format!("Card '{work_item_id}' has an unreadable id.")),
            };
            let Some(tasks) = state.tasks() else {
                return failed("The configured work-board database is unavailable.".to_string());
            };
            let task = match tasks.scoped_to(&doc.owner_id).get_task(task_id).await {
                Err(error) => return failed(error.to_string()),
                Ok(None) => return failed(format!("Card '{work_item_id}' is not on the board.")),
                Ok(Some(task)) => task,
            };
            if task.state != TaskState::Ready.as_str() {
                match TaskState::parse(&task.state) {
                    None => {
                        return failed(format!(
                            "The board reports an invalid state '{}'.",
                            task.state
                        ));
                    }
                    Some(current) if current.can_transition_to(TaskState::Ready) => {
                        if let Err(error) = tasks
                            .scoped_to(&doc.owner_id)
                            .update_task_state(task_id, TaskState::Ready)
                            .await
                        {
                            return failed(error.to_string());
                        }
                    }
                    Some(current) => {
                        return failed(format!(
                            "The board refuses the transition {} -> ready.",
                            current.as_str()
                        ));
                    }
                }
            }
            doc.work_items[index].assignee_agent_handle = Some(agent);
            doc.work_items[index].column = TaskState::Ready.as_str().to_string();
            ok()
        }
        "flag_blocked" => {
            let Some(work_item_id) = action.work_item_id.clone() else {
                return failed("A flag needs a card.".to_string());
            };
            let Some(index) = doc
                .work_items
                .iter()
                .position(|link| link.task_id == work_item_id)
            else {
                return failed(format!(
                    "Card '{work_item_id}' is not on this company's board."
                ));
            };
            let task_id = match TaskId::from_str(&doc.work_items[index].task_id) {
                Ok(task_id) => task_id,
                Err(_) => return failed(format!("Card '{work_item_id}' has an unreadable id.")),
            };
            let Some(tasks) = state.tasks() else {
                return failed("The configured work-board database is unavailable.".to_string());
            };
            let task = match tasks.scoped_to(&doc.owner_id).get_task(task_id).await {
                Err(error) => return failed(error.to_string()),
                Ok(None) => return failed(format!("Card '{work_item_id}' is not on the board.")),
                Ok(Some(task)) => task,
            };
            if task.state != TaskState::Blocked.as_str() {
                match TaskState::parse(&task.state) {
                    None => {
                        return failed(format!(
                            "The board reports an invalid state '{}'.",
                            task.state
                        ));
                    }
                    Some(current) if current.can_transition_to(TaskState::Blocked) => {
                        if let Err(error) = tasks
                            .scoped_to(&doc.owner_id)
                            .update_task_state(task_id, TaskState::Blocked)
                            .await
                        {
                            return failed(error.to_string());
                        }
                    }
                    Some(current) => {
                        return failed(format!(
                            "The board refuses the transition {} -> blocked.",
                            current.as_str()
                        ));
                    }
                }
            }
            doc.work_items[index].column = TaskState::Blocked.as_str().to_string();
            ok()
        }
        "escalate" => {
            let Some(work_item_id) = action.work_item_id.clone() else {
                return failed("An escalation needs a card.".to_string());
            };
            let already = doc.approvals.iter().any(|approval| {
                approval.kind == "external_side_effect"
                    && approval.status == "pending"
                    && approval.payload["work_item_ids"]
                        .as_array()
                        .is_some_and(|ids| {
                            ids.iter()
                                .any(|id| id.as_str() == Some(work_item_id.as_str()))
                        })
            });
            if already {
                return skipped("Already escalated.".to_string());
            }
            doc.approvals.push(ApprovalRequest {
                approval_id: new_id("appr"),
                kind: "external_side_effect".to_string(),
                title: format!("Blocked work needs a decision: {work_item_id}"),
                rationale: action.reason.clone(),
                payload: json!({ "work_item_ids": [work_item_id] }),
                status: "pending".to_string(),
                requested_by: "company_loop".to_string(),
                requested_at: now_ts(),
                decided_at: None,
                decided_by: None,
                decision_note: String::new(),
            });
            ok()
        }
        "submit_for_review" => skipped("Review acceptance is not automated.".to_string()),
        "propose_project" => {
            doc.approvals.push(ApprovalRequest {
                approval_id: new_id("appr"),
                kind: "create_project".to_string(),
                title: "Propose a project from discovered work".to_string(),
                rationale: action.reason.clone(),
                payload: action.payload.clone(),
                status: "pending".to_string(),
                requested_by: "company_loop".to_string(),
                requested_at: now_ts(),
                decided_at: None,
                decided_by: None,
                decision_note: String::new(),
            });
            ok()
        }
        "propose_hire" => {
            doc.approvals.push(ApprovalRequest {
                approval_id: new_id("appr"),
                kind: "hire".to_string(),
                title: "Re-hire employees with no bot profile".to_string(),
                rationale: action.reason.clone(),
                payload: action.payload.clone(),
                status: "pending".to_string(),
                requested_by: "company_loop".to_string(),
                requested_at: now_ts(),
                decided_at: None,
                decided_by: None,
                decision_note: String::new(),
            });
            ok()
        }
        other => failed(format!("Unhandled action '{other}'.")),
    }
}

fn record_outcome(doc: &mut CompanyDoc, outcome: &str) {
    let window = doc.loop_policy.failure_storm_window.max(1);
    doc.recent_outcomes.push(outcome.to_string());
    let length = doc.recent_outcomes.len();
    if length > window {
        doc.recent_outcomes.drain(..length - window);
    }
}

fn record_tick_result(doc: &mut CompanyDoc, verified_outcomes: i64) {
    if verified_outcomes > 0 {
        doc.consecutive_no_progress_ticks = 0;
    } else {
        doc.consecutive_no_progress_ticks += 1;
    }
}

fn refresh_objectives(doc: &mut CompanyDoc) {
    let blocked = doc
        .work_items
        .iter()
        .filter(|item| item.column == "blocked")
        .count();
    for objective in doc.objectives.iter_mut() {
        if objective.status != "active" {
            continue;
        }
        if !objective.key_results.is_empty()
            && objective.key_results.iter().all(|kr| kr.current.is_some())
        {
            if let Some(progress) = objective.progress_percent() {
                if progress < 20.0 {
                    objective.status = "at_risk".to_string();
                }
            }
        } else if blocked > 0 && doc.work_items.is_empty() {
            objective.status = "at_risk".to_string();
        }
    }
}

fn finish_tick(record: &mut TickRecord, started: f64) {
    let now = now_ts();
    record.finished_at = Some(now);
    record.duration_ms = Some(((now - started) * 1000.0 * 100.0).round() / 100.0);
}

fn default_preview_name() -> String {
    "New Company".to_string()
}

fn default_create_name() -> String {
    "Autonomous Company".to_string()
}

fn default_tier() -> String {
    tier::T1_ADVISE.to_string()
}

fn default_hire() -> bool {
    false
}

fn default_currency() -> String {
    "USD".to_string()
}

fn valid_tier(value: &str) -> bool {
    phoenix_storage_surrealdb::company_os::tier_rank(value).is_some()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PreviewRequest {
    pub prompt: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub archetype: Option<String>,
    #[serde(default = "default_tier")]
    pub autonomy_tier: String,
    #[serde(default)]
    pub budget_total_usd: Option<f64>,
    #[serde(default)]
    pub budget_daily_usd: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CharterPatch {
    mission: Option<String>,
    vision: Option<String>,
    values: Option<Vec<String>>,
    constraints: Option<Vec<String>>,
    autonomy_tier: Option<String>,
    budget_total_usd: Option<f64>,
    budget_daily_usd: Option<f64>,
    currency: Option<String>,
    name: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StateRequest {
    state: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectiveRequest {
    title: String,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    owner_unit_id: Option<String>,
    #[serde(default)]
    key_results: Vec<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct HireAlphaBody {
    pub handle: String,
    pub role_title: String,
    pub unit_name: String,
    #[serde(default)]
    pub reports_to_handle: Option<String>,
    #[serde(default)]
    pub bot_template: Option<String>,
    #[serde(default)]
    pub authority_grant: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HandleRequest {
    handle: String,
}

#[derive(Debug, Deserialize)]
struct ReviewRequest {
    handle: String,
    #[serde(default)]
    score: Option<f64>,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachProjectRequest {
    project_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    objective_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct IndexProjectsRequest {
    #[serde(default)]
    rows: Option<Vec<Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateWorkItemRequest {
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    assignee_agent_handle: Option<String>,
    #[serde(default)]
    definition_of_done: Vec<String>,
    #[serde(default)]
    objective_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveWorkItemRequest {
    column: String,
    /// RFC3339 version of the card the caller last read. When present and
    /// stale, the move is refused with a conflict instead of overwriting a
    /// concurrent change.
    #[serde(default)]
    expected_updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateGroupRequest {
    name: String,
    #[serde(default)]
    topic: String,
    #[serde(default)]
    members: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnounceRequest {
    room_id: String,
    #[serde(default)]
    sender: Option<String>,
    content: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachScheduleRequest {
    schedule_id: String,
    #[serde(default)]
    backend_task_id: String,
    #[serde(default)]
    backend: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    recurrence: String,
    #[serde(default)]
    owner_agent_handle: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LoopPolicyRequest {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    interval_seconds: Option<i64>,
    #[serde(default)]
    max_actions_per_tick: Option<i64>,
    #[serde(default)]
    daily_cost_ceiling_usd: Option<f64>,
    #[serde(default)]
    no_progress_tolerance: Option<i64>,
    #[serde(default)]
    failure_storm_threshold: Option<f64>,
    #[serde(default)]
    failure_storm_window: Option<usize>,
    #[serde(default)]
    standup_cadence: Option<String>,
    #[serde(default)]
    review_cadence: Option<String>,
    #[serde(default)]
    okr_cadence: Option<String>,
    #[serde(default)]
    board_cadence: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionRequest {
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
struct LoopQuery {
    #[serde(default = "default_loop_limit")]
    limit: usize,
}

fn default_loop_limit() -> usize {
    25
}

#[derive(Debug, Deserialize)]
struct ApprovalsQuery {
    #[serde(default)]
    status: Option<String>,
}

async fn list_work(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let work = measure_work(&state, &mut doc).await;
    if reachable(&work) {
        doc.touch();
        if let Err(error) = save_doc(&state, &doc).await {
            return respond(error);
        }
    }
    Json(json!({ "work": work, "items": doc.work_items })).into_response()
}

async fn attach_project(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<AttachProjectRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let project_id = body.project_id.trim();
    if project_id.is_empty() || project_id.len() > 128 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "project_id must contain between 1 and 128 characters.",
        ));
    }
    if body.objective_ids.iter().any(|id| {
        !doc.objectives
            .iter()
            .any(|objective| objective.objective_id == *id)
    }) {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "every linked objective must belong to this company.",
        ));
    }
    let Some(projects) = state.project_repository.as_ref() else {
        return respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "The configured project repository is unavailable.",
        ));
    };
    let projects = projects.scoped_to(&owner);
    let project = match projects.get_project(project_id).await {
        Ok(Some(project)) => project,
        Ok(None) => return respond(fail(StatusCode::NOT_FOUND, "no such project")),
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The project store could not be read: {error}"),
            ));
        }
    };
    let link = doc
        .projects
        .iter_mut()
        .find(|link| link.project_id == project.id);
    if let Some(link) = link {
        if !body.title.trim().is_empty() {
            link.title = body.title.trim().to_string();
        } else {
            link.title = project.name.clone();
        }
        link.status = project_status(&project.state).to_string();
        link.status_basis = basis::MEASURED.to_string();
        link.last_synced_at = Some(now_ts());
        for objective_id in body.objective_ids {
            if !link.objective_ids.contains(&objective_id) {
                link.objective_ids.push(objective_id);
            }
        }
    } else {
        doc.projects.push(ProjectLink {
            project_id: project.id,
            title: if body.title.trim().is_empty() {
                project.name
            } else {
                body.title.trim().to_string()
            },
            lead_agent_handle: None,
            objective_ids: body.objective_ids,
            status: project_status(&project.state).to_string(),
            status_basis: basis::MEASURED.to_string(),
            last_synced_at: Some(now_ts()),
        });
    }
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    (StatusCode::CREATED, Json(json!({ "company": doc }))).into_response()
}

async fn index_projects(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<IndexProjectsRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let Some(rows) = body.rows else {
        return Json(json!({
            "reachable": false,
            "error": "The project store was not readable by the caller.",
            "company": doc,
        }))
        .into_response();
    };
    let Some(projects) = state.project_repository.as_ref() else {
        return Json(json!({
            "reachable": false,
            "error": "The project store was not readable by the caller.",
            "company": doc,
        }))
        .into_response();
    };
    let projects = projects.scoped_to(&owner);
    let mut added = 0;
    for row in rows {
        let project_id = row
            .get("project_id")
            .or_else(|| row.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if project_id.is_empty() {
            continue;
        }
        let project = match projects.get_project(project_id).await {
            Ok(Some(project)) => project,
            Ok(None) => continue,
            Err(error) => {
                return respond(fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("The project store could not be read: {error}"),
                ));
            }
        };
        let link = match doc
            .projects
            .iter_mut()
            .find(|link| link.project_id == project.id)
        {
            Some(link) => link,
            None => {
                added += 1;
                doc.projects.push(ProjectLink {
                    project_id: project.id.clone(),
                    title: String::new(),
                    lead_agent_handle: None,
                    objective_ids: Vec::new(),
                    status: "unknown".to_string(),
                    status_basis: basis::UNMEASURED.to_string(),
                    last_synced_at: None,
                });
                doc.projects
                    .last_mut()
                    .expect("project link was just added")
            }
        };
        link.title = project.name;
        link.status = project_status(&project.state).to_string();
        link.status_basis = basis::MEASURED.to_string();
        link.last_synced_at = Some(now_ts());
    }
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({
        "reachable": true,
        "project_count": doc.projects.len(),
        "added": added,
        "measured": true,
        "company": doc,
    }))
    .into_response()
}

fn project_status(state: &str) -> &'static str {
    match state.trim().to_ascii_lowercase().as_str() {
        "active" => "active",
        "blocked" => "blocked",
        "done" => "done",
        "paused" => "paused",
        "archived" | "stopped" => "paused",
        _ => "unknown",
    }
}

/// Map a workspace failure onto the status this route family reports.
fn work_failure(error: phoenix_company_workspace::WorkspaceError) -> RouteError {
    use phoenix_company_workspace::WorkspaceError;
    let status = match &error {
        WorkspaceError::UnknownCompany(_) | WorkspaceError::UnknownCard(_) => StatusCode::NOT_FOUND,
        WorkspaceError::Conflict(_) | WorkspaceError::WipLimit { .. } => StatusCode::CONFLICT,
        WorkspaceError::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
        WorkspaceError::ForeignResource { .. } | WorkspaceError::Denied { .. } => {
            StatusCode::FORBIDDEN
        }
        WorkspaceError::Storage(_) => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::BAD_REQUEST,
    };
    fail(status, error.to_string())
}

/// The numeric priorities this endpoint has always returned.
fn legacy_priority(name: &str) -> i64 {
    match name {
        "low" => 1,
        "high" => 8,
        "urgent" | "critical" => 10,
        _ => 5,
    }
}

async fn create_work_item(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<CreateWorkItemRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let board = company_work_board(&state, &owner);
    let request = NewWorkItem {
        title: body.title,
        description: body.description,
        priority: body.priority,
        assignee_agent_handle: body.assignee_agent_handle,
        definition_of_done: body.definition_of_done,
        objective_id: body.objective_id,
    };
    match board.create(&doc, request).await {
        Ok(created) => {
            // The link is a projection of the card just written; it is added
            // to the in-memory document for the response only.
            doc.work_items.push(created.link.clone());
            let card = created.card;
            (
                StatusCode::CREATED,
                Json(json!({
                    "company": company_json(&doc),
                    "result": {
                        "ok": true,
                        "task": {
                            "id": card.id,
                            "goal_id": "",
                            "title": card.title,
                            "description": card.description,
                            "state": card.status.to_state(),
                            "priority": legacy_priority(&created.link.priority),
                            "acceptance": (!created.link.definition_of_done.is_empty())
                                .then(|| created.link.definition_of_done.join("\n")),
                            "owner_agent": card.assignee,
                            "created_at": card.created_at.to_rfc3339(),
                        },
                    },
                })),
            )
                .into_response()
        }
        Err(error) => respond(work_failure(error)),
    }
}

async fn move_work_item(
    State(state): State<AppState>,
    Path((slug, raw_task_id)): Path<(String, String)>,
    principal: Principal,
    Json(body): Json<MoveWorkItemRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let Some(target) = normalize_column(&body.column) else {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Unknown task column.",
        ));
    };
    let expected = match body.expected_updated_at.as_deref() {
        Some(raw) => match chrono::DateTime::parse_from_rfc3339(raw) {
            Ok(value) => Some(value.with_timezone(&chrono::Utc)),
            Err(_) => {
                return respond(fail(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "expected_updated_at must be an RFC3339 timestamp.",
                ));
            }
        },
        None => None,
    };
    let board = company_work_board(&state, &owner);
    match board.move_to(&doc, &raw_task_id, target, expected).await {
        Ok(moved) => {
            if let Some(entry) = doc
                .work_items
                .iter_mut()
                .find(|item| item.task_id == raw_task_id)
            {
                *entry = moved.link;
            }
            Json(json!({
                "ok": true,
                "task_id": raw_task_id,
                "column": target.as_str(),
                "company": company_json(&doc),
            }))
            .into_response()
        }
        Err(error) => respond(work_failure(error)),
    }
}

async fn loop_history(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Query(query): Query<LoopQuery>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let Some(repository) = state.company_os() else {
        return respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "SurrealDB Company OS repository is unavailable.",
        ));
    };
    match repository
        .list_company_ticks(&owner, &doc.company_id, query.limit.clamp(1, 200))
        .await
    {
        Ok(ticks) => Json(json!({ "ticks": ticks, "count": ticks.len() })).into_response(),
        Err(error) => respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The loop history could not be read: {error}"),
        )),
    }
}

/// The per-company loop-tick lock.
///
/// A tick reads the company document, plans and executes actions, then saves
/// the document back. Two ticks that overlap would both plan from the same
/// snapshot and the second save would silently discard the first tick's
/// approvals, outcomes and no-progress counter while both claim dispatch.
/// Holding this lock for the whole tick serializes them: the second tick
/// starts from the first tick's saved state. One lock per company is kept for
/// the process lifetime; the company set is small and bounded.
fn company_tick_lock(owner_id: &str, company: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static LOCKS: std::sync::OnceLock<
        std::sync::Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
    > = std::sync::OnceLock::new();
    let registry = LOCKS.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut registry = match registry.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    registry
        .entry(format!("{owner_id}\u{0}{company}"))
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// The document-level effects of one tick, captured so they can be re-applied
/// to the freshest stored document when a concurrent writer wins the race.
#[derive(Debug)]
struct TickDocDelta {
    work_items: Vec<WorkItemLink>,
    approvals: Vec<ApprovalRequest>,
    outcomes: Vec<String>,
    verified: i64,
}

impl TickDocDelta {
    fn between(
        base: &CompanyDoc,
        final_doc: &CompanyDoc,
        outcomes: Vec<String>,
        verified: i64,
    ) -> Self {
        let work_items = final_doc
            .work_items
            .iter()
            .filter(|link| {
                base.work_items
                    .iter()
                    .find(|item| item.task_id == link.task_id)
                    != Some(link)
            })
            .cloned()
            .collect();
        let approvals = final_doc
            .approvals
            .iter()
            .filter(|approval| {
                !base
                    .approvals
                    .iter()
                    .any(|existing| existing.approval_id == approval.approval_id)
            })
            .cloned()
            .collect();
        Self {
            work_items,
            approvals,
            outcomes,
            verified,
        }
    }

    /// Re-apply the tick's effects to a document. This must be a pure function
    /// of `stored` plus the captured delta: the compare-and-swap can invoke it
    /// again on the fresh document, so it must not depend on a previous run.
    fn apply_to(&self, stored: &mut CompanyDoc) {
        for link in &self.work_items {
            match stored
                .work_items
                .iter_mut()
                .find(|item| item.task_id == link.task_id)
            {
                Some(existing) => *existing = link.clone(),
                None => stored.work_items.push(link.clone()),
            }
        }
        for approval in &self.approvals {
            if !stored
                .approvals
                .iter()
                .any(|existing| existing.approval_id == approval.approval_id)
            {
                stored.approvals.push(approval.clone());
            }
        }
        for outcome in &self.outcomes {
            record_outcome(stored, outcome);
        }
        record_tick_result(stored, self.verified);
        refresh_objectives(stored);
        stored.touch();
    }
}

async fn run_tick(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    // Serialize ticks per company before reading the document, so two ticks
    // never plan from the same snapshot.
    let tick_lock = company_tick_lock(&owner, &slug);
    let _tick_guard = match tick_lock.try_lock() {
        Ok(guard) => guard,
        Err(_) => {
            return respond(fail(
                StatusCode::CONFLICT,
                "A loop tick is already running for this company; retry when it finishes.",
            ));
        }
    };
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let tick_base = doc.clone();
    let started = now_ts();
    let mut tick = TickRecord {
        company_id: doc.company_id.clone(),
        started_at: started,
        ..TickRecord::default()
    };

    if let Some((outcome, reason)) = pre_tick_gate(&state, &doc).await {
        tick.outcome = outcome;
        tick.reason = reason;
        finish_tick(&mut tick, started);
        if let Err(error) = append_tick(&state, &owner, &tick).await {
            return respond(error);
        }
        return Json(json!({ "tick": tick, "company": company_json(&doc) })).into_response();
    }

    let work = measure_work(&state, &mut doc).await;
    let workforce = match workforce_drift(&state, &doc).await {
        Ok(workforce) => workforce,
        Err(error) => {
            tick.outcome = "error".to_string();
            tick.reason = error.1;
            finish_tick(&mut tick, started);
            if let Err(storage_error) = append_tick(&state, &owner, &tick).await {
                return respond(storage_error);
            }
            return Json(json!({ "tick": tick, "company": company_json(&doc) })).into_response();
        }
    };
    tick.observed = json!({
        "open_work_items": work["open_items"].as_i64().unwrap_or(0),
        "ready_items": work["ready_items"].as_i64().unwrap_or(0),
        "blocked_items": work["blocked_items"].as_i64().unwrap_or(0),
        "in_review_items": work["in_review_items"].as_i64().unwrap_or(0),
        "done_items": work["done_items"].as_i64().unwrap_or(0),
        "headcount": workforce["employment_count"].as_i64().unwrap_or(0),
    });
    if !reachable(&work) {
        tick.outcome = "error".to_string();
        tick.reason = format!(
            "The work board could not be read: {}",
            work["error"].as_str().unwrap_or("unknown error")
        );
        finish_tick(&mut tick, started);
        if let Err(error) = append_tick(&state, &owner, &tick).await {
            return respond(error);
        }
        return Json(json!({ "tick": tick, "company": company_json(&doc) })).into_response();
    }

    let actions = plan_tick(&doc, &work, &workforce);
    let action_limit = doc.loop_policy.max_actions_per_tick.max(1) as usize;
    for action in actions.iter().skip(action_limit) {
        tick.deferred.push(action.deferred_entry());
    }
    let runnable = actions.into_iter().take(action_limit).collect::<Vec<_>>();
    let mut failures = 0usize;
    let mut verified = 0i64;
    let mut tick_outcomes: Vec<String> = Vec::new();
    for action in runnable {
        let outcome = execute_action(&state, &mut doc, &action).await;
        if outcome["ok"] == json!(true) {
            if outcome["skipped"] == json!(true) {
                tick.deferred.push(json!({
                    "kind": action.kind,
                    "reason": outcome["reason"].as_str().unwrap_or_default(),
                    "work_item_id": action.work_item_id,
                }));
                continue;
            }
            verified += 1;
            tick.dispatched.push(action.dispatched_entry());
            record_outcome(&mut doc, "ok");
            tick_outcomes.push("ok".to_string());
        } else {
            failures += 1;
            let error = outcome["error"]
                .as_str()
                .or_else(|| outcome["reason"].as_str())
                .unwrap_or("action failed");
            tick.failures
                .push(json!({ "kind": action.kind, "error": error }));
            record_outcome(&mut doc, "failed");
            tick_outcomes.push("failed".to_string());
        }
    }
    record_tick_result(&mut doc, verified);
    tick.outcome = if failures > 0 && verified > 0 {
        "partial"
    } else if failures > 0 {
        "error"
    } else if verified > 0 {
        "dispatched"
    } else if !tick.deferred.is_empty() {
        "deferred"
    } else {
        "idle"
    }
    .to_string();
    tick.reason = if failures > 0 && verified > 0 {
        format!("{verified} action(s) completed, {failures} failed.")
    } else if failures > 0 {
        format!("All {failures} attempted action(s) failed.")
    } else if verified > 0 {
        format!("Dispatched {verified} action(s).")
    } else if !tick.deferred.is_empty() {
        format!("{} action(s) deferred by policy.", tick.deferred.len())
    } else {
        "No actionable work. The company is idle and spent nothing.".to_string()
    };
    refresh_objectives(&mut doc);
    if tick.dispatched.is_empty() {
        tick.cost_usd = Some(0.0);
        tick.cost_basis = basis::MEASURED.to_string();
    } else {
        tick.cost_usd = None;
        tick.cost_basis = basis::UNMEASURED.to_string();
    }
    doc.touch();
    finish_tick(&mut tick, started);
    if let Err(error) = append_tick(&state, &owner, &tick).await {
        return respond(error);
    }
    // Save through a compare-and-swap: a hire, approval decision or policy
    // change that landed while this tick was executing is kept, and the
    // tick's own effects are re-applied on top of it instead of being lost
    // to a whole-document overwrite.
    let delta = TickDocDelta::between(&tick_base, &doc, tick_outcomes, verified);
    let saved = match state
        .store
        .mutate_company_doc(
            &owner,
            &doc.company_id,
            |stored| -> phoenix_core::Result<()> {
                delta.apply_to(stored);
                Ok(())
            },
        )
        .await
    {
        Ok((document, ())) => document,
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company document could not be saved: {error}"),
            ));
        }
    };
    Json(json!({ "tick": tick, "company": company_json(&saved) })).into_response()
}

async fn set_loop_policy(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<LoopPolicyRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    // The same per-company lock as the tick: a policy change and a tick must
    // not both load the document and then overwrite each other.
    let tick_lock = company_tick_lock(&owner, &slug);
    let _tick_guard = tick_lock.lock().await;
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    if body
        .interval_seconds
        .is_some_and(|v| !(10..=86_400).contains(&v))
        || body
            .max_actions_per_tick
            .is_some_and(|v| !(1..=100).contains(&v))
        || body
            .no_progress_tolerance
            .is_some_and(|v| !(1..=100).contains(&v))
        || body
            .failure_storm_window
            .is_some_and(|v| !(1..=1000).contains(&v))
        || body
            .failure_storm_threshold
            .is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
        || body
            .daily_cost_ceiling_usd
            .is_some_and(|v| !v.is_finite() || v < 0.0)
    {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Loop policy values are outside supported bounds.",
        ));
    }
    let p = &mut doc.loop_policy;
    if let Some(v) = body.enabled {
        p.enabled = v;
    }
    if let Some(v) = body.interval_seconds {
        p.interval_seconds = v;
    }
    if let Some(v) = body.max_actions_per_tick {
        p.max_actions_per_tick = v;
    }
    if let Some(v) = body.daily_cost_ceiling_usd {
        p.daily_cost_ceiling_usd = Some(v);
    }
    if let Some(v) = body.no_progress_tolerance {
        p.no_progress_tolerance = v;
    }
    if let Some(v) = body.failure_storm_threshold {
        p.failure_storm_threshold = v;
    }
    if let Some(v) = body.failure_storm_window {
        p.failure_storm_window = v;
    }
    if let Some(v) = body.standup_cadence {
        p.standup_cadence = v;
    }
    if let Some(v) = body.review_cadence {
        p.review_cadence = v;
    }
    if let Some(v) = body.okr_cadence {
        p.okr_cadence = v;
    }
    if let Some(v) = body.board_cadence {
        p.board_cadence = v;
    }
    doc.touch();
    match save_doc(&state, &doc).await {
        Ok(()) => Json(json!({ "company": company_json(&doc) })).into_response(),
        Err(error) => respond(error),
    }
}

async fn loop_rituals(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let now = now_ts();
    let cadence = json!({
        "standup": doc.loop_policy.standup_cadence,
        "review": doc.loop_policy.review_cadence,
        "okr": doc.loop_policy.okr_cadence,
        "board": doc.loop_policy.board_cadence,
    });
    let cadence_days =
        |ritual: &str, value: &str| match (ritual, value.trim().to_ascii_lowercase().as_str()) {
            ("standup", "hourly") => Some(1.0 / 24.0),
            ("standup", "daily") => Some(1.0),
            ("standup", "weekly") => Some(7.0),
            ("review", "weekly") => Some(7.0),
            ("review", "biweekly") => Some(14.0),
            ("review", "monthly") => Some(30.0),
            ("okr", "monthly") => Some(30.0),
            ("okr", "quarterly") => Some(91.0),
            ("board", "quarterly") => Some(91.0),
            _ => None,
        };
    let mut last_ritual_at = doc.last_ritual_at.clone();
    let mut due = Vec::new();
    for ritual in ["standup", "review", "okr", "board"] {
        let Some(days) = cadence_days(ritual, cadence[ritual].as_str().unwrap_or_default()) else {
            continue;
        };
        let last = last_ritual_at.get(ritual).and_then(Value::as_f64);
        if last.is_none_or(|last| now - last >= days * 86_400.0) {
            due.push(ritual);
            if let Some(object) = last_ritual_at.as_object_mut() {
                object.insert(ritual.to_string(), json!(now));
            }
        }
    }
    Json(json!({
        "due": due,
        "ran": due.clone(),
        "last_ritual_at": last_ritual_at,
        "cadence": cadence,
    }))
    .into_response()
}

async fn list_company_groups(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let repository = match company_group_repository(&state) {
        Ok(repository) => repository,
        Err(error) => return respond(error),
    };
    // The owner-scoped listing has no parent filter; reproduce the root-only
    // filter that `list_groups(None, ..)` applied in its query.
    let rooms = match repository.list_groups_for_owner(&owner, 10_000).await {
        Ok(rooms) => rooms,
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The group store could not be read: {error}"),
            ))
        }
    };
    let live: HashMap<String, GroupRow> = rooms
        .into_iter()
        .filter(|room| room.parent_id.is_none())
        .filter(|room| room.owner_id.as_deref() == Some(owner.as_str()))
        .map(|room| (room.id.clone(), room))
        .collect();
    let items: Vec<Value> = doc
        .groups
        .iter()
        .map(|link| match live.get(&link.room_id) {
            Some(room) => json!({
                "room_id": room.id,
                "name": room.name,
                "purpose": link.purpose,
                "state": room.state,
                "parent_id": room.parent_id,
                "project_id": room.project_id,
                "member_agent_handles": link.member_agent_handles,
                "created_at": room.created_at,
                "missing": false,
            }),
            None => json!({
                "room_id": link.room_id,
                "name": link.name,
                "purpose": link.purpose,
                "state": Value::Null,
                "parent_id": Value::Null,
                "project_id": Value::Null,
                "member_agent_handles": link.member_agent_handles,
                "created_at": Value::Null,
                "missing": true,
            }),
        })
        .collect();
    Json(json!({ "company": doc.company_id, "data": items, "count": items.len() })).into_response()
}

async fn create_company_group(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<CreateGroupRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let name = body.name.trim();
    if name.is_empty() || name.len() > 128 || body.topic.len() > 2_000 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "name must be 1â€“128 characters and topic at most 2000 characters.",
        ));
    }
    if body.members.len() > 100 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "A company room may have at most 100 members.",
        ));
    }
    let mut members = Vec::new();
    for value in body.members {
        let handle = value.trim().to_ascii_lowercase();
        if !doc.employment(&handle).is_some_and(Employment::is_active) {
            return respond(fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("'{value}' is not an active company employee."),
            ));
        }
        if !members.contains(&handle) {
            members.push(handle);
        }
    }
    let groups = match company_group_repository(&state) {
        Ok(repository) => repository,
        Err(error) => return respond(error),
    };
    let room_id = new_id("grp");
    let group = GroupRow {
        id: room_id.clone(),
        name: name.to_string(),
        parent_id: None,
        project_id: None,
        description: Some(body.topic.trim().to_string()),
        state: "active".into(),
        policy: "{}".into(),
        owner_id: Some(owner.clone()),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    if let Err(error) = groups.insert_group(&group).await {
        return respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The group store could not create the room: {error}"),
        ));
    }
    for member in &members {
        if let Err(error) = groups.add_group_member(&room_id, member, None).await {
            let cleanup = groups.delete_group(&room_id).await;
            if let Err(cleanup_error) = cleanup {
                tracing::error!(%cleanup_error, room_id, "failed to compensate partially-created company room");
            }
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The room member could not be added: {error}"),
            ));
        }
    }
    doc.groups
        .push(phoenix_storage_surrealdb::company_os::GroupLink {
            room_id: room_id.clone(),
            name: name.to_string(),
            purpose: body.topic.trim().to_string(),
            unit_id: None,
            member_agent_handles: members,
        });
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        tracing::error!(error = ?error, room_id, "company room created but company link save failed");
        return respond(error);
    }
    (
        StatusCode::CREATED,
        Json(json!({"company": doc, "result": group})),
    )
        .into_response()
}

async fn find_company_group(
    state: &AppState,
    room_id: &str,
    owner: &str,
) -> Result<Option<GroupRow>, RouteError> {
    let groups = company_group_repository(state)?;
    // Walk this owner's room graph only. `list_groups_for_owner` replaces the
    // removed installation-wide traversal; the root/child filters are applied
    // by the walk below to preserve the old walk order and limit. The owner's
    // groups are listed exactly once and the walk indexes them by parent, so
    // the cost is O(G) queries instead of one re-listing per popped node
    // (O(V x G)).
    let owner_groups = groups
        .list_groups_for_owner(owner, 10_000)
        .await
        .map_err(|error| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The group store could not be read: {error}"),
            )
        })?;
    Ok(find_group_in_owner_tree(owner_groups, room_id, owner))
}

/// Depth-first walk over one owner's already-loaded group graph.
///
/// Roots are the groups without a parent. Children keep the order the store
/// returned them in and are popped last-first, matching the previous
/// query-per-node walk exactly. A group is visited at most once, so cyclic
/// parent links terminate. Reaching `room_id` stops the walk: an owned room is
/// returned, a room indexed under another owner yields `None`.
fn find_group_in_owner_tree(
    owner_groups: Vec<GroupRow>,
    room_id: &str,
    owner: &str,
) -> Option<GroupRow> {
    let mut children_by_parent: HashMap<String, Vec<GroupRow>> = HashMap::new();
    let mut pending: Vec<GroupRow> = Vec::new();
    for group in owner_groups {
        match group.parent_id.clone() {
            Some(parent) => children_by_parent.entry(parent).or_default().push(group),
            None => pending.push(group),
        }
    }
    let mut seen = HashSet::new();
    while let Some(group) = pending.pop() {
        if !seen.insert(group.id.clone()) {
            continue;
        }
        if group.id == room_id {
            return (group.owner_id.as_deref() == Some(owner)).then_some(group);
        }
        if let Some(children) = children_by_parent.get_mut(&group.id) {
            pending.append(children);
        }
    }
    None
}

fn company_group_repository(
    state: &AppState,
) -> Result<std::sync::Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>, RouteError> {
    state.group_graph_repository.clone().ok_or_else(|| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "The SurrealDB group repository is not configured.",
        )
    })
}

async fn announce_to_company_group(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<AnnounceRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let content = body.content.trim();
    if content.is_empty() || content.len() > 20_000 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "content must contain 1â€“20000 characters.",
        ));
    }
    if !doc.groups.iter().any(|link| link.room_id == body.room_id) {
        return respond(fail(
            StatusCode::NOT_FOUND,
            "The room is not attached to this company.",
        ));
    }
    match find_company_group(&state, &body.room_id, &owner).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            return respond(fail(
                StatusCode::NOT_FOUND,
                "The company room does not exist.",
            ))
        }
        Err(error) => return respond(error),
    }
    let sender = body.sender.as_deref().unwrap_or("company").trim();
    if sender.is_empty() || sender.len() > 128 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "sender must contain 1â€“128 characters.",
        ));
    }
    let message = GroupMessageRow {
        id: new_id("msg"),
        group_id: body.room_id.clone(),
        from_bot: sender.to_string(),
        to_bot: None,
        kind: "announcement".into(),
        content: content.to_string(),
        payload: "{}".into(),
        correlation_id: None,
        reply_to: None,
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let groups = match company_group_repository(&state) {
        Ok(repository) => repository,
        Err(error) => return respond(error),
    };
    if let Err(error) = groups.insert_group_message(&message).await {
        return respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The announcement could not be stored: {error}"),
        ));
    }
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({"ok": true, "room_id": body.room_id, "message": message})).into_response()
}

async fn attach_schedule(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<AttachScheduleRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let id = body.schedule_id.trim();
    if id.is_empty()
        || id.len() > 200
        || body.backend_task_id.len() > 200
        || body.title.len() > 500
        || body.recurrence.len() > 1000
    {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "schedule identifiers, title, or recurrence exceed the supported limits.",
        ));
    }
    let backend = body.backend.as_deref().unwrap_or("scheduler").trim();
    if !matches!(backend, "scheduler" | "automations") {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "backend must be scheduler or automations.",
        ));
    }
    let handle = body
        .owner_agent_handle
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    if handle
        .as_deref()
        .is_some_and(|handle| !doc.employment(handle).is_some_and(Employment::is_active))
    {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "owner_agent_handle must name an active company employee.",
        ));
    }
    let link = phoenix_storage_surrealdb::company_os::ScheduleLink {
        schedule_id: id.to_string(),
        backend: backend.to_string(),
        backend_task_id: body.backend_task_id.trim().to_string(),
        title: body.title.trim().to_string(),
        recurrence: body.recurrence.trim().to_string(),
        owner_agent_handle: handle,
        enabled: true,
        next_run_at: None,
    };
    if let Some(existing) = doc.schedules.iter_mut().find(|item| item.schedule_id == id) {
        *existing = link;
    } else {
        doc.schedules.push(link);
    }
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    (StatusCode::CREATED, Json(json!({"company": doc}))).into_response()
}

async fn list_approvals(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Query(query): Query<ApprovalsQuery>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let approvals: Vec<_> = doc
        .approvals
        .iter()
        .filter(|a| {
            query
                .status
                .as_deref()
                .is_none_or(|status| status == a.status)
        })
        .collect();
    Json(json!({ "approvals": approvals, "count": approvals.len() })).into_response()
}

async fn get_approval(
    State(state): State<AppState>,
    Path((slug, approval_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    match doc.approvals.iter().find(|a| a.approval_id == approval_id) {
        Some(approval) => {
            Json(json!({ "approval": approval, "is_pending": approval.status == "pending" }))
                .into_response()
        }
        None => respond(fail(
            StatusCode::NOT_FOUND,
            "No such approval on this company.",
        )),
    }
}

async fn reject_approval(
    State(state): State<AppState>,
    Path((slug, approval_id)): Path<(String, String)>,
    principal: Principal,
    Json(body): Json<DecisionRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let Some(approval) = doc
        .approvals
        .iter_mut()
        .find(|a| a.approval_id == approval_id)
    else {
        return respond(fail(
            StatusCode::NOT_FOUND,
            "No such approval on this company.",
        ));
    };
    if approval.status != "pending" {
        return respond(fail(
            StatusCode::CONFLICT,
            "This approval has already been decided.",
        ));
    }
    approval.status = "rejected".to_string();
    approval.decided_at = Some(now_ts());
    approval.decided_by = Some(owner);
    approval.decision_note = body.note;
    doc.touch();
    match save_doc(&state, &doc).await {
        Ok(()) => Json(json!({ "company": company_json(&doc), "result": { "ok": true, "status": "rejected" } })).into_response(),
        Err(error) => respond(error),
    }
}

async fn approve_approval(
    State(state): State<AppState>,
    Path((slug, approval_id)): Path<(String, String)>,
    principal: Principal,
    Json(body): Json<DecisionRequest>,
) -> Response {
    let owner = owner_of(&principal);
    if body.note.len() > 4_000 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "note may contain at most 4000 characters.",
        ));
    }
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let Some(index) = doc
        .approvals
        .iter()
        .position(|item| item.approval_id == approval_id)
    else {
        return respond(fail(
            StatusCode::NOT_FOUND,
            "No such approval on this company.",
        ));
    };
    if doc.approvals[index].status != "pending" {
        return respond(fail(
            StatusCode::CONFLICT,
            "This approval has already been decided.",
        ));
    }
    let approval = doc.approvals[index].clone();
    let outcome = if approval.kind == "hire" {
        let payload = &approval.payload;
        let Some(handle) = payload
            .get("handle")
            .or_else(|| payload.get("agent_handle"))
            .and_then(Value::as_str)
        else {
            return respond(fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                "The hire approval has no valid handle.",
            ));
        };
        let role = payload
            .get("role_title")
            .or_else(|| payload.get("role"))
            .and_then(Value::as_str)
            .unwrap_or("Employee");
        let unit = payload
            .get("unit_name")
            .or_else(|| payload.get("department"))
            .and_then(Value::as_str)
            .unwrap_or("General");
        let request = HireAlphaBody {
            handle: handle.to_string(),
            role_title: role.to_string(),
            unit_name: unit.to_string(),
            reports_to_handle: payload
                .get("reports_to_handle")
                .and_then(Value::as_str)
                .map(str::to_owned),
            bot_template: payload
                .get("bot_template")
                .or_else(|| payload.get("template"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            authority_grant: payload
                .get("authority_grant")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                }),
        };
        let planned = planned_from_body(&request);
        let result = hire_into(&state, &mut doc, &planned).await;
        if result["ok"] != true {
            let reason = result["reason"]
                .as_str()
                .unwrap_or("The hire was refused.")
                .to_string();
            return respond(fail(StatusCode::CONFLICT, reason));
        }
        result
    } else {
        json!({"ok": true, "message": "Recorded. No automatic action was required."})
    };
    let approval = &mut doc.approvals[index];
    approval.status = "approved".to_string();
    approval.decided_at = Some(now_ts());
    approval.decided_by = Some(owner);
    approval.decision_note = body.note;
    doc.touch();
    match save_doc(&state, &doc).await {
        Ok(()) => Json(json!({"company": company_json(&doc), "result": outcome})).into_response(),
        Err(error) => respond(error),
    }
}

async fn list_archetypes(State(_state): State<AppState>) -> Response {
    Json(json!({
        "archetypes": archetype_catalogue_rows().iter().map(|(archetype, display_name, description)| json!({
            "archetype": archetype,
            "display_name": display_name,
            "description": description,
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn preview_blueprint(
    State(_state): State<AppState>,
    Json(body): Json<PreviewRequest>,
) -> Response {
    if body.prompt.trim().len() < 5 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "prompt must be at least 5 characters",
        ));
    }
    if !valid_tier(&body.autonomy_tier) {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "autonomy_tier must be one of {}",
                [
                    tier::T0_OBSERVE,
                    tier::T1_ADVISE,
                    tier::T2_EXECUTE_ROUTINE,
                    tier::T3_SELF_DIRECT,
                    tier::T4_AUTONOMOUS,
                ]
                .join(", ")
            ),
        ));
    }
    let name = if body.name.trim().is_empty() {
        default_preview_name()
    } else {
        body.name
    };
    let blueprint = blueprint_for(BlueprintSpec {
        name,
        mission: body.prompt,
        archetype: body.archetype,
        description: String::new(),
        vision: String::new(),
        values: Vec::new(),
        autonomy_tier: body.autonomy_tier,
        budget_total_usd: body.budget_total_usd,
        budget_daily_usd: body.budget_daily_usd,
        currency: default_currency(),
    });
    Json(preview_payload(&blueprint)).into_response()
}

fn preview_payload(blueprint: &Blueprint) -> Value {
    json!({
        "blueprint": blueprint.preview(),
        "roles": blueprint.roles,
        "units": blueprint.units,
        "objectives": blueprint.objectives,
        "accountabilities": blueprint.accountabilities,
        "employees": blueprint.employees.iter().map(Planned::preview).collect::<Vec<_>>(),
    })
}

async fn patch_charter(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<CharterPatch>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    if let Some(tier_value) = body.autonomy_tier.as_deref() {
        if !valid_tier(tier_value) {
            return respond(fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                "autonomy_tier must be one of T0_observe, T1_advise, T2_execute_routine, T3_self_direct, T4_autonomous",
            ));
        }
        doc.charter.autonomy_tier = tier_value.to_string();
    }
    if let Some(mission) = body.mission {
        doc.charter.mission = mission;
    }
    if let Some(vision) = body.vision {
        doc.charter.vision = vision;
    }
    if let Some(values) = body.values {
        doc.charter.values = values;
    }
    if let Some(constraints) = body.constraints {
        doc.charter.constraints = constraints;
    }
    if let Some(budget_total_usd) = body.budget_total_usd {
        doc.charter.budget_total_usd = Some(budget_total_usd);
    }
    if let Some(budget_daily_usd) = body.budget_daily_usd {
        doc.charter.budget_daily_usd = Some(budget_daily_usd);
        doc.cost.budget_daily_usd = Some(budget_daily_usd);
        doc.loop_policy.daily_cost_ceiling_usd = Some(budget_daily_usd);
    }
    if let Some(currency) = body.currency {
        doc.charter.currency = currency;
    }
    if let Some(name) = body.name {
        let name = name.trim();
        if name.is_empty() {
            return respond(fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                "name must not be empty",
            ));
        }
        doc.name = name.to_string();
    }
    if let Some(description) = body.description {
        doc.description = description;
    }
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc) })).into_response()
}

async fn delete_company(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let repository = match state.company_os() {
        Some(repository) => repository,
        None => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "SurrealDB Company OS repository is not configured.",
            ))
        }
    };
    match repository.delete_company_doc(&owner, &doc.company_id).await {
        Ok(true) => Json(json!({ "deleted": true, "company_id": doc.company_id })).into_response(),
        Ok(false) => respond(fail(
            StatusCode::NOT_FOUND,
            format!("company '{slug}' was already absent"),
        )),
        Err(error) => respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The company store could not be written: {error}"),
        )),
    }
}

async fn set_state(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<StateRequest>,
) -> Response {
    const STATES: [&str; 7] = [
        company_state::DRAFT,
        company_state::HIRING,
        company_state::ACTIVE,
        company_state::DEGRADED,
        company_state::PAUSED,
        company_state::STOPPED,
        company_state::ARCHIVED,
    ];
    if !STATES.contains(&body.state.as_str()) {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("state must be one of {}", STATES.join(", ")),
        ));
    }
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    doc.state = body.state;
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc) })).into_response()
}

async fn archive_company(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    doc.state = company_state::ARCHIVED.to_string();
    doc.archived_at = Some(now_ts());
    doc.loop_policy.enabled = false;
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc) })).into_response()
}

async fn overview(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let work = measure_work(&state, &mut doc).await;
    let roster = match workforce_drift(&state, &doc).await {
        Ok(roster) => roster,
        Err(error) => return respond(error),
    };
    let health = company_health(&work);
    let cost = cost_status(&doc);
    let metrics = build_metrics(&doc, &work, &health);
    let problems = doc.check_invariants();
    let recent_outcomes: Vec<String> = doc
        .recent_outcomes
        .iter()
        .rev()
        .take(20)
        .rev()
        .cloned()
        .collect();
    let approvals: Vec<Value> = doc
        .approvals
        .iter()
        .rev()
        .take(20)
        .rev()
        .map(|approval| serde_json::to_value(approval).expect("approval serializes"))
        .collect();
    Json(json!({
        "company": company_json(&doc),
        "metrics": metrics,
        "health": health,
        "work": work,
        "workforce": roster,
        "cost": cost,
        "loop": {
            "enabled": doc.loop_policy.enabled,
            "state": doc.state,
            "consecutive_no_progress_ticks": doc.consecutive_no_progress_ticks,
            "recent_outcomes": recent_outcomes,
            "last_ritual_at": doc.last_ritual_at,
            "policy": doc.loop_policy,
        },
        "rituals": run_rituals(&doc),
        "approvals": approvals,
        "invariants_ok": problems.is_empty(),
        "invariant_problems": problems,
    }))
    .into_response()
}

async fn metrics_endpoint(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let work = measure_work(&state, &mut doc).await;
    let health = company_health(&work);
    Json(json!({ "metrics": build_metrics(&doc, &work, &health) })).into_response()
}

async fn org_endpoint(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    Json(org_chart(&doc)).into_response()
}

async fn add_objective(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<ObjectiveRequest>,
) -> Response {
    if body.title.trim().len() < 3 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "title must be at least 3 characters",
        ));
    }
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let mut key_results = Vec::new();
    for raw in body.key_results {
        match serde_json::from_value::<phoenix_storage_surrealdb::company_os::KeyResult>(raw) {
            Ok(key_result) => key_results.push(key_result),
            Err(error) => {
                return respond(fail(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("key_result is invalid: {error}"),
                ));
            }
        }
    }
    doc.objectives
        .push(phoenix_storage_surrealdb::company_os::Objective {
            objective_id: new_id("obj"),
            title: body.title,
            rationale: body.rationale,
            key_results,
            status: "active".to_string(),
            owner_unit_id: body.owner_unit_id,
            project_ids: Vec::new(),
            created_at: now_ts(),
        });
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    (
        StatusCode::CREATED,
        Json(json!({ "company": company_json(&doc) })),
    )
        .into_response()
}

async fn delete_objective(
    State(state): State<AppState>,
    Path((slug, objective_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    doc.objectives
        .retain(|objective| objective.objective_id != objective_id);
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc) })).into_response()
}

fn planned_from_body(body: &HireAlphaBody) -> Planned {
    let handle = body.handle.trim().to_lowercase();
    Planned {
        display_name: display_from_handle(&handle),
        handle,
        role_title: body.role_title.clone(),
        unit_name: body.unit_name.clone(),
        reports_to_handle: body.reports_to_handle.clone(),
        employment_type: "employee".to_string(),
        clearance: "L1_WORKER".to_string(),
        responsibilities: Vec::new(),
        bot_template: body.bot_template.clone(),
        domain_tags: Vec::new(),
        authority_grant: body.authority_grant.clone(),
        decision_authority: Vec::new(),
        max_concurrent_assignments: 3,
        role_id: None,
        unit_id: None,
    }
}

pub(crate) async fn hire_alpha(
    state: &AppState,
    owner: &str,
    key: &str,
    body: HireAlphaBody,
) -> Result<(Value, Value), RouteError> {
    let mut doc = load_company(state, owner, key).await?;
    let planned = planned_from_body(&body);
    let outcome = hire_into(state, &mut doc, &planned).await;
    save_doc(state, &doc).await?;
    if outcome["ok"] == json!(true) {
        Ok((company_json(&doc), outcome))
    } else {
        let reason = outcome["reason"]
            .as_str()
            .unwrap_or("The hire was refused.")
            .to_string();
        Err(fail(StatusCode::CONFLICT, reason))
    }
}

async fn clone_employee(
    State(_state): State<AppState>,
    Path(_slug): Path<String>,
    _principal: Principal,
    Json(_body): Json<Value>,
) -> Response {
    respond(fail(
        StatusCode::CONFLICT,
        "Company workflows cannot clone bot profiles. Create and configure a bot through Bots, then assign it from the company's Workforce panel.",
    ))
}

async fn terminate_employee(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<HandleRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let handle = body.handle.trim().to_lowercase();
    let backup = doc
        .employment(&handle)
        .and_then(|emp| emp.backup_agent_handle.clone());
    if let Some(employment) = doc.employment_mut(&handle) {
        employment.status = "terminated".to_string();
    }
    let mut promoted = 0usize;
    for employment in doc.employments.iter_mut() {
        if employment.reports_to_handle.as_deref() == Some(handle.as_str())
            && employment.is_active()
        {
            employment.reports_to_handle = backup.clone();
            promoted += 1;
        }
    }
    let replacements: Vec<(String, Option<String>)> = doc
        .units
        .iter()
        .filter(|unit| unit.lead_agent_handle.as_deref() == Some(handle.as_str()))
        .map(|unit| {
            let successor = doc
                .employments
                .iter()
                .find(|employment| {
                    employment.unit_id.as_deref() == Some(unit.unit_id.as_str())
                        && employment.is_active()
                        && employment.agent_handle.to_lowercase() != handle
                })
                .map(|employment| employment.agent_handle.clone());
            (unit.unit_id.clone(), successor)
        })
        .collect();
    for (unit_id, successor) in replacements {
        if let Some(unit) = doc.units.iter_mut().find(|unit| unit.unit_id == unit_id) {
            unit.lead_agent_handle = successor;
        }
    }
    for duty in doc.accountabilities.iter_mut() {
        if duty.active_agent_handle.as_deref() == Some(handle.as_str())
            && duty.backup_agent_handle.is_some()
        {
            duty.active_agent_handle = duty.backup_agent_handle.clone();
            duty.status = "failed_over".to_string();
            duty.failover_reason = format!("{handle} was terminated.");
            duty.failover_at = Some(now_ts());
        }
    }
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    let mut reason = "Retired.".to_string();
    if promoted > 0 {
        reason.push_str(&format!(" {promoted} reporting line(s) re-pointed."));
    }
    let outcome = hire_outcome(&handle, true, false, &reason, false);
    Json(json!({ "company": company_json(&doc), "outcome": outcome })).into_response()
}

async fn promote_employee(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<HandleRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let handle = body.handle.trim().to_lowercase();
    let Some(employment) = doc.employment_mut(&handle) else {
        return respond(fail(
            StatusCode::NOT_FOUND,
            format!("'{handle}' is not an employee of this company."),
        ));
    };
    let outcome = match employment.employment_type.as_str() {
        "employee" => {
            employment.employment_type = "manager".to_string();
            hire_outcome(&handle, true, false, "Promoted to manager.", false)
        }
        "manager" => {
            employment.employment_type = "executive".to_string();
            hire_outcome(
                &handle,
                true,
                false,
                "Promoted to executive. Its authority grant was NOT widened â€” grant capability separately.",
                false,
            )
        }
        other => hire_outcome(
            &handle,
            true,
            false,
            &format!("Promoted to {other}."),
            false,
        ),
    };
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc), "outcome": outcome })).into_response()
}

async fn review_employee(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<ReviewRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let Some(score) = body
        .score
        .filter(|score| score.is_finite() && (0.0..=1.0).contains(score))
    else {
        return respond(fail(
            StatusCode::BAD_REQUEST,
            "score must be a finite number between 0 and 1.",
        ));
    };
    let Some(employment) = doc.employment_mut(&body.handle) else {
        return respond(fail(
            StatusCode::NOT_FOUND,
            format!("Employee '{}' not found.", body.handle),
        ));
    };
    employment.performance_score = Some(score);
    employment.performance_basis = basis::MEASURED.to_string();
    employment.last_review_at = Some(now_ts());
    employment.notes = body.note;
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc), "employee": doc.employment(&body.handle), "reviewed": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_company_workspace::WorkspaceError;

    #[test]
    fn work_columns_normalize_to_task_states() {
        assert_eq!(normalize_column("todo"), Some(TaskState::Ready));
        assert_eq!(normalize_column("in_progress"), Some(TaskState::Running));
        assert_eq!(normalize_column("in_review"), Some(TaskState::Verifying));
        assert_eq!(normalize_column("done"), Some(TaskState::Completed));
        assert_eq!(normalize_column("nonsense"), None);
    }

    #[test]
    fn legacy_priority_names_keep_their_numeric_values() {
        assert_eq!(legacy_priority("low"), 1);
        assert_eq!(legacy_priority("medium"), 5);
        assert_eq!(legacy_priority("high"), 8);
        assert_eq!(legacy_priority("urgent"), 10);
        assert_eq!(legacy_priority("critical"), 10);
    }

    #[test]
    fn work_failures_map_to_explicit_route_statuses() {
        assert_eq!(
            work_failure(WorkspaceError::Invalid("bad".into())).0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            work_failure(WorkspaceError::Conflict("stale".into())).0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            work_failure(WorkspaceError::UnknownCard("card-1".into())).0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            work_failure(WorkspaceError::Storage("down".into())).0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    fn group(id: &str, parent_id: Option<&str>, owner_id: Option<&str>) -> GroupRow {
        GroupRow {
            id: id.into(),
            name: id.into(),
            parent_id: parent_id.map(str::to_string),
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: owner_id.map(str::to_string),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    fn approval(id: &str) -> ApprovalRequest {
        ApprovalRequest {
            approval_id: id.to_string(),
            kind: "external_side_effect".to_string(),
            title: id.to_string(),
            rationale: String::new(),
            payload: json!({}),
            status: "pending".to_string(),
            requested_by: "test".to_string(),
            requested_at: 0.0,
            decided_at: None,
            decided_by: None,
            decision_note: String::new(),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loop_ticks_for_one_company_are_serialized() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let active = std::sync::Arc::new(AtomicUsize::new(0));
        let peak = std::sync::Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let active = active.clone();
            let peak = peak.clone();
            handles.push(tokio::spawn(async move {
                let lock = company_tick_lock("owner", "co-serialized");
                let _guard = lock.lock().await;
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::task::yield_now().await;
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                active.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for handle in handles {
            handle.await.expect("the tick task finishes");
        }
        assert_eq!(
            peak.load(Ordering::SeqCst),
            1,
            "two ticks held the company lock at once"
        );
    }

    #[test]
    fn a_tick_delta_reapplies_over_a_concurrently_changed_document() {
        let base = CompanyDoc::default_company();
        let mut final_doc = base.clone();
        final_doc.approvals.push(approval("appr-tick"));
        let delta = TickDocDelta::between(&base, &final_doc, vec!["ok".to_string()], 1);

        // A concurrent writer saved a hire and an approval decision after the
        // tick read its snapshot, and the company had a no-progress streak.
        let mut stored = base.clone();
        stored.employments.push(Employment {
            employment_id: "co:new-hire".to_string(),
            agent_handle: "new-hire".to_string(),
            employment_type: "full_time".to_string(),
            status: "active".to_string(),
            role_id: Some("engineer".to_string()),
            unit_id: None,
            reports_to_handle: None,
            hired_at: 0.0,
            backup_agent_handle: None,
            review_cadence_days: 30,
            last_review_at: None,
            performance_score: None,
            performance_basis: "unmeasured".to_string(),
            notes: String::new(),
        });
        stored.approvals.push(approval("appr-decision"));
        stored.consecutive_no_progress_ticks = 4;

        delta.apply_to(&mut stored);

        assert!(
            stored
                .employments
                .iter()
                .any(|row| row.agent_handle == "new-hire"),
            "the concurrent hire survives the tick save"
        );
        assert!(
            stored
                .approvals
                .iter()
                .any(|row| row.approval_id == "appr-tick"),
            "the tick's approval is recorded"
        );
        assert!(
            stored
                .approvals
                .iter()
                .any(|row| row.approval_id == "appr-decision"),
            "the concurrent approval decision survives the tick save"
        );
        assert_eq!(
            stored.consecutive_no_progress_ticks, 0,
            "verified work resets the no-progress counter once"
        );
        assert!(stored.recent_outcomes.contains(&"ok".to_string()));
    }

    #[test]
    fn announce_walk_finds_a_room_nested_under_a_root() {
        let groups = vec![
            group("root", None, Some("owner")),
            group("middle", Some("root"), Some("owner")),
            group("target", Some("middle"), Some("owner")),
            group("unrelated", None, Some("owner")),
        ];
        let found = find_group_in_owner_tree(groups, "target", "owner");
        assert_eq!(found.map(|row| row.id), Some("target".to_string()));
    }

    #[test]
    fn announce_walk_does_not_reach_a_room_without_a_root_path() {
        // The old walk seeded only roots, so a group whose ancestor chain never
        // reaches a root (a detached cycle) was never visited.
        let groups = vec![
            group("a", Some("b"), Some("owner")),
            group("b", Some("a"), Some("owner")),
        ];
        assert_eq!(find_group_in_owner_tree(groups, "a", "owner"), None);
    }

    #[test]
    fn announce_walk_terminates_on_a_cycle_reachable_from_a_root() {
        let groups = vec![
            group("root", None, Some("owner")),
            group("a", Some("root"), Some("owner")),
            group("b", Some("a"), Some("owner")),
            group("a", Some("b"), Some("owner")),
        ];
        // The duplicated "a" under "b" closes a cycle; the seen set ends it.
        assert_eq!(find_group_in_owner_tree(groups, "missing", "owner"), None);
    }

    #[test]
    fn announce_walk_refuses_a_room_indexed_under_another_owner() {
        let groups = vec![
            group("root", None, Some("owner")),
            group("target", Some("root"), Some("other-owner")),
            group("below", Some("target"), Some("owner")),
        ];
        // Reaching the room stops the walk even when its owner does not match.
        assert_eq!(
            find_group_in_owner_tree(groups.clone(), "target", "owner"),
            None
        );
        // Intermediate nodes are not owner-checked: a room below a
        // foreign-owned ancestor stays reachable, exactly as before.
        assert_eq!(
            find_group_in_owner_tree(groups, "below", "owner").map(|row| row.id),
            Some("below".to_string())
        );
    }

    #[test]
    fn announce_walk_returns_an_owned_root_room() {
        let groups = vec![group("root", None, Some("owner"))];
        assert_eq!(
            find_group_in_owner_tree(groups, "root", "owner").map(|row| row.id),
            Some("root".to_string())
        );
    }
}
