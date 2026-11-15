//! Core runtime primitives and session routes.

pub mod auth;
pub mod models;
pub mod policy;
pub mod self_status;
pub mod sessions;
pub mod threads;
pub mod unification;
pub mod usage;

use crate::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(auth::router())
        .merge(threads::router())
        .merge(unification::router())
        .merge(sessions::router())
        .merge(policy::router())
        .merge(usage::router())
        .merge(self_status::router())
}
