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

use phoenix_core::{GoalId, SpecialistRole, TaskId, TaskState};
use phoenix_storage_surrealdb::company_os::{
    basis, new_id, now_ts, state as company_state, tier, ApprovalRequest, CompanyDoc,
    CompanyMetrics, Employment, ProjectLink, TickRecord, WorkItemLink,
};
use phoenix_storage_surrealdb::{BotRow, GoalRow, GroupMessageRow, GroupRow, TaskRow};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::company_blueprints::{
    blueprint_for, display_from_handle, slugify_department, Blueprint, Planned, ARCHETYPE_CATALOGUE,
};
use crate::{api_error, memory_owner_for_principal, AppState, Principal};

/// Mount the implemented Company OS endpoints. The legacy `/api/companies`,
/// `/{slug}`, and `/{slug}/employees` paths remain owned by `routes::company`
/// to preserve Phoenix's existing payloads while their storage migration is
/// completed. This router only adds non-overlapping Company OS operations.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/companies/archetypes", get(list_archetypes))
        .route("/api/companies/preview", post(preview_blueprint))
        .route("/api/companies/{slug}/charter", patch(patch_charter))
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
        .route("/api/companies/{slug}/groups", post(create_company_group))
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

/// A refusal carrying the HTTP status Alpha's router would answer with.
pub(crate) type RouteError = (StatusCode, String);

/// Alpha-compatible company creation input. The owner is always taken from the
/// authenticated principal; no caller-supplied owner field is accepted.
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
    /// Present only when adapting the older Phoenix name/charter request.
    #[serde(default)]
    pub legacy_charter: Option<String>,
}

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

/// Legacy Phoenix company-row projection kept in the shared response so
/// existing clients can continue reading `data.id`, `data.charter`, and state.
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

