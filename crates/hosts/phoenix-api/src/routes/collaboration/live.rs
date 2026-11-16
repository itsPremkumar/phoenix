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

pub async fn room_stream(
    Path(name): Path<String>,
) -> axum::response::Response {
    let rx = hub().subscribe();
    let room = name;
    let stream = tokio_stream::wrappers::BroadcastStream::new(rx)
        .filter_map(move |result| {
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
