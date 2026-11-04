//! Router builder for Company OS plugin API.

use std::sync::Arc;
use axum::{
    routing::get,
    Router,
};

use super::handlers::{
    create_company, delete_company, get_company, get_plugin_info, hire_employee,
    list_archetypes, list_companies, list_directives, list_employees, list_releases,
    CompanyApiState,
};
use crate::services::CompanyService;

/// Standalone router for `phoenix.company.core` without runtime state.
pub fn create_router() -> Router {
    Router::new()
        .route("/", get(super::handlers::get_plugin_info))
        .route("/health", get(super::handlers::get_plugin_info))
        .route("/archetypes", get(super::handlers::default_archetypes))
        .route("/companies", get(super::handlers::default_companies))
}

/// Builds the axum router for `phoenix.company.core`.
pub fn create_company_router(service: Arc<CompanyService>) -> Router {
    let state = CompanyApiState { service };

    Router::new()
        .route("/", get(get_plugin_info))
        .route("/archetypes", get(list_archetypes))
        .route("/companies", get(list_companies).post(create_company))
        .route(
            "/companies/{id_or_slug}",
            get(get_company).delete(delete_company),
        )
        .route(
            "/companies/{company_id}/employees",
            get(list_employees).post(hire_employee),
        )
        .route("/companies/{company_id}/directives", get(list_directives))
        .route("/companies/{company_id}/releases", get(list_releases))
        .with_state(state)
}
