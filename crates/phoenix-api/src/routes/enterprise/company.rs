//! The company routes.
//!
//! The company OS lives in the store; these routes are the operator surface over it.
//! Every write answers with the row as the store now holds it, so what an operator
//! sees is what was written. A figure is refused without its basis: a number the
//! caller cannot classify is a number that will be misread later.

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_storage_surrealdb::companies::MeasurementBasis;
use serde::Deserialize;
use serde_json::json;

use crate::{memory_owner_for_principal, AppState, Principal};

/// The company routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/companies", get(list_companies).post(create_company))
        .route("/api/companies/{slug}", get(get_company))
        .route(
            "/api/companies/{slug}/employees",
            get(list_employees).post(hire),
        )
        .route(
            "/api/companies/{slug}/figures",
            get(list_figures).post(record_figure),
        )
}

/// The query for the company list.
#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    /// How many to return.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The companies, newest first.
async fn list_companies(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(query): Query<LimitQuery>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    match super::companies::list_company_docs(&state, &owner, query.limit.unwrap_or(50)).await {
        Ok(rows) => {
            let companies: Vec<serde_json::Value> = rows
                .iter()
                .map(|doc| serde_json::to_value(doc).expect("company document serializes"))
                .collect();
            let legacy: Vec<serde_json::Value> = rows
                .iter()
                .map(super::companies::legacy_company_json)
                .collect();
            Json(json!({ "companies": companies, "count": rows.len(), "data": legacy }))
                .into_response()
        }
        Err(error) => crate::api_error(error.0, error.1),
    }
}

/// The body of a company creation.
#[derive(Debug, Deserialize)]
pub struct CreateCompany {
    /// The company's name.
    #[serde(default)]
    pub name: Option<String>,
    /// The charter it operates under.
    #[serde(default)]
    pub charter: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub archetype: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub vision: String,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub autonomy_tier: Option<String>,
    #[serde(default)]
    pub budget_total_usd: Option<f64>,
    #[serde(default)]
    pub budget_daily_usd: Option<f64>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default = "default_hire")]
    pub hire: bool,
}

fn default_hire() -> bool {
    true
}

/// Create a company.
async fn create_company(
    axum::extract::State(state): axum::extract::State<AppState>,
    principal: Principal,
    Json(body): Json<CreateCompany>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let name = body.name.unwrap_or_default();
    let uses_legacy_request = body.prompt.is_none();
    let legacy_charter = body.charter.unwrap_or_default();
    let prompt = body.prompt.unwrap_or_else(|| {
        if legacy_charter.trim().len() >= 5 {
            legacy_charter.clone()
        } else {
            format!("Create a company named {name}")
        }
    });
    let os_body = super::companies::CreateCompanyRequest {
        prompt,
        name,
        archetype: body.archetype,
        description: body.description,
        vision: body.vision,
        values: body.values,
        autonomy_tier: body
            .autonomy_tier
            .unwrap_or_else(|| "T1_advise".to_string()),
        budget_total_usd: body.budget_total_usd,
        budget_daily_usd: body.budget_daily_usd,
        currency: body.currency.unwrap_or_else(|| "USD".to_string()),
        hire: body.hire,
        legacy_charter: uses_legacy_request.then_some(legacy_charter),
    };
    match super::companies::create_company_doc(&state, &owner, os_body).await {
        Ok((company, hire)) => {
            let legacy = super::companies::legacy_company_json(&company);
            (
                StatusCode::CREATED,
                Json(json!({
                    "company": company,
                    "hire": hire,
                    "data": legacy,
                })),
            )
                .into_response()
        }
        Err(error) => crate::api_error(error.0, error.1),
    }
}

/// The company with a slug.
async fn get_company(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    match super::companies::load_company(&state, &owner, &slug).await {
        Ok(company) => {
            let legacy = super::companies::legacy_company_json(&company);
            Json(json!({ "company": company, "data": legacy })).into_response()
        }
        Err(error) => crate::api_error(error.0, error.1),
    }
}

