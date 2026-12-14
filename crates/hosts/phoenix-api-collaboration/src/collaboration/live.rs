use std::convert::Infallible;
use std::sync::OnceLock;

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use phoenix_api_kernel::{
    api_error_json as api_error, AppState, AuthorizedGroupRoom, Principal,
};
use phoenix_storage_surrealdb::GroupRow;
use serde_json::{json, Value};
use tokio::sync::broadcast;

fn hub() -> &'static broadcast::Sender<Value> {
    static HUB: OnceLock<broadcast::Sender<Value>> = OnceLock::new();
    HUB.get_or_init(|| broadcast::channel(512).0)
}

fn publish(event: Value) {
    if let Err(error) = hub().send(event) {
        // No subscriber is not a failure; the live event is simply dropped.
        tracing::trace!(%error, "no room stream subscriber for the event");
    }
}

/// Publish an event for one group room.
///
/// The payload carries the immutable room id and the owner as well as the
/// display name. Names are not unique across owners, so subscribers route on
/// the id only.
pub fn publish_group_event(group: &GroupRow, kind: &str, actor: &str, data: Value) {
    publish(json!({
        "room": group.name,
        "room_id": group.id,
        "owner": group.owner_id,
        "type": kind,
        "actor": actor,
        "at": chrono::Utc::now().to_rfc3339(),
        "data": data,
    }));
}

/// Publish an event for a hub target that is not a group room (for example a
/// bot).
///
/// It deliberately carries no room id, so no group stream ever shows it: a
/// display name alone is not a tenant boundary.
pub fn publish_named_event(target: &str, kind: &str, actor: &str, data: Value) {
    publish(json!({
        "room": target,
        "room_id": Value::Null,
        "owner": Value::Null,
        "type": kind,
        "actor": actor,
        "at": chrono::Utc::now().to_rfc3339(),
        "data": data,
    }));
}

pub async fn room_stream(
    State(state): State<AppState>,
    principal: Principal,
    authorized: Option<Extension<AuthorizedGroupRoom>>,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match state
        .groups()
        .get_group_by_name_for_owner(&name, &owner)
        .await
    {
        Ok(Some(group)) => group,
        // The middleware keeps pre-owner-scoping rooms readable and hands the
        // authorized row down; without it the stream would 404 a room the
        // rest of the API still serves.
        Ok(None) => match authorized.map(|Extension(group)| group.0) {
            Some(group) => group,
            None => return api_error(StatusCode::NOT_FOUND, "group not found"),
        },
        Err(error) => {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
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
