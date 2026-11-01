//! Enterprise Company OS and Workforce routes.

pub mod apex;
pub mod companies;
pub mod company;
pub mod company_blueprints;
pub mod enterprise_pipeline;
pub mod enterprise_releases;
pub mod war_rooms;
pub mod workforce;
pub mod workforce_restart_recovery;

use axum::Router;
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(apex::router())
        .merge(company::router())
        .merge(companies::router())
        .merge(enterprise_pipeline::router())
        .merge(enterprise_releases::router())
        .merge(war_rooms::router())
        .merge(workforce::router())
        .merge(workforce_restart_recovery::router())
}