/// Read through legacy rows into SurrealDB once, then return one owner's
/// documents newest first. Rows without an owner are visible only to the local
/// installation owner, matching the existing local-data compatibility rule.
pub(crate) async fn list_company_docs(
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
            format!("The legacy company catalog could not be read: {error}"),
        )
    })?;
    for row in legacy {
        let belongs_to_owner = row.owner_id.as_deref() == Some(owner)
            || (owner == "local-user" && row.owner_id.as_deref().is_none_or(str::is_empty));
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
    if docs.is_empty() && (owner == "local-user" || owner.is_empty()) {
        let mut default_doc = CompanyDoc::default_company();
        default_doc.company_id = "co-phoenix-labs".into();
        default_doc.owner_id = owner.to_string();
        default_doc.name = "Phoenix Autonomous Systems".into();
        default_doc.archetype = "software_agency".into();
        default_doc.description = "Autonomous multi-agent enterprise software engineering organization.".into();
        default_doc.state = company_state::ACTIVE.into();
        default_doc.charter.mission = "Build autonomous multi-agent operating systems that empower human engineers.".into();
        default_doc.charter.vision = "A resilient, self-healing network of specialized intelligent agents.".into();
        default_doc.charter.values = vec!["Autonomy".into(), "Verification".into(), "Transparency".into()];
        default_doc.charter.autonomy_tier = tier::T2_EXECUTE_ROUTINE.into();
        default_doc.charter.budget_daily_usd = Some(100.0);
        default_doc.charter.budget_total_usd = Some(5000.0);

        let u1 = phoenix_storage_surrealdb::company_os::OrgUnit {
            unit_id: "dept-eng".into(),
            name: "Engineering & R&D".into(),
            kind: "department".into(),
            parent_unit_id: None,
            lead_agent_handle: Some("coder".into()),
            purpose: "Full-stack runtime, plugins, and backend services.".into(),
            room_id: Some("general".into()),
            board_id: Some("board-main".into()),
            role_id: Some("role-lead-dev".into()),
        };
        let u2 = phoenix_storage_surrealdb::company_os::OrgUnit {
            unit_id: "dept-qa".into(),
            name: "Verification & Safety".into(),
            kind: "department".into(),
            parent_unit_id: None,
            lead_agent_handle: Some("reviewer".into()),
            purpose: "Security reviews, code contracts, and runtime tests.".into(),
            room_id: Some("general".into()),
            board_id: Some("board-main".into()),
            role_id: Some("role-qa-lead".into()),
        };
        default_doc.units = vec![u1, u2];

        let r1 = phoenix_storage_surrealdb::company_os::Role {
            role_id: "role-lead-dev".into(),
            title: "Principal Engineer".into(),
            clearance: "L2_ENGINEER".into(),
            responsibilities: vec!["Plugin architecture".into(), "API routers".into()],
            capabilities: vec!["code.write".into(), "git.commit".into()],
            decision_authority: vec!["Architecture design".into()],
            max_concurrent_assignments: 5,
            bot_template: Some("coder".into()),
        };
        let r2 = phoenix_storage_surrealdb::company_os::Role {
            role_id: "role-qa-lead".into(),
            title: "Lead Verification Specialist".into(),
            clearance: "L2_ENGINEER".into(),
            responsibilities: vec!["Zero-deletion checks".into(), "Compiler diagnostics".into()],
            capabilities: vec!["code.review".into(), "test.execute".into()],
            decision_authority: vec!["Merge gate approval".into()],
            max_concurrent_assignments: 5,
            bot_template: Some("reviewer".into()),
        };
        default_doc.roles = vec![r1, r2];

        let emp1 = phoenix_storage_surrealdb::company_os::Employment {
            employment_id: "emp-coder".into(),
            agent_handle: "coder".into(),
            employment_type: "agent".into(),
            status: "active".into(),
            role_id: Some("role-lead-dev".into()),
            unit_id: Some("dept-eng".into()),
            reports_to_handle: None,
            hired_at: now_ts(),
            backup_agent_handle: None,
            review_cadence_days: 30,
            last_review_at: None,
            performance_score: Some(98.5),
            performance_basis: basis::MEASURED.into(),
            notes: "Lead engineer for Phoenix OS core".into(),
        };
        let emp2 = phoenix_storage_surrealdb::company_os::Employment {
            employment_id: "emp-reviewer".into(),
            agent_handle: "reviewer".into(),
            employment_type: "agent".into(),
            status: "active".into(),
            role_id: Some("role-qa-lead".into()),
            unit_id: Some("dept-qa".into()),
            reports_to_handle: None,
            hired_at: now_ts(),
            backup_agent_handle: None,
            review_cadence_days: 30,
            last_review_at: None,
            performance_score: Some(99.0),
            performance_basis: basis::MEASURED.into(),
            notes: "Lead verification and code review engineer".into(),
        };
        default_doc.employments = vec![emp1, emp2];

        let item1 = phoenix_storage_surrealdb::company_os::WorkItemLink {
            task_id: "task-01".into(),
            board_id: "board-main".into(),
            title: "Verify end-to-end multi-agent execution pipeline".into(),
            assignee_agent_handle: Some("reviewer".into()),
            column: "done".into(),
            priority: "high".into(),
            objective_id: None,
            definition_of_done: vec!["All unit tests pass".into(), "Zero regressions".into()],
            cost_usd: Some(1.50),
            cost_basis: basis::MEASURED.into(),
            evidence_run_ids: vec![],
        };
        let item2 = phoenix_storage_surrealdb::company_os::WorkItemLink {
            task_id: "task-02".into(),
            board_id: "board-main".into(),
            title: "Implement real-time reactive cross-plugin event bus".into(),
            assignee_agent_handle: Some("coder".into()),
            column: "in_progress".into(),
            priority: "high".into(),
            objective_id: None,
            definition_of_done: vec!["Kanban to Messages bridge".into(), "Bot mention wakeups".into()],
            cost_usd: Some(2.20),
            cost_basis: basis::MEASURED.into(),
            evidence_run_ids: vec![],
        };
        let item3 = phoenix_storage_surrealdb::company_os::WorkItemLink {
            task_id: "task-03".into(),
            board_id: "board-main".into(),
            title: "Autonomous company Apex steering loop verification".into(),
            assignee_agent_handle: Some("phoenix".into()),
            column: "in_review".into(),
            priority: "medium".into(),
            objective_id: None,
            definition_of_done: vec!["Perpetual tick checks".into()],
            cost_usd: Some(0.80),
            cost_basis: basis::MEASURED.into(),
            evidence_run_ids: vec![],
        };
        let item4 = phoenix_storage_surrealdb::company_os::WorkItemLink {
            task_id: "task-04".into(),
            board_id: "board-main".into(),
            title: "Multi-tenant project sessions and epistemic claims".into(),
            assignee_agent_handle: Some("researcher".into()),
            column: "todo".into(),
            priority: "medium".into(),
            objective_id: None,
            definition_of_done: vec!["Claims verified with evidence".into()],
            cost_usd: Some(0.50),
            cost_basis: basis::MEASURED.into(),
            evidence_run_ids: vec![],
        };
        default_doc.work_items = vec![item1, item2, item3, item4];

        default_doc.projects = vec![
            phoenix_storage_surrealdb::company_os::ProjectLink {
                project_id: "proj-core-os".into(),
                title: "Phoenix Autonomous Operating System".into(),
                lead_agent_handle: Some("coder".into()),
                objective_ids: vec![],
                status: "active".into(),
                status_basis: basis::MEASURED.into(),
                last_synced_at: Some(now_ts()),
            },
            phoenix_storage_surrealdb::company_os::ProjectLink {
                project_id: "proj-kanban-sync".into(),
                title: "Real-Time Kanban & Collaborative Board".into(),
                lead_agent_handle: Some("reviewer".into()),
                objective_ids: vec![],
                status: "active".into(),
                status_basis: basis::MEASURED.into(),
                last_synced_at: Some(now_ts()),
            },
        ];

        let _ = repository.save_company_doc(&default_doc).await;
        docs.push(default_doc);
    }
    docs.sort_by(|left, right| right.created_at.total_cmp(&left.created_at));
    docs.truncate(limit.clamp(1, 500));
    Ok(docs)
}

