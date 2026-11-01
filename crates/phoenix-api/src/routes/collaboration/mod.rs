//! Collaboration, Swarms, Teams, and Subagent routes.

pub mod arena;
pub mod assistants;
pub mod capability_mesh;
pub mod council;
pub mod delegation;
pub mod experts;
pub mod group_coordination;
pub mod groups;
pub mod groups_nested;
pub mod peers;
pub mod subagent_batches;
pub mod supervision;
pub mod teams;

use axum::Router;
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(subagent_batches::router())
        .merge(supervision::router())
        .merge(delegation::router())
        .merge(groups::router())
        .merge(groups_nested::router())
        .merge(group_coordination::router())
        .merge(teams::router())
        .merge(council::router())
        .merge(experts::router())
        .merge(peers::router())
        .merge(assistants::router())
        .merge(arena::router())
        .merge(capability_mesh::router())
}