/// The roster of a company.
async fn list_employees(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    match super::companies::list_company_employees(&state, &owner, &slug).await {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => crate::api_error(error.0, error.1),
    }
}

/// The body of a hire.
#[derive(Debug, Deserialize)]
pub struct HireRequest {
    /// The bot profile being hired. It has to exist.
    #[serde(default)]
    pub bot_id: Option<String>,
    /// The employee's role in the company.
    #[serde(default = "default_role")]
    pub role: String,
    /// The department, when the company names one.
    #[serde(default)]
    pub department_id: Option<String>,
    /// Alpha Company OS hire fields.
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub role_title: Option<String>,
    #[serde(default)]
    pub unit_name: Option<String>,
    #[serde(default)]
    pub reports_to_handle: Option<String>,
    #[serde(default)]
    pub bot_template: Option<String>,
    #[serde(default)]
    pub authority_grant: Option<Vec<String>>,
}

/// The default role of a hire.
fn default_role() -> String {
    "worker".into()
}

/// Hire a bot profile onto the roster.
async fn hire(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<HireRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let (handle, role_title, unit_name, bot_id) =
        match (body.handle, body.role_title, body.unit_name, body.bot_id) {
            (Some(handle), Some(role_title), Some(unit_name), _) => {
                (handle, role_title, unit_name, None)
            }
            (None, None, None, Some(bot_id)) => {
                let bot = match state.bots().scoped_to(&owner).get_bot(&bot_id).await {
                    Ok(Some(bot)) => bot,
                    Ok(None) => return crate::api_error(StatusCode::NOT_FOUND, "no such bot"),
                    Err(error) => {
                        return crate::api_error(
                            StatusCode::SERVICE_UNAVAILABLE,
                            format!("The bot registry could not be read: {error}"),
                        );
                    }
                };
                let unit = body
                    .department_id
                    .clone()
                    .or_else(|| (!bot.department.is_empty()).then(|| bot.department.clone()))
                    .unwrap_or_else(|| "General".to_string());
                (bot.name, body.role, unit, Some(bot.id))
            }
            _ => {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "provide either handle, role_title, and unit_name, or the legacy bot_id fields",
                );
            }
        };
    let alpha_body = super::companies::HireAlphaBody {
        handle: handle.clone(),
        role_title: role_title.clone(),
        unit_name,
        reports_to_handle: body.reports_to_handle,
        bot_template: body.bot_template,
        authority_grant: body.authority_grant,
    };
    match super::companies::hire_alpha(&state, &owner, &slug, alpha_body).await {
        Ok((company, outcome)) => {
            if let Some(bot_id) = bot_id {
                let doc = match super::companies::load_company(&state, &owner, &slug).await {
                    Ok(doc) => doc,
                    Err(error) => return crate::api_error(error.0, error.1),
                };
                let employment = doc.employment(&handle);
                return (
                    StatusCode::CREATED,
                    Json(json!({
                        "company": company,
                        "outcome": outcome,
                        "data": {
                            "id": handle,
                            "company_id": doc.company_id,
                            "bot_id": bot_id,
                            "department_id": employment.and_then(|row| row.unit_id.clone()),
                            "role": role_title,
                            "state": "hired",
                            "hired_at": chrono::DateTime::from_timestamp(
                                phoenix_storage_surrealdb::company_os::now_ts() as i64,
                                0,
                            )
                            .map(|value| value.to_rfc3339()),
                        }
                    })),
                )
                    .into_response();
            }
            (
                StatusCode::CREATED,
                Json(json!({ "company": company, "outcome": outcome })),
            )
                .into_response()
        }
        Err(error) => crate::api_error(error.0, error.1),
    }
}

/// The body of a figure.
#[derive(Debug, Deserialize)]
pub struct FigureRequest {
    /// What the figure counts.
    pub metric: String,
    /// `actual`, `budgeted`, `projected` or `quote`. There is no default: a figure
    /// whose basis the caller cannot say will be misread later.
    pub basis: String,
    /// The value, in the metric's own unit.
    pub value: i64,
    /// The unit.
    #[serde(default = "default_unit")]
    pub unit: String,
    /// Who recorded it.
    pub recorded_by: String,
}

