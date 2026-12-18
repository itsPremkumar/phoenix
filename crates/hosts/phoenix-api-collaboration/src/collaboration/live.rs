use std::convert::Infallible;

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use phoenix_api_kernel::{
    api_error_json as api_error, AppState, AuthorizedGroupRoom, Principal,
};
use serde_json::Value;
use tokio::sync::broadcast;

/// Room events are published by the group-chat plugin, which owns every room
/// writer (HTTP routes, the `group_chat` tool, project-room ingress).
pub use phoenix_tools::group_chat::live_events::{publish_group_event, publish_named_event};

/// The one room-event hub of this process, owned by the group-chat plugin.
fn hub() -> &'static broadcast::Sender<Value> {
    phoenix_tools::group_chat::live_events::hub()
}

pub async fn room_stream(
    State(state): State<AppState>,
    principal: Principal,
    authorized: Option<Extension<AuthorizedGroupRoom>>,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match super::room_lookup::find_group(&state, &name, &owner).await {
        Ok(Some(group)) => group,
        // The middleware keeps pre-owner-scoping rooms readable and hands the
        // authorized row down; without it the stream would 404 a room the
        // rest of the API still serves.
        Ok(None) => match authorized.map(|Extension(group)| group.0) {
            Some(group) => group,
            None => return api_error(StatusCode::NOT_FOUND, "group not found"),
        },
        Err(error) => {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
        }
    };
    let room_id = group.id;
    let rx = hub().subscribe();
    let stream = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(move |result| {
        let room_id = room_id.clone();
        async move {
            match result {
                Ok(event) => {
                    if event.get("room_id").and_then(Value::as_str) != Some(room_id.as_str()) {
                        return None;
                    }
                    let data = event.to_string();
                    Some(Ok::<_, Infallible>(
                        Event::default().event("room_event").data(data),
                    ))
                }
                Err(tokio_stream::wrappers::errors::BroadcastStreamRecvError::Lagged(_)) => Some(
                    Ok::<_, Infallible>(Event::default().event("resync").data("lagged")),
                ),
            }
        }
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn room(id: &str) -> phoenix_storage_surrealdb::GroupRow {
        phoenix_storage_surrealdb::GroupRow {
            id: id.into(),
            name: format!("room-{id}"),
            parent_id: None,
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: Some("owner-1".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    /// The room stream subscribes to the same hub the group-chat plugin
    /// publishes on. A private hub here would silently starve the stream of
    /// every bot reply written outside the HTTP routes.
    #[test]
    fn the_stream_and_the_plugin_share_one_hub() {
        let mut rx = hub().subscribe();
        let target = "grp_shared_hub";
        publish_group_event(&room(target), "message", "coder", json!({ "id": "m1" }));
        // Other tests publish on the same process hub; scan for this event.
        loop {
            match rx.try_recv() {
                Ok(event) if event["room_id"] == target => {
                    assert_eq!(event["type"], "message");
                    assert_eq!(event["data"]["id"], "m1");
                    return;
                }
                Ok(_) => continue,
                Err(error) => panic!("the room stream did not receive the plugin event: {error}"),
            }
        }
    }
}