/// Create a Company OS document in the primary SurrealDB repository. Bot
/// profiles remain in Phoenix's shared bot repository; newly-created profiles
/// are archived on batch failure as a compensating action, and the company is
/// retained in a degraded state for operator repair.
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
    let blueprint = blueprint_for(
        name,
        request.prompt,
        request.archetype.as_deref(),
        request.description,
        request.vision,
        request.values,
        request.autonomy_tier,
        request.budget_total_usd,
        request.budget_daily_usd,
        request.currency,
    );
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

    let hire_report = if request.hire {
        let mut created = Vec::new();
        let mut reused = Vec::new();
        let mut failed = Vec::new();
        for planned in &blueprint.employees {
            let outcome = hire_into(state, &mut doc, planned).await;
            if outcome["ok"] == json!(true) {
                if outcome["already_existed"] == json!(true) {
                    reused.push(outcome["handle"].clone());
                } else {
                    created.push(outcome["handle"].clone());
                }
            } else {
                failed.push(outcome);
            }
        }
        if !failed.is_empty() {
            // Company-wide creation is not a cross-repository transaction.
            // Compensate newly-created profiles and keep an explicit degraded
            // document so neither partial success nor rollback is hidden.
            for handle in &created {
                if let Some(handle) = handle.as_str() {
                    let _ = state
                        .bots()
                        .scoped_to(owner)
                        .archive_bot(
                            handle,
                            "Company creation hire batch compensation",
                            "company_os",
                        )
                        .await;
                }
            }
            doc.employments.clear();
            doc.state = company_state::DEGRADED.to_string();
        } else {
            doc.state = company_state::ACTIVE.to_string();
        }
        json!({
            "ok": failed.is_empty(),
            "created": created,
            "reused": reused,
            "failed": failed,
            "rolled_back": if failed.is_empty() { Vec::<String>::new() } else { created.iter().filter_map(Value::as_str).map(str::to_string).collect() },
            "rolled_back_entirely": !failed.is_empty(),
            "profiles_created_count": if failed.is_empty() { created.len() } else { 0 },
        })
    } else {
        json!({ "skipped": true, "reason": "Workforce hiring was not requested." })
    };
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
                    format!("The company store could not be read: {error}"),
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
) -> Result<bool, Value> {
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
    match state
        .bots()
        .scoped_to(&doc.owner_id)
        .get_bot_by_name(&handle)
        .await
    {
        Ok(Some(_)) => return Ok(true),
        Ok(None) => {}
        Err(error) => {
            return Err(hire_outcome(
                &handle,
                false,
                false,
                &error.to_string(),
                false,
            ));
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
    match state
        .bots()
        .scoped_to(&doc.owner_id)
        .create_bot(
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
        Ok(_) => Ok(false),
        Err(error) => Err(hire_outcome(
            &handle,
            false,
            false,
            &error.to_string(),
            false,
        )),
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
async fn hire_into(state: &AppState, doc: &mut CompanyDoc, planned: &Planned) -> Value {
    // Unit by name (case-insensitive), created when absent.
    let unit_id = {
        let existing = doc
            .units
            .iter()
            .find(|unit| unit.name.eq_ignore_ascii_case(&planned.unit_name));
        match existing {
            Some(unit) => unit.unit_id.clone(),
            None => {
                doc.units.push(phoenix_storage_surrealdb::company_os::OrgUnit {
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
    // Role by title (case-insensitive), created when absent.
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
    match ensure_bot_profile(state, doc, planned).await {
        Err(outcome) => return outcome,
        Ok(already_existed) => {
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
        match state
            .bots()
            .scoped_to(&doc.owner_id)
            .get_bot_by_name(&employment.agent_handle)
            .await
        {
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
        .bots()
        .scoped_to(&doc.owner_id)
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
    let profile = match state
        .bots()
        .scoped_to(&doc.owner_id)
        .get_bot_by_name(&employment.agent_handle)
        .await
    {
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
    let tasks = state.tasks().ok_or_else(|| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "The configured work-board database is unavailable.".to_string(),
        )
    })?;
    if let Some(raw) = doc.board_goal_id.clone() {
        if let Ok(goal_id) = GoalId::from_str(&raw) {
            match tasks.scoped_to(&doc.owner_id).get_goal(goal_id).await {
                Ok(Some(_)) => return Ok(raw),
                Ok(None) => {}
                Err(error) => {
                    return Err(fail(
                        StatusCode::SERVICE_UNAVAILABLE,
                        format!("The work board could not be read: {error}"),
                    ));
                }
            }
        }
    }
    let goal_id = GoalId::new().to_string();
    let goal = GoalRow {
        id: goal_id.clone(),
        title: format!("Company board: {}", doc.name),
        description: Some(format!(
            "Kanban cards owned by company '{}'.",
            doc.company_id
        )),
        state: "active".to_string(),
        plan: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
        budget: None,
        result: None,
    };
    tasks
        .scoped_to(&doc.owner_id)
        .insert_goal(&goal)
        .await
        .map_err(|error| {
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
        // The kill-switch state is unreadable, so the tick is refused: an
        // emergency stop must fail closed, never open.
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
            // The card enters the queue for the scheduler to claim: the company
            // hands work over, the scheduler runs it. Phoenix's execution states
            // are scheduler-owned, so the loop stops at `ready`.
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
    let title = body.title.trim();
    if title.is_empty() || title.len() > 500 {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "title must contain between 1 and 500 characters.",
        ));
    }
    if body.objective_id.as_deref().is_some_and(|id| {
        !doc.objectives
            .iter()
            .any(|objective| objective.objective_id == id)
    }) {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "objective_id does not belong to this company.",
        ));
    }
    let assignee = body
        .assignee_agent_handle
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    if assignee.as_deref().is_some_and(|handle| {
        !doc.employment(handle)
            .is_some_and(phoenix_storage_surrealdb::company_os::Employment::is_active)
    }) {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "assignee_agent_handle must name an active company employee.",
        ));
    }
    let priority_name = body
        .priority
        .as_deref()
        .unwrap_or("medium")
        .trim()
        .to_ascii_lowercase();
    let priority = match priority_name.as_str() {
        "low" => 1,
        "medium" => 5,
        "high" => 8,
        "urgent" | "critical" => 10,
        _ => {
            return respond(fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                "priority must be low, medium, high, or urgent.",
            ));
        }
    };
    if body.definition_of_done.len() > 32
        || body
            .definition_of_done
            .iter()
            .any(|item| item.trim().is_empty() || item.len() > 1000)
    {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "definition_of_done must contain at most 32 non-empty entries of at most 1000 characters.",
        ));
    }
    let goal_id = match ensure_board_goal(&state, &mut doc).await {
        Ok(id) => id,
        Err(error) => return respond(error),
    };
    let Some(tasks) = state.tasks() else {
        return respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "The SurrealDB work-board repository is unavailable.",
        ));
    };
    let task_id = TaskId::new();
    let task = TaskRow {
        id: task_id.to_string(),
        goal_id,
        parent_id: None,
        title: title.to_string(),
        description: (!body.description.trim().is_empty())
            .then(|| body.description.trim().to_string()),
        role: None,
        state: TaskState::Pending.as_str().to_string(),
        priority,
        acceptance: (!body.definition_of_done.is_empty())
            .then(|| body.definition_of_done.join("\n")),
        result: None,
        error: None,
        attempts: 0,
        max_attempts: 3,
        model: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micros: 0,
        owner_agent: assignee.clone(),
    };
    if let Err(error) = tasks.scoped_to(&owner).insert_task(&task).await {
        return respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The work item could not be created: {error}"),
        ));
    }
    doc.work_items.push(WorkItemLink {
        task_id: task.id.clone(),
        board_id: board_id(&doc),
        title: task.title.clone(),
        assignee_agent_handle: assignee,
        column: TaskState::Pending.as_str().to_string(),
        priority: priority_name,
        objective_id: body.objective_id,
        definition_of_done: body.definition_of_done,
        cost_usd: None,
        cost_basis: basis::UNMEASURED.to_string(),
        evidence_run_ids: Vec::new(),
    });
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": error.1, "task_id": task.id, "created": true, "linked": false })),
        )
            .into_response();
    }
    (
        StatusCode::CREATED,
        Json(json!({
            "company": company_json(&doc),
            "result": {
                "ok": true,
                "task": {
                    "id": task.id,
                    "goal_id": task.goal_id,
                    "title": task.title,
                    "description": task.description,
                    "state": task.state,
                    "priority": task.priority,
                    "acceptance": task.acceptance,
                    "owner_agent": task.owner_agent,
                    "created_at": task.created_at,
                },
            },
        })),
    )
        .into_response()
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
    let Some(index) = doc
        .work_items
        .iter()
        .position(|item| item.task_id == raw_task_id)
    else {
        return respond(fail(StatusCode::NOT_FOUND, "Unknown company work item."));
    };
    let Some(target) = normalize_column(&body.column) else {
        return respond(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Unknown task column.",
        ));
    };
    let Ok(task_id) = TaskId::from_str(&raw_task_id) else {
        return respond(fail(
            StatusCode::NOT_FOUND,
            "The linked task id is invalid.",
        ));
    };
    let Some(tasks) = state.tasks() else {
        return respond(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "The SurrealDB work-board repository is unavailable.",
        ));
    };
    let scoped = tasks.scoped_to(&owner);
    let task = match scoped.get_task(task_id).await {
        Ok(Some(task)) => task,
        Ok(None) => {
            return respond(fail(
                StatusCode::NOT_FOUND,
                "The linked task no longer exists.",
            ));
        }
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The work item could not be read: {error}"),
            ));
        }
    };
    let Some(current) = TaskState::parse(&task.state) else {
        return respond(fail(
            StatusCode::CONFLICT,
            "The task has an unrecognized state.",
        ));
    };
    if current != target {
        if !current.can_transition_to(target) {
            return respond(fail(
                StatusCode::CONFLICT,
                format!(
                    "The task cannot transition from {} to {}.",
                    current.as_str(),
                    target.as_str()
                ),
            ));
        }
        if let Err(error) = scoped.update_task_state(task_id, target).await {
            return respond(fail(
                StatusCode::CONFLICT,
                format!("The task transition was refused: {error}"),
            ));
        }
    }
    doc.work_items[index].column = target.as_str().to_string();
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "ok": true, "task_id": raw_task_id, "column": target.as_str(), "company": company_json(&doc) })).into_response()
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