/// The default unit of a figure.
fn default_unit() -> String {
    "count".into()
}

/// Record a figure.
async fn record_figure(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
    principal: Principal,
    Json(body): Json<FigureRequest>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let company = match super::companies::load_company(&state, &owner, &slug).await {
        Ok(company) => company,
        Err(error) => return crate::api_error(error.0, error.1),
    };
    // The basis is parsed here and refused here: an unparsed basis never becomes a
    // row with a guessed basis.
    let Some(basis) = MeasurementBasis::parse(&body.basis) else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "the basis must be one of actual, budgeted, projected, quote",
        );
    };
    if body.metric.trim().is_empty() || body.recorded_by.trim().is_empty() {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "a figure needs a metric and a recorder",
        );
    }
    let row = phoenix_storage_surrealdb::companies::CompanyFigureRow {
        id: uuid::Uuid::new_v4().to_string(),
        company_id: company.company_id.clone(),
        metric: body.metric.trim().to_string(),
        basis: basis.as_str().to_string(),
        value: body.value,
        unit: body.unit.trim().to_string(),
        recorded_by: body.recorded_by.trim().to_string(),
        recorded_at: chrono::Utc::now().to_rfc3339(),
    };
    let Some(repository) = state.company_os() else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "SurrealDB Company OS repository is not configured.",
        );
    };
    match repository.append_company_figure(&owner, &row).await {
        Ok(()) => (StatusCode::CREATED, Json(json!({ "data": row }))).into_response(),
        Err(error) => crate::api_error(StatusCode::SERVICE_UNAVAILABLE, error.to_string()),
    }
}

/// The query for the figure list.
#[derive(Debug, Deserialize)]
pub struct FigureQuery {
    /// The basis to read. Absent means every basis, which is honest only because the
    /// rows themselves carry their basis to the operator.
    #[serde(default)]
    pub basis: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Read a company's figures.
async fn list_figures(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<FigureQuery>,
    principal: Principal,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let mut company = match super::companies::load_company(&state, &owner, &slug).await {
        Ok(company) => company,
        Err(error) => return crate::api_error(error.0, error.1),
    };
    let basis = match query.basis.as_deref() {
        None => None,
        Some(raw) => match MeasurementBasis::parse(raw) {
            Some(basis) => Some(basis),
            None => {
                return crate::api_error(
                    StatusCode::BAD_REQUEST,
                    "the basis must be one of actual, budgeted, projected, quote",
                );
            }
        },
    };
    let mixed = basis.is_none();
    let Some(repository) = state.company_os() else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "SurrealDB Company OS repository is not configured.",
        );
    };
    if company.legacy_figures_imported_at.is_none() {
        let legacy = match state
            .store
            .list_figures(&company.company_id, None, 1000)
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                return crate::api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("Legacy company figures could not be migrated: {error}"),
                );
            }
        };
        for row in legacy {
            if let Err(error) = repository.append_company_figure(&owner, &row).await {
                return crate::api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!("A legacy company figure could not be migrated: {error}"),
                );
            }
        }
        company.legacy_figures_imported_at = Some(phoenix_storage_surrealdb::company_os::now_ts());
        if let Err(error) = repository.save_company_doc(&company).await {
            return crate::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("Legacy figure migration status could not be saved: {error}"),
            );
        }
    }
    let rows = match repository
        .list_company_figures(
            &owner,
            &company.company_id,
            basis.map(|basis| basis.as_str()),
            query.limit.unwrap_or(100),
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) => return crate::api_error(StatusCode::SERVICE_UNAVAILABLE, error.to_string()),
    };
    let every_row_is_actual = !mixed || rows.iter().all(|row| row.basis == "actual");
    Json(json!({
        "data": {
            "figures": rows,
            "read_every_basis": mixed,
            "uniform_actual": every_row_is_actual,
        }
    }))
    .into_response()
}
