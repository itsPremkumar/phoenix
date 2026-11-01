//! Core runtime primitives and session routes.

pub mod auth;
pub mod models;
pub mod policy;
pub mod self_status;
pub mod sessions;
pub mod threads;
pub mod usage;

use axum::Router;
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(auth::router())
        .merge(threads::router())
        .merge(sessions::router())
        .merge(models::router())
        .merge(policy::router())
        .merge(usage::router())
        .merge(self_status::router())
}
