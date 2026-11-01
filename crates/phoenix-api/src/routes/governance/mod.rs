//! Safety governance, audit, and resilience routes.

pub mod audit;
pub mod batches;
pub mod contracts;
pub mod effects;
pub mod estop;
pub mod evidence;
pub mod goal_integrity;
pub mod invariants;
pub mod inventory;
pub mod quality;
pub mod repair;

use axum::Router;
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(audit::router())
        .merge(effects::router())
        .merge(estop::router())
        .merge(invariants::router())
        .merge(repair::router())
        .merge(quality::router())
        .merge(goal_integrity::router())
        .merge(contracts::router())
        .merge(evidence::router())
        .merge(inventory::router())
        .merge(batches::router())
}
