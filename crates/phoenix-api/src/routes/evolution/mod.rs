//! Continuous learning, self-evolution, and skills routes.

pub mod adaptive;
pub mod evolution;
pub mod evolution_adaptive;
pub mod harness;
pub mod learning;
pub mod recipes;
pub mod skills;

use axum::Router;
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(evolution::router())
        .merge(evolution_adaptive::router())
        .merge(learning::router())
        .merge(skills::router())
        .merge(recipes::router())
        .merge(harness::router())
        .merge(adaptive::router())
}
