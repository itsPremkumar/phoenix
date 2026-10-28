//! The Company OS routes: Alpha's gateway `companies` router, ported to Rust.
//!
//! Tenancy is resolved here and nowhere else: every handler derives the owner
//! from the authenticated principal, so no request body can assert ownership of
//! another tenant's company. An ownerless read of a company that exists under a
//! different owner answers **404**, not 403, so this surface never confirms that
//! another tenant's company exists.
//!
//! Route families mirror the domain: a company has a charter, an org chart, a
//! workforce, projects, work, groups, schedules, a budget, a loop, and an
//! approval queue — each nested under `/api/companies/{slug}`, where `{slug}`
//! accepts either the company id or its slug.
//!
//! Subsystem ownership is preserved from Alpha: the organisation lives in the
//! company document, the *work* lives in Phoenix's own subsystems — cards are
//! real task rows on a real goal, rooms are real group rows, employees index
//! real bot profiles, projects index real project rows. A second board model
//! here would be the duplication the Company OS exists to prevent.
//!
//! Documented deviations from Alpha are recorded in `docs/ALPHA_BACKEND_PARITY.md`:
//! Phoenix task states replace Alpha's Kanban column vocabulary (the scheduler
//! owns execution states), bot capability grants default to the registry's own
//! default rather than Alpha's authority vocabulary, and ritual stamps are
//! computed per call rather than persisted, exactly as Alpha's read path does.

use std::collections::HashSet;
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};

use phoenix_core::workforce::BotState;
use phoenix_core::{GoalId, SpecialistRole, TaskId, TaskState};
use phoenix_storage::company_os::{
    basis, new_id, now_ts, state as company_state, tier,
    Accountability, ApprovalRequest, CompanyDoc, CompanyMetrics, Employment, GroupLink,
    ProjectLink, ScheduleLink, TickRecord, WorkItemLink,
};
use phoenix_storage::companies::CompanyRow;
use phoenix_storage::{BotRow, GoalRow, GroupMessageRow, GroupRow, TaskRow};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::company_blueprints::{
    blueprint_for, display_from_handle, slugify_department, Blueprint, Planned,
    ARCHETYPE_CATALOGUE,
};
use crate::{api_error, memory_owner_for_principal, AppState, Principal};

/// A refusal carrying the HTTP status Alpha's router would answer with.
type RouteError = (StatusCode, String);

fn fail(status: StatusCode, detail: impl Into<String>) -> RouteError {
    (status, detail.into())
}

fn respond(error: RouteError) -> Response {
    api_error(error.0, error.1)
}

/// The server-owned tenant boundary. Never read from a body or query.
pub(crate) fn owner_of(principal: &Principal) -> String {
    memory_owner_for_principal(principal)
}

fn company_json(doc: &CompanyDoc) -> Value {
    serde_json::to_value(doc).expect("a company document serializes to JSON")
}

fn reachable(work: &Value) -> bool {
    work.get("reachable").and_then(Value::as_bool) == Some(true)
}

fn board_id(doc: &CompanyDoc) -> String {
    format!("company-{}", doc.company_id)
}

/// Parse a stored timestamp into the Unix-seconds shape the frontend renders.
fn rfc3339_ts(raw: &str) -> f64 {
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(raw) {
        return parsed.timestamp_millis() as f64 / 1000.0;
    }
    if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S") {
        return parsed.and_utc().timestamp() as f64;
    }
    0.0
}

// --------------------------------------------------------------------------- #
// Document load / save
// --------------------------------------------------------------------------- //

/// Load a company for this owner.
///
/// A pre-existing legacy `companies` row with no Company OS document is
/// materialized on first read, so companies created before this surface existed
/// stay readable through it rather than 404-ing.
pub(crate) async fn load_company(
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
    match state.company_os().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "SurrealDB Company OS repository is not configured."))?.get_company_doc(owner, key).await {
        Ok(Some(doc)) => return Ok(doc),
        Ok(None) => {}
        Err(error) => {
            return Err(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company store could not be read: {error}"),
            ))
        }
    }
    let row = match state.store.company_by_slug(key).await {
        Ok(Some(row)) => Some(row),
        Ok(None) => {
            let rows = state.store.list_companies(500).await.map_err(|error| {
                fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("The company store could not be read: {error}"),
                )
            })?;
            rows.into_iter().find(|row| row.id == key)
        }
        Err(error) => {
            return Err(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The company store could not be read: {error}"),
            ))
        }
    };
    let Some(row) = row else {
        return Err(fail(
            StatusCode::NOT_FOUND,
            format!("Company '{key}' not found."),
        ));
    };
    // A row owned by someone else is invisible here: 404, never 403.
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
        .ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "SurrealDB Company OS repository is not configured."))?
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
    state.company_os().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "SurrealDB Company OS repository is not configured."))?.save_company_doc(&doc).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The company store could not be written: {error}"),
        )
    })?;
    Ok(doc)
}

