//! Cognitive planning, memory, and state routes.

pub mod agent_memory;
pub mod autopilot;
pub mod brain;
pub mod context_windows;
pub mod experience;
pub mod graph;
pub mod letta;
pub mod memory;
pub mod plan_mode;
pub mod proactive;

use axum::Router;
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(plan_mode::router())
        .merge(memory::router())
        .merge(letta::router())
        .merge(context_windows::router())
        .merge(brain::router())
        .merge(graph::router())
        .merge(proactive::router())
        .merge(autopilot::router())
}
