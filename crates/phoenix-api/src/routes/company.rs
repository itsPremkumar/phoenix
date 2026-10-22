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
use phoenix_storage::companies::MeasurementBasis;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The company routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/companies",
            get(list_companies).post(create_company),
        )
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
) -> Response {
    match state.store.list_companies(query.limit.unwrap_or(50)).await {
        Ok(companies) => Json(json!({ "data": companies })).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The body of a company creation.
#[derive(Debug, Deserialize)]
pub struct CreateCompany {
    /// The company's name.
    pub name: String,
    /// The charter it operates under.
    #[serde(default)]
    pub charter: String,
}

/// Create a company.
async fn create_company(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<CreateCompany>,
) -> Response {
    match state.store.create_company(&body.name, &body.charter, None).await {
        Ok(company) => (StatusCode::CREATED, Json(json!({ "data": company }))).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

/// The company with a slug.
async fn get_company(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
) -> Response {
    match state.store.company_by_slug(&slug).await {
        Ok(Some(company)) => Json(json!({ "data": company })).into_response(),
        Ok(None) => crate::api_error(StatusCode::NOT_FOUND, "no such company"),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The roster of a company.
async fn list_employees(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
) -> Response {
    let Some(company) = resolve(&state, &slug).await else {
        return crate::api_error(StatusCode::NOT_FOUND, "no such company");
    };
    match state.store.list_employees(&company.id).await {
        Ok(rows) => Json(json!({ "data": rows })).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The body of a hire.
#[derive(Debug, Deserialize)]
pub struct HireRequest {
    /// The bot profile being hired. It has to exist.
    pub bot_id: String,
    /// The employee's role in the company.
    #[serde(default = "default_role")]
    pub role: String,
    /// The department, when the company names one.
    #[serde(default)]
    pub department_id: Option<String>,
}

/// The default role of a hire.
fn default_role() -> String {
    "worker".into()
}

/// Hire a bot profile onto the roster.
async fn hire(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
    Json(body): Json<HireRequest>,
) -> Response {
    let Some(company) = resolve(&state, &slug).await else {
        return crate::api_error(StatusCode::NOT_FOUND, "no such company");
    };
    match state
        .store
        .hire_employee(
            &company.id,
            &body.bot_id,
            body.department_id.as_deref(),
            &body.role,
        )
        .await
    {
        Ok(row) => (StatusCode::CREATED, Json(json!({ "data": row }))).into_response(),
        Err(error) if error.to_string().contains("not found") => {
            crate::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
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
    Json(body): Json<FigureRequest>,
) -> Response {
    let Some(company) = resolve(&state, &slug).await else {
        return crate::api_error(StatusCode::NOT_FOUND, "no such company");
    };
    // The basis is parsed here and refused here: an unparsed basis never becomes a
    // row with a guessed basis.
    let Some(basis) = MeasurementBasis::parse(&body.basis) else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "the basis must be one of actual, budgeted, projected, quote",
        );
    };
    match state
        .store
        .record_figure(
            &company.id,
            &body.metric,
            basis,
            body.value,
            &body.unit,
            &body.recorded_by,
        )
        .await
    {
        Ok(row) => (StatusCode::CREATED, Json(json!({ "data": row }))).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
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
) -> Response {
    let Some(company) = resolve(&state, &slug).await else {
        return crate::api_error(StatusCode::NOT_FOUND, "no such company");
    };
    let basis = match query.basis.as_deref() {
        None => None,
        Some(raw) => match MeasurementBasis::parse(raw) {
            Some(basis) => Some(basis),
            None => {
                return crate::api_error(
                    StatusCode::BAD_REQUEST,
                    "the basis must be one of actual, budgeted, projected, quote",
                )
            }
        },
    };
    let mixed = basis.is_none();
    match state
        .store
        .list_figures(&company.id, basis, query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => {
            let every_row_is_actual = !mixed
                || rows
                    .iter()
                    .all(|row| row.basis == "actual");
            Json(json!({
                "data": {
                    "figures": rows,
                    // When every basis was read, the answer says so, and says whether
                    // what came back is still a single basis. A mixed read that a
                    // caller then sums is the classic basis-confusion error.
                    "read_every_basis": mixed,
                    "uniform_actual": every_row_is_actual,
                }
            }))
            .into_response()
        }
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The company with a slug, or none.
async fn resolve(
    state: &AppState,
    slug: &str,
) -> Option<phoenix_storage::companies::CompanyRow> {
    state.store.company_by_slug(slug).await.ok().flatten()
}