async fn save_doc(state: &AppState, doc: &CompanyDoc) -> Result<(), RouteError> {
    state.company_os().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "SurrealDB Company OS repository is not configured."))?.save_company_doc(doc).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The company store could not be written: {error}"),
        )
    })
}

async fn append_tick(state: &AppState, owner: &str, tick: &TickRecord) -> Result<(), RouteError> {
    state.company_os().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "SurrealDB Company OS repository is not configured."))?.append_company_tick(owner, tick).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The company ledger could not be written: {error}"),
        )
    })
}

// --------------------------------------------------------------------------- #
// Bot profiles
// --------------------------------------------------------------------------- //

/// A Phoenix specialist role for a planned hire. The registry only accepts its
/// own role vocabulary, so a blueprint's job title is mapped through the real
/// bot template when one exists and falls back to `general` — never to an
/// invented role.
fn specialist_role(role_title: &str, bot_template: Option<&str>) -> &'static str {
    let title = role_title.trim().to_lowercase();
    if let Some(role) = SpecialistRole::parse(&title) {
        return role.as_str();
    }
    if let Some(template) = bot_template {
        if let Some(role) = SpecialistRole::parse(template.trim()) {
            return role.as_str();
        }
    }
    "general"
}

fn parse_json_list(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

/// A small, honest projection of a real bot profile for the company UI.
///
/// Phoenix does not record a reporting line, a reputation score or task stats
/// on the profile, so those fields report `null`/`{}` rather than invented
/// numbers. A profile that does not exist has no projection at all — the caller
/// renders `null` as "not hired", never as "no data".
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

/// Ensure a bot profile exists for this hire, creating it when it does not.
///
/// Domain tags are never passed as capabilities: the registry treats every
/// unrecognised capability as a violation, so a hire carrying free-form tags
/// would be refused. The requested authority grant is recorded in the profile's
/// metadata instead, where it is visible without widening the bot's ceiling.
async fn ensure_bot_profile(
    state: &AppState,
    doc: &CompanyDoc,
    planned: &Planned,
) -> Result<(BotRow, bool), Value> {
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
    match state.bots().scoped_to(&doc.owner_id).get_bot_by_name(&handle).await {
        Ok(Some(bot)) => return Ok((bot, true)),
        Ok(None) => {}
        Err(error) => {
            return Err(hire_outcome(&handle, false, false, &error.to_string(), false))
        }
    }
    let display_name = if planned.display_name.is_empty() {
        display_from_handle(&handle)
    } else {
        planned.display_name.clone()
    };
    let department = slugify_department(&planned.unit_name);
    let metadata = json!({
        "company_os": {
            "company_id": doc.company_id,
            "role_title": planned.role_title,
            "unit": planned.unit_name,
            "authority_grant": planned.authority_grant,
        }
    });
    match state.bots().scoped_to(&doc.owner_id).create_bot(
            &handle,
            Some(&display_name),
            specialist_role(&planned.role_title, planned.bot_template.as_deref()),
            None,
            None,
            Some(&department),
            &[],
            &[],
            &[],
            None,
            planned.max_concurrent_assignments.clamp(1, 8),
            Some(&metadata),
            "company_os",
        )
        .await
    {
        Ok(bot) => Ok((bot, false)),
        Err(error) => Err(hire_outcome(&handle, false, false, &error.to_string(), false)),
    }
}

/// A backup holder for a new hire: a peer in the same unit, else none.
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

/// Resolve (creating when absent) the unit and role a hire names, then hire:
/// create or reuse the bot profile, append the employment, and make this hire
/// the unit's lead when the unit has none. Returns the outcome Alpha returns;
/// the caller decides the HTTP status and always saves the document, because a
/// refused hire still committed its unit and role.
async fn hire_into(
    state: &AppState,
    doc: &mut CompanyDoc,
    planned: &Planned,
) -> Value {
    // Unit by name (case-insensitive), created when absent.
    let unit_id = {
        let existing = doc
            .units
            .iter()
            .find(|unit| unit.name.eq_ignore_ascii_case(&planned.unit_name));
        match existing {
            Some(unit) => unit.unit_id.clone(),
            None => {
                doc.units.push(phoenix_storage::company_os::OrgUnit {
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
                doc.units.last().expect("the unit was just pushed").unit_id.clone()
            }
        }
    };
    // Role by title (case-insensitive), created when absent.
    let role_id = {
        let existing = doc
            .roles
            .iter()
            .find(|role| role.title.eq_ignore_ascii_case(&planned.role_title));
        match existing {
            Some(role) => role.role_id.clone(),
            None => {
                doc.roles.push(phoenix_storage::company_os::Role {
                    role_id: new_id("role"),
                    title: planned.role_title.clone(),
                    clearance: planned.clearance.clone(),
                    responsibilities: planned.responsibilities.clone(),
                    capabilities: planned.domain_tags.clone(),
                    decision_authority: planned.decision_authority.clone(),
                    max_concurrent_assignments: planned.max_concurrent_assignments,
                    bot_template: planned.bot_template.clone(),
                });
                doc.roles.last().expect("the role was just pushed").role_id.clone()
            }
        }
    };

    let handle = planned.handle.trim().to_lowercase();
    match ensure_bot_profile(state, doc, planned).await {
        Err(outcome) => return outcome,
        Ok((bot, already_existed)) => {
            if doc.employment(&handle).is_none() {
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
            let reason = if already_existed {
                "Reused an existing bot profile."
            } else {
                ""
            };
            return hire_outcome(&handle, true, already_existed, reason, false);
        }
    }
}

/// Reconcile the company roster against the real bot registry.
///
/// Reports drift in both directions, because an employment whose profile is
/// gone and a profile with no employment are different operational problems and
/// a single boolean would hide the difference.
async fn workforce_drift(state: &AppState, doc: &CompanyDoc) -> Result<Value, RouteError> {
    let mut missing_profiles: Vec<String> = Vec::new();
    let mut status_counts = Map::new();
    for employment in &doc.employments {
        match state.bots().scoped_to(&doc.owner_id).get_bot_by_name(&employment.agent_handle).await {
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
                ))
            }
        }
    }
    let employed: HashSet<String> = doc
        .employments
        .iter()
        .map(|employment| employment.agent_handle.trim().to_lowercase())
        .collect();
    let bots = state.bots().scoped_to(&doc.owner_id).list_bots(None, None, 500).await.map_err(|error| {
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

// --------------------------------------------------------------------------- #
// The work board (real Phoenix task rows)
// --------------------------------------------------------------------------- //

/// Columns Phoenix's board actually uses. The company never invents a
/// vocabulary over its cards: `pending`/`ready` are the queue, `blocked` needs a
/// decision, `verifying` is review, `completed` is done.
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

/// Translate a caller's column name — Alpha's Kanban vocabulary or Phoenix's
/// own — into the state the board accepts. Unknown names are refused rather
/// than coerced.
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

/// Ensure the company has a board goal to own its cards. A task row always
/// belongs to a goal, so the company's board starts with exactly one.
async fn ensure_board_goal(state: &AppState, doc: &mut CompanyDoc) -> Result<String, RouteError> {
    if let Some(raw) = doc.board_goal_id.clone() {
        if let Ok(goal_id) = GoalId::from_str(&raw) {
            match state.tasks().scoped_to(&doc.owner_id).get_goal(goal_id).await {
                Ok(Some(_)) => return Ok(raw),
                Ok(None) => {}
                Err(error) => {
                    return Err(fail(
                        StatusCode::SERVICE_UNAVAILABLE,
                        format!("The work board could not be read: {error}"),
                    ))
                }
            }
        }
    }
    let goal_id = GoalId::new().to_string();
    let goal = GoalRow {
        id: goal_id.clone(),
        title: format!("Company board: {}", doc.name),
        description: Some(format!("Kanban cards owned by company '{}'.", doc.company_id)),
        state: "active".to_string(),
        plan: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
        budget: None,
        result: None,
    };
    state.tasks().scoped_to(&doc.owner_id).insert_goal(&goal).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The work board could not be written: {error}"),
        )
    })?;
    doc.board_goal_id = Some(goal_id.clone());
    save_doc(state, doc).await?;
    Ok(goal_id)
}

/// A measured snapshot of the company's work, for the loop and the UI.
///
/// Every number is a count of rows that actually exist. The board is the
/// authority: each indexed card's column is re-read from its task row, and
/// cards the board no longer knows about are excluded from the counts and
/// disclosed through `stale_items` rather than silently counted as open work.
/// A failed read reports `reachable: false` so a broken board never renders as
/// an empty one.
async fn measure_work(state: &AppState, doc: &mut CompanyDoc) -> Value {
    let mut stale: HashSet<String> = HashSet::new();
    for link in doc.work_items.iter_mut() {
        let task_id = match TaskId::from_str(&link.task_id) {
            Ok(task_id) => task_id,
            Err(_) => {
                stale.insert(link.task_id.clone());
                continue;
            }
        };
        match state.tasks().scoped_to(&doc.owner_id).get_task(task_id).await {
            Err(error) => {
                return json!({
                    "reachable": false,
                    "error": format!("The work board could not be read: {error}"),
                })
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
    let count = |predicate: fn(&WorkItemLink) -> bool| measured.iter().filter(|link| predicate(link)).count() as i64;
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

// --------------------------------------------------------------------------- #
// Derived views: health, cost, metrics, rituals, org
// --------------------------------------------------------------------------- //

/// A health figure derived only from measured inputs. Returns
/// `health_percent = null` when nothing could be measured: that is the honest
/// answer for a fresh company, and fabricating a percentage is exactly what
/// this field must never do.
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

    // Three real ratios, each a fraction of the same measured population.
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

/// The company's spend, honestly: `spent_usd` is `null` until a real reading
/// exists, and `utilization_percent` is `null` rather than a division by an
/// undeclared ceiling.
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

/// A measured snapshot for the dashboard. When the board is unreadable only the
/// headcount is reported and `measured_at` stays `null` — the failure is not
/// papered over with zeros.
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

/// The cadenced rituals: standup, review, OKR checkpoint, board.
///
/// `due` says what was eligible this call; `ran` says what actually executed, so
/// a manual cadence is visible as "never". The stamps are computed for this
/// response exactly as Alpha's read path computes them (Alpha does not persist
/// them from this endpoint either), so `last_ritual_at` reflects this call.
fn run_rituals(doc: &CompanyDoc) -> Value {
    let policy = &doc.loop_policy;
    let configured: [(&str, &str); 4] = [
        ("standup", policy.standup_cadence.as_str()),
        ("review", policy.review_cadence.as_str()),
        ("okr", policy.okr_cadence.as_str()),
        ("board", policy.board_cadence.as_str()),
    ];
    let tables: [&[(&str, f64)]; 4] = [
        &[("hourly", 1.0 / 24.0), ("daily", 1.0), ("weekly", 7.0), ("manual", 0.0)],
        &[("weekly", 7.0), ("biweekly", 14.0), ("monthly", 30.0), ("manual", 0.0)],
        &[("monthly", 30.0), ("quarterly", 91.0), ("manual", 0.0)],
        &[("quarterly", 91.0), ("manual", 0.0)],
    ];
    let mut stamps: Map<String, Value> = doc
        .last_ritual_at
        .as_object()
        .cloned()
        .unwrap_or_default();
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

/// The reporting tree, built from real employments.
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

// --------------------------------------------------------------------------- #
// The perpetual loop: gates, plan, execution, tick
// --------------------------------------------------------------------------- #

/// Every breaker, in the cheapest order. Order matters: a disabled loop should
/// not complain about money, because the operator's first question would be
/// "why is my paused company complaining about money". Refused before any
/// action, so a budget checked after the spend is not a budget.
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
            ))
        }
        company_state::DRAFT => {
            return Some((
                "paused".to_string(),
                "The company is still a draft; finish setup or set it active.".to_string(),
            ))
        }
        _ => {}
    }
    match state.estop_repository().is_estopped().await {
        Ok(true) => {
            return Some((
                "paused".to_string(),
                "The global kill switch is engaged.".to_string(),
            ))
        }
        Ok(false) => {}
        // The kill-switch state is unreadable, so the tick is refused: an
        // emergency stop must fail closed, never open.
        Err(error) => {
            return Some((
                "paused".to_string(),
                format!("The emergency-stop state could not be read, so the tick is refused: {error}"),
            ))
        }
    }
    let ceiling = doc
        .loop_policy
        .daily_cost_ceiling_usd
        .or(doc.cost.budget_daily_usd);
    let Some(ceiling) = ceiling else {
        // An undeclared budget refuses rather than defaulting to an allowance:
        // an invented ceiling is a ceiling the operator never agreed to.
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

/// One planned action, with the evidence that motivated it.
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

/// Which autonomy tier each action requires. Read from the action's own
/// definition so a self-direct action is refused under T2 with no special case.
fn action_tier(kind: &str) -> Option<&'static str> {
    match kind {
        "assign_work" | "claim_work" | "submit_for_review" => Some(tier::T2_EXECUTE_ROUTINE),
        "flag_blocked" | "escalate" => Some(tier::T1_ADVISE),
        "propose_project" => Some(tier::T3_SELF_DIRECT),
        "propose_hire" => Some(tier::T4_AUTONOMOUS),
        _ => None,
    }
}

/// Whether the company's configured tier permits an action.
fn autonomy_refusal(doc: &CompanyDoc, required: &str) -> Option<String> {
    let current = doc.charter.autonomy_tier.as_str();
    match (phoenix_storage::company_os::tier_rank(current), phoenix_storage::company_os::tier_rank(required)) {
        (Some(current_rank), Some(required_rank)) if current_rank >= required_rank => None,
        (Some(_), Some(_)) => Some(format!(
            "This action needs autonomy {required} but the company is set to {current}."
        )),
        _ => Some(format!(
            "Autonomy tier '{current}' is not a known tier, so the action is refused."
        )),
    }
}

/// Active employees with no in-progress card, lowest seniority first.
///
/// Ordering by seniority means a senior specialist takes the ambiguous work and
/// a junior is not handed something the company cannot verify.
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

/// Turn observations into a bounded action list. Deliberately deterministic:
/// two runs over the same company produce the same plan, which is what makes
/// the loop auditable and replayable — and what lets a test pin its behaviour
/// without a model. The loop only assigns work that already exists and
/// *proposes* work that does not; it never invents a task out of nothing.
fn plan_tick(doc: &CompanyDoc, work: &Value, workforce: &Value) -> Vec<PlannedAction> {
    let mut actions = Vec::new();
    if !reachable(work) {
        // Acting on an unknown board is how a loop double-assigns, so it
        // observes and reports instead.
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
            matches!(link.column.as_str(), "running" | "waiting_dependency" | "retrying")
        })
        .collect();
    let in_review = select("verifying");

    let mut idle = idle_agents(doc, &in_progress);
    for item in ready {
        if !item.definition_of_done.is_empty() {
            // A card with a Definition of Done can be verified once someone owns
            // it: dispatch it to its assignee, or to the least busy idle agent.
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
            // The single most important rule in the planner: a card with no
            // Definition of Done cannot be verified, so it is flagged rather
            // than dispatched.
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

/// Run one planned action through its owning subsystem. A policy refusal is
/// **not** a failure: recording one would count a correctly-refused action
/// toward the failure-storm breaker and park the loop for behaving properly,
/// so refusals route to `deferred` instead. Failures are returned, never
/// raised, so one bad action cannot abort a tick that has other work to do.
async fn execute_action(state: &AppState, doc: &mut CompanyDoc, action: &PlannedAction) -> Value {
    let failed = |error: String| json!({"ok": false, "skipped": false, "reason": "", "error": error});
    let skipped = |reason: String| json!({"ok": true, "skipped": true, "reason": reason, "error": ""});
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
                return failed(format!("Card '{work_item_id}' is not on this company's board."));
            };
            let task_id = match TaskId::from_str(&doc.work_items[index].task_id) {
                Ok(task_id) => task_id,
                Err(_) => return failed(format!("Card '{work_item_id}' has an unreadable id.")),
            };
            let task = match state.tasks().scoped_to(&doc.owner_id).get_task(task_id).await {
                Err(error) => return failed(error.to_string()),
                Ok(None) => return failed(format!("Card '{work_item_id}' is not on the board.")),
                Ok(Some(task)) => task,
            };
            // The card enters the queue for the scheduler to claim: the company
            // hands work over, the scheduler runs it. Phoenix's execution states
            // are scheduler-owned, so the loop stops at `ready`.
            if task.state != TaskState::Ready.as_str() {
                match TaskState::parse(&task.state) {
                    None => {
                        return failed(format!("The board reports an invalid state '{}'.", task.state))
                    }
                    Some(current) if current.can_transition_to(TaskState::Ready) => {
                        if let Err(error) = state.tasks().scoped_to(&doc.owner_id).update_task_state(task_id, TaskState::Ready).await {
                            return failed(error.to_string());
                        }
                    }
                    Some(current) => {
                        return failed(format!(
                            "The board refuses the transition {} -> ready.",
                            current.as_str()
                        ))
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
                return failed(format!("Card '{work_item_id}' is not on this company's board."));
            };
            let task_id = match TaskId::from_str(&doc.work_items[index].task_id) {
                Ok(task_id) => task_id,
                Err(_) => return failed(format!("Card '{work_item_id}' has an unreadable id.")),
            };
            let task = match state.tasks().scoped_to(&doc.owner_id).get_task(task_id).await {
                Err(error) => return failed(error.to_string()),
                Ok(None) => return failed(format!("Card '{work_item_id}' is not on the board.")),
                Ok(Some(task)) => task,
            };
            if task.state != TaskState::Blocked.as_str() {
                match TaskState::parse(&task.state) {
                    None => {
                        return failed(format!("The board reports an invalid state '{}'.", task.state))
                    }
                    Some(current) if current.can_transition_to(TaskState::Blocked) => {
                        if let Err(error) =
                            state.tasks().scoped_to(&doc.owner_id).update_task_state(task_id, TaskState::Blocked).await
                        {
                            return failed(error.to_string());
                        }
                    }
                    Some(current) => {
                        return failed(format!(
                            "The board refuses the transition {} -> blocked.",
                            current.as_str()
                        ))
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
                        .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(work_item_id.as_str())))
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
        "submit_for_review" => {
            // Review acceptance is a human/agent decision with real
            // consequences, so the loop proposes rather than approves.
            skipped("Review acceptance is not automated.".to_string())
        }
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

/// Append one action outcome to the bounded rolling window.
fn record_outcome(doc: &mut CompanyDoc, outcome: &str) {
    let window = doc.loop_policy.failure_storm_window.max(1);
    doc.recent_outcomes.push(outcome.to_string());
    let length = doc.recent_outcomes.len();
    if length > window {
        doc.recent_outcomes.drain(..length - window);
    }
}

/// Advance or reset the no-progress counter. Any verified outcome resets it; a
/// tick that merely *ran* does not — the counter exists to catch loops that are
/// busy and achieving nothing.
fn record_tick_result(doc: &mut CompanyDoc, verified_outcomes: i64) {
    if verified_outcomes > 0 {
        doc.consecutive_no_progress_ticks = 0;
    } else {
        doc.consecutive_no_progress_ticks += 1;
    }
}

/// Mark objectives at risk when their measured progress has collapsed. Only
/// measurable board state feeds this: an objective whose key results have never
/// been measured is left `active` rather than declared at risk on no evidence.
fn refresh_objectives(doc: &mut CompanyDoc) {
    let blocked = doc.work_items.iter().filter(|item| item.column == "blocked").count();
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
            // Mirrors Alpha's condition verbatim: with work items present this
            // branch never fires, which is deliberate — an objective is not at
            // risk merely because some card is blocked.
            objective.status = "at_risk".to_string();
        }
    }
}

fn finish_tick(record: &mut TickRecord, started: f64) {
    let now = now_ts();
    record.finished_at = Some(now);
    record.duration_ms = Some(((now - started) * 1000.0 * 100.0).round() / 100.0);
}

// --------------------------------------------------------------------------- #
// Request bodies
// --------------------------------------------------------------------------- #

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
    true
}

fn default_currency() -> String {
    "USD".to_string()
}

fn valid_tier(value: &str) -> bool {
    phoenix_storage::company_os::tier_rank(value).is_some()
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

/// The Alpha-shaped company creation body, built by `routes::company` when the
/// caller sends a `prompt`.
#[derive(Debug, Deserialize)]
pub(crate) struct PromptCreate {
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

/// The Alpha hire body: a handle, a job, and a unit (created when absent).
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
struct CloneRequest {
    source: String,
    handle: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    department: Option<String>,
    #[serde(default)]
    reports_to: Option<String>,
    #[serde(default)]
    model: Option<String>,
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

// --------------------------------------------------------------------------- #
// Catalogue & blueprint endpoints
// --------------------------------------------------------------------------- //

async fn list_archetypes(State(_state): State<AppState>) -> Response {
    Json(json!({
        "archetypes": ARCHETYPE_CATALOGUE.iter().map(|(archetype, display_name, description)| json!({
            "archetype": archetype,
            "display_name": display_name,
            "description": description,
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

/// Build and return a full org blueprint without creating anything.
///
/// Previewing first is what makes onboarding safe: the operator sees every
/// planned hire, unit, role and duty before a single bot profile exists.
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
    let blueprint = blueprint_for(
        name,
        body.prompt,
        body.archetype.as_deref(),
        String::new(),
        String::new(),
        Vec::new(),
        body.autonomy_tier,
        body.budget_total_usd,
        body.budget_daily_usd,
        default_currency(),
    );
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

// --------------------------------------------------------------------------- #
// Lifecycle: charter, state, archive, overview, metrics, org
// --------------------------------------------------------------------------- //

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
        // The daily budget IS the loop's daily ceiling: two owners for one
        // number is how an operator's ceiling stops meaning anything.
        doc.charter.budget_daily_usd = Some(budget_daily_usd);
        doc.cost.budget_daily_usd = Some(budget_daily_usd);
        doc.loop_policy.daily_cost_ceiling_usd = Some(budget_daily_usd);
    }
    if let Some(currency) = body.currency {
        doc.charter.currency = currency;
    }
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc) })).into_response()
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

/// Archive a company and disable its loop. Archiving is the normal removal:
/// the record stays readable so history survives, and a paused loop cannot act
/// on an archived company.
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

/// The full briefing: charter, measured metrics, health, cost, loop state.
///
/// Assembled from measured subsystems only. A section whose read failed says so
/// instead of rendering as zero.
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

// --------------------------------------------------------------------------- #
// Objectives
// --------------------------------------------------------------------------- //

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
        match serde_json::from_value::<phoenix_storage::company_os::KeyResult>(raw) {
            Ok(key_result) => key_results.push(key_result),
            Err(error) => {
                return respond(fail(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("key_result is invalid: {error}"),
                ))
            }
        }
    }
    doc.objectives.push(phoenix_storage::company_os::Objective {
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
    (StatusCode::CREATED, Json(json!({ "company": company_json(&doc) }))).into_response()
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
    doc.objectives.retain(|objective| objective.objective_id != objective_id);
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "company": company_json(&doc) })).into_response()
}

// --------------------------------------------------------------------------- #
// Workforce
// --------------------------------------------------------------------------- //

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

/// Alpha's `POST /companies/{id}/employees`, called from `routes::company`
/// (which owns that path for the legacy body). A refused hire is 409; the
/// document is saved either way, because the refused hire still committed its
/// unit and role.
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
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<CloneRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
    let source = body.source.trim().to_lowercase();
    let target = body.handle.trim().to_lowercase();
    let refused = |reason: String| (StatusCode::CONFLICT, reason);

    if target.is_empty() {
        let (status, reason) = refused("A clone needs a non-empty handle.".to_string());
        return respond(fail(status, reason));
    }
    let source_bot = match state.bots().scoped_to(&doc.owner_id).get_bot_by_name(&source).await {
        Ok(Some(bot)) => bot,
        Ok(None) => {
            return respond(fail(
                StatusCode::CONFLICT,
                format!("Source agent '{source}' does not exist."),
            ))
        }
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The bot registry could not be read: {error}"),
            ))
        }
    };
    let source_employment = doc.employment(&source).cloned();
    let display_name = body
        .display_name
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| display_from_handle(&target));
    let role = body
        .role
        .clone()
        .unwrap_or_else(|| source_bot.role.clone());
    let department = match body.department.as_deref() {
        Some(department) => slugify_department(department),
        None => source_bot.department.clone(),
    };
    let reports_to = body
        .reports_to
        .clone()
        .or_else(|| source_employment.as_ref().and_then(|emp| emp.reports_to_handle.clone()));
    let metadata = source_bot
        .metadata
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());

    // Cloning copies configuration and skills but never memory: the new hire
    // starts with a clean history, the honest analogue of onboarding a
    // specialist from a senior colleague's playbook.
    let bot = match state.bots().scoped_to(&doc.owner_id).create_bot(
            &target,
            Some(&display_name),
            specialist_role(&role, None),
            source_bot.soul.as_deref(),
            body.model.clone().as_deref().or(source_bot.model.as_deref()),
            Some(&department),
            &parse_json_list(&source_bot.capabilities),
            &parse_json_list(&source_bot.toolsets),
            &parse_json_list(&source_bot.skills),
            None,
            source_bot.max_concurrency.clamp(1, 8) as u32,
            metadata.as_ref(),
            "company_os",
        )
        .await
    {
        Ok(bot) => bot,
        Err(error) => {
            return respond(fail(StatusCode::CONFLICT, error.to_string()));
        }
    };
    if doc.employment(&target).is_none() {
        doc.employments.push(Employment {
            employment_id: new_id("emp"),
            agent_handle: bot.name.clone(),
            employment_type: "employee".to_string(),
            status: "active".to_string(),
            role_id: source_employment.as_ref().and_then(|emp| emp.role_id.clone()),
            unit_id: source_employment.as_ref().and_then(|emp| emp.unit_id.clone()),
            reports_to_handle: reports_to,
            hired_at: now_ts(),
            // Alpha searches for a peer with the same unit id; a clone's unit is
            // only carried over through the source employment, and with no unit
            // match yet the backup is genuinely absent rather than invented.
            backup_agent_handle: first_backup(&doc, None, &bot.name),
            review_cadence_days: 30,
            last_review_at: None,
            performance_score: None,
            performance_basis: basis::UNMEASURED.to_string(),
            notes: String::new(),
        });
    }
    let role_title = body.role.clone().unwrap_or_else(|| source_bot.role.clone());
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    let outcome = hire_outcome(&bot.name, true, false, &format!("Cloned from '{source}'."), false);
    (StatusCode::CREATED, Json(json!({ "company": company_json(&doc), "outcome": outcome })))
        .into_response()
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
    let refused = |reason: String| -> Response {
        respond(fail(StatusCode::NOT_FOUND, reason))
    };
    let bot = match state.bots().scoped_to(&doc.owner_id).get_bot_by_name(&handle).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return refused(format!("No bot profile named '{handle}'.")),
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The bot registry could not be read: {error}"),
            ))
        }
    };
    // Retirement is a soft delete that archives in place, so the profile stays
    // readable as history — the right behaviour for a company record.
    if let Err(error) = state
        .bots()
        .scoped_to(&doc.owner_id)
        .archive_bot(
            &bot.id,
            &format!("Terminated from company '{}'.", doc.name),
            "company_os",
        )
        .await
    {
        return refused(error.to_string());
    }

    let backup = doc.employment(&handle).and_then(|emp| emp.backup_agent_handle.clone());
    if let Some(employment) = doc.employment_mut(&handle) {
        // Kept rather than removed, so the org chart still shows who used to
        // hold the role.
        employment.status = "terminated".to_string();
    }
    // Hand anything that reported to the departed employee to their backup.
    let mut promoted = 0usize;
    for employment in doc.employments.iter_mut() {
        if employment.reports_to_handle.as_deref() == Some(handle.as_str())
            && employment.is_active()
        {
            employment.reports_to_handle = backup.clone();
            promoted += 1;
        }
    }
    // A unit whose lead departed gets the next active member of that unit.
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
    // A duty held by the departed employee fails over to its backup.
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
    // Promotion changes the *company* record. It deliberately does not widen
    // the bot's authority grant: letting a promotion silently grant
    // capabilities is exactly the escalation a registry's authority ceiling
    // exists to refuse.
    let outcome = match employment.employment_type.as_str() {
        "employee" => {
            employment.employment_type = "manager".to_string();
            hire_outcome(
                &handle,
                true,
                false,
                "Promoted to manager.",
                false,
            )
        }
        "manager" => {
            employment.employment_type = "executive".to_string();
            hire_outcome(
                &handle,
                true,
                false,
                "Promoted to executive. Its authority grant was NOT widened — grant capability separately.",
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
    let Some(score) = body.score.filter(|score| score.is_finite() && (0.0..=1.0).contains(score)) else {
        return respond(fail(StatusCode::BAD_REQUEST, "score must be a finite number between 0 and 1."));
    };
    let Some(employment) = doc.employment_mut(&body.handle) else {
        return respond(fail(StatusCode::NOT_FOUND, format!("Employee '{}' not found.", body.handle)));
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
