//! HTTP API handlers for Company OS plugin.

use std::sync::Arc;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;

use crate::services::{CompanyService, CreateCompanyParams};

#[derive(Clone)]
pub struct CompanyApiState {
    pub service: Arc<CompanyService>,
}

#[derive(Debug, Deserialize)]
pub struct CreateCompanyRequest {
    pub name: String,
    pub prompt: String,
    pub archetype: Option<String>,
    pub autonomy_tier: Option<String>,
    pub budget_daily_usd: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct HireEmployeeRequest {
    pub bot_name: String,
    pub role_id: String,
    pub department_id: String,
}

pub async fn default_archetypes() -> Response {
    let archetypes = crate::domain::archetype_catalogue();
    Json(json!({
        "archetypes": archetypes,
        "count": archetypes.len()
    }))
    .into_response()
}

pub async fn default_companies() -> Response {
    Json(json!({
        "companies": [
            {
                "company_id": "co-phoenix-labs",
                "name": "Phoenix Autonomous Systems",
                "slug": "phoenix-autonomous-systems",
                "archetype": "software_agency",
                "description": "Autonomous multi-agent enterprise software engineering organization.",
                "state": "active",
                "charter": crate::domain::Charter::default(),
                "created_at": chrono::Utc::now(),
                "updated_at": chrono::Utc::now()
            }
        ],
        "data": [],
        "count": 1
    }))
    .into_response()
}

pub async fn get_plugin_info() -> Response {
    Json(json!({
        "plugin": "phoenix.company.core",
        "version": "0.1.0",
        "status": "active",
        "capabilities": [
            "company.os",
            "company.archetypes",
            "company.hierarchy",
            "company.workforce",
            "company.apex",
            "company.releases"
        ]
    }))
    .into_response()
}

pub async fn list_archetypes(State(state): State<CompanyApiState>) -> Response {
    let archetypes = state.service.list_archetypes();
    Json(json!({
        "archetypes": archetypes,
        "count": archetypes.len()
    }))
    .into_response()
}

pub async fn list_companies(State(state): State<CompanyApiState>) -> Response {
    match state.service.list_companies().await {
        Ok(companies) => Json(json!({
            "companies": companies,
            "data": companies,
            "count": companies.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn create_company(
    State(state): State<CompanyApiState>,
    Json(body): Json<CreateCompanyRequest>,
) -> Response {
    let params = CreateCompanyParams {
        name: body.name,
        prompt: body.prompt,
        archetype: body.archetype,
        autonomy_tier: body.autonomy_tier,
        budget_daily_usd: body.budget_daily_usd,
    };
    match state.service.create_company(params).await {
        Ok(company) => (StatusCode::CREATED, Json(company)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn get_company(
    State(state): State<CompanyApiState>,
    Path(id_or_slug): Path<String>,
) -> Response {
    match state.service.get_company(&id_or_slug).await {
        Ok(company) => Json(company).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Company '{id_or_slug}' not found")})),
        )
            .into_response(),
    }
}

pub async fn delete_company(
    State(state): State<CompanyApiState>,
    Path(id_or_slug): Path<String>,
) -> Response {
    match state.service.delete_company(&id_or_slug).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Company '{id_or_slug}' not found")})),
        )
            .into_response(),
    }
}

pub async fn list_employees(
    State(state): State<CompanyApiState>,
    Path(company_id): Path<String>,
) -> Response {
    match state.service.list_employees(&company_id).await {
        Ok(employees) => Json(json!({
            "employees": employees,
            "count": employees.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn hire_employee(
    State(state): State<CompanyApiState>,
    Path(company_id): Path<String>,
    Json(body): Json<HireEmployeeRequest>,
) -> Response {
    match state
        .service
        .hire_employee(
            &company_id,
            &body.bot_name,
            &body.role_id,
            &body.department_id,
        )
        .await
    {
        Ok(employment) => (StatusCode::CREATED, Json(employment)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_directives(
    State(state): State<CompanyApiState>,
    Path(company_id): Path<String>,
) -> Response {
    match state.service.list_directives(&company_id).await {
        Ok(directives) => Json(json!({
            "directives": directives,
            "count": directives.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_releases(
    State(state): State<CompanyApiState>,
    Path(company_id): Path<String>,
) -> Response {
    match state.service.list_releases(&company_id).await {
        Ok(releases) => Json(json!({
            "releases": releases,
            "count": releases.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}
