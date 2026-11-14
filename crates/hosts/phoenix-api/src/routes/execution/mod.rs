//! Workflows, execution, repos, and control plane routes.

pub mod checkpoints;
pub mod control_plane;
pub mod engines;
pub mod hashline;
pub mod lifecycle;
pub mod mods;
pub mod operations;
pub mod operator;
pub mod project_instructions;
pub mod projects;
pub mod repo_map;
pub mod repo_twin;
pub mod workflows;
pub mod workspace_fs;
pub mod world;

use crate::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(workflows::router())
        .merge(control_plane::router())
        .merge(checkpoints::router())
        .merge(projects::router())
        .merge(project_instructions::router())
        .merge(repo_map::router())
        .merge(workspace_fs::router())
        .merge(repo_twin::router())
        .merge(hashline::router())
        .merge(engines::router())
        .merge(lifecycle::router())
        .merge(mods::router())
        .merge(operations::router())
        .merge(operator::router())
}