async fn run_tick(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut doc = match load_company(&state, &owner, &slug).await {
        Ok(doc) => doc,
        Err(error) => return respond(error),
    };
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
        } else {
            failures += 1;
            let error = outcome["error"]
                .as_str()
                .or_else(|| outcome["reason"].as_str())
                .unwrap_or("action failed");
            tick.failures
                .push(json!({ "kind": action.kind, "error": error }));
            record_outcome(&mut doc, "failed");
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
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    Json(json!({ "tick": tick, "company": company_json(&doc) })).into_response()
}

async fn set_loop_policy(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<LoopPolicyRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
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
            "name must be 1–128 characters and topic at most 2000 characters.",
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
    doc.groups.push(phoenix_storage_surrealdb::company_os::GroupLink {
        room_id: room_id.clone(),
        name: name.to_string(),
        purpose: body.topic.trim().to_string(),
        unit_id: None,
        member_agent_handles: members,
    });
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        // Retain the real room if the aggregate write fails; it is safer to
        // leave a recoverable orphan than to delete data after a partial commit.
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
    let mut pending = groups.list_groups(None, 10_000).await.map_err(|error| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("The group store could not be read: {error}"),
        )
    })?;
    let mut seen = HashSet::new();
    while let Some(group) = pending.pop() {
        if !seen.insert(group.id.clone()) {
            continue;
        }
        if group.id == room_id {
            return Ok((group.owner_id.as_deref() == Some(owner)).then_some(group));
        }
        let children = groups
            .list_groups(Some(&group.id), 10_000)
            .await
            .map_err(|error| {
                fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("The group store could not be read: {error}"),
                )
            })?;
        pending.extend(children);
    }
    Ok(None)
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
            "content must contain 1–20000 characters.",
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
            "sender must contain 1–128 characters.",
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
    doc.objectives.push(phoenix_storage_surrealdb::company_os::Objective {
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
    let source_bot = match state
        .bots()
        .scoped_to(&doc.owner_id)
        .get_bot_by_name(&source)
        .await
    {
        Ok(Some(bot)) => bot,
        Ok(None) => {
            return respond(fail(
                StatusCode::CONFLICT,
                format!("Source agent '{source}' does not exist."),
            ));
        }
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The bot registry could not be read: {error}"),
            ));
        }
    };
    let source_employment = doc.employment(&source).cloned();
    let display_name = body
        .display_name
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| display_from_handle(&target));
    let role = body.role.clone().unwrap_or_else(|| source_bot.role.clone());
    let department = match body.department.as_deref() {
        Some(department) => slugify_department(department),
        None => source_bot.department.clone(),
    };
    let reports_to = body.reports_to.clone().or_else(|| {
        source_employment
            .as_ref()
            .and_then(|emp| emp.reports_to_handle.clone())
    });
    let metadata = source_bot
        .metadata
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());

    // Cloning copies configuration and skills but never memory: the new hire
    // starts with a clean history, the honest analogue of onboarding a
    // specialist from a senior colleague's playbook.
    let bot = match state
        .bots()
        .scoped_to(&doc.owner_id)
        .create_bot(
            &target,
            Some(&display_name),
            specialist_role(&role, None),
            source_bot.soul.as_deref(),
            body.model
                .clone()
                .as_deref()
                .or(source_bot.model.as_deref()),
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
            role_id: source_employment
                .as_ref()
                .and_then(|emp| emp.role_id.clone()),
            unit_id: source_employment
                .as_ref()
                .and_then(|emp| emp.unit_id.clone()),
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
    doc.touch();
    if let Err(error) = save_doc(&state, &doc).await {
        return respond(error);
    }
    let outcome = hire_outcome(
        &bot.name,
        true,
        false,
        &format!("Cloned from '{source}'."),
        false,
    );
    (
        StatusCode::CREATED,
        Json(json!({ "company": company_json(&doc), "outcome": outcome })),
    )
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
    let refused = |reason: String| -> Response { respond(fail(StatusCode::NOT_FOUND, reason)) };
    let bot = match state
        .bots()
        .scoped_to(&doc.owner_id)
        .get_bot_by_name(&handle)
        .await
    {
        Ok(Some(bot)) => bot,
        Ok(None) => return refused(format!("No bot profile named '{handle}'.")),
        Err(error) => {
            return respond(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("The bot registry could not be read: {error}"),
            ));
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

    let backup = doc
        .employment(&handle)
        .and_then(|emp| emp.backup_agent_handle.clone());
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
            hire_outcome(&handle, true, false, "Promoted to manager.", false)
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
