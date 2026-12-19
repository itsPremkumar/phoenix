use axum::{
    routing::{get, post},
    Router,
};
use std::sync::Arc;

use super::handlers::{
    acquire_lock, archive_project, assign_home_project, clear_home_project, create_decision,
    create_project, delete_project, get_home_project, get_plugin_info, get_project, heartbeat,
    join_project, leave_project, list_decisions, list_events, list_locks, list_members,
    list_projects, patch_project, release_lock, restore_project, ProjectsApiState,
};
use crate::services::ProjectService;

pub fn create_projects_router(service: Arc<ProjectService>) -> Router {
    let state = ProjectsApiState { service };

    Router::new()
        .route("/", get(get_plugin_info))
        .route("/projects", get(list_projects).post(create_project))
        .route(
            "/projects/{project_id}",
            get(get_project).patch(patch_project).delete(delete_project),
        )
        .route("/projects/{project_id}/archive", post(archive_project))
        .route("/projects/{project_id}/restore", post(restore_project))
        .route("/projects/{project_id}/join", post(join_project))
        .route("/projects/{project_id}/leave", post(leave_project))
        .route("/projects/{project_id}/heartbeat", post(heartbeat))
        .route("/projects/{project_id}/presence", get(list_members))
        .route("/projects/{project_id}/members", get(list_members))
        .route(
            "/projects/{project_id}/decisions",
            get(list_decisions).post(create_decision),
        )
        .route("/projects/{project_id}/events", get(list_events))
        .route(
            "/projects/{project_id}/locks",
            get(list_locks).post(acquire_lock),
        )
        .route("/projects/{project_id}/locks/{lock_id}", post(release_lock))
        .route(
            "/bots/{bot_id}/home-project",
            get(get_home_project)
                .put(assign_home_project)
                .delete(clear_home_project),
        )
        .with_state(state)
}
