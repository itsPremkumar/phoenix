//! The rooms' live event hub.
//!
//! A room's history is durable (the `agent_message` + `phoenix_group` tables);
//! this hub is delivery only: a process-wide broadcast channel that the room
//! SSE stream subscribes to, so an open board— er, room — sees messages,
//! reactions, membership, typing, and poll changes the moment they happen.
//! Events published here are never the record; a subscriber that falls behind
//! gets a `resync` hint and refetches.

use std::convert::Infallible;
use std::sync::OnceLock;

use axum::extract::Path;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::broadcast;

fn hub() -> &'static broadcast::Sender<Value> {
    static HUB: OnceLock<broadcast::Sender<Value>> = OnceLock::new();
    HUB.get_or_init(|| broadcast::channel(512).0)
}

/// Publish one live room event. A room with nobody watching sends into a
/// channel with no receivers, which is not an error.
pub fn publish_room_event(room: &str, kind: &str, actor: &str, data: Value) {
    let event = json!({
        "room": room,
        "type": kind,
        "actor": actor,
        "at": chrono::Utc::now().to_rfc3339(),
        "data": data,
    });
    let _ = hub().send(event);
}

/// The SSE stream for one room. Same-origin: cookie auth rides the request,
/// and the events are the same shape the REST reads return.
pub async fn room_stream(
    Path(name): Path<String>,
) -> axum::response::Response {
    let rx = hub().subscribe();
    let room = name;
    // `futures_util`'s `filter_map` takes an async closure; the room filter and
    // the lag hint both decide whether a frame is emitted.
    let stream = tokio_stream::wrappers::BroadcastStream::new(rx)
        .filter_map(move |result| {
            // The room name is cloned into the frame's own future: the closure
            // runs once per event, so it may not move the name out.
            let room = room.clone();
            async move {
                match result {
                    Ok(event) => {
                        if event.get("room").and_then(Value::as_str) != Some(room.as_str()) {
                            return None;
                        }
                        let data = event.to_string();
                        Some(Ok::<_, Infallible>(
                            Event::default().event("room_event").data(data),
                        ))
                    }
                    Err(tokio_stream::wrappers::errors::BroadcastStreamRecvError::Lagged(_)) => {
                        // The subscriber fell behind: tell the client to refetch.
                        Some(Ok::<_, Infallible>(
                            Event::default().event("resync").data("lagged"),
                        ))
                    }
                }
            }
        });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}
