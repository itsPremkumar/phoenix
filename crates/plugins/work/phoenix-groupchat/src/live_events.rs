//! Process-global live-event hub for group rooms.
//!
//! The room SSE stream (`/api/groups/{name}/stream`) and every writer of room
//! content meet here. The hub lives in the group-chat plugin because the room
//! feature is a plugin capability: the host mounts the stream and the HTTP
//! routes, but the events themselves are published by whoever writes the room.
//!
//! Keeping one hub for every writer is what makes a bot reply posted by the
//! `group_chat` tool, a project-room ingress entry, or an HTTP route all reach
//! an open stream instead of waiting for the next poll.

use std::sync::OnceLock;

use phoenix_storage_surrealdb::{GroupMessageRow, GroupRow};
use serde_json::{json, Value};
use tokio::sync::broadcast;

/// Events a subscriber may fall behind before it receives a lag notice.
///
/// A lagged subscriber must re-read the room; the stream reports it as a
/// `resync` frame rather than silently dropping events.
const HUB_CAPACITY: usize = 512;

/// The one room-event hub of this process.
pub fn hub() -> &'static broadcast::Sender<Value> {
    static HUB: OnceLock<broadcast::Sender<Value>> = OnceLock::new();
    HUB.get_or_init(|| broadcast::channel(HUB_CAPACITY).0)
}

fn publish(event: Value) {
    if let Err(error) = hub().send(event) {
        // No subscriber is not a failure; the live event is simply dropped.
        tracing::trace!(%error, "no room stream subscriber for the event");
    }
}

/// The payload of a room event.
///
/// It carries the immutable room id and the owner as well as the display name.
/// Names are not unique across owners, so subscribers route on the id only.
pub fn group_event_payload(group: &GroupRow, kind: &str, actor: &str, data: Value) -> Value {
    json!({
        "room": group.name,
        "room_id": group.id,
        "owner": group.owner_id,
        "type": kind,
        "actor": actor,
        "at": chrono::Utc::now().to_rfc3339(),
        "data": data,
    })
}

/// Publish an event for one group room.
pub fn publish_group_event(group: &GroupRow, kind: &str, actor: &str, data: Value) {
    publish(group_event_payload(group, kind, actor, data));
}

/// Publish a newly stored message to its room stream.
pub fn publish_group_message(group: &GroupRow, message: &GroupMessageRow) {
    publish_group_event(
        group,
        "message",
        &message.from_bot,
        json!({
            "id": message.id,
            "content": message.content,
            "kind": message.kind,
            "reply_to": message.reply_to,
        }),
    );
}

/// The payload of an event for a hub target that is not a group room.
///
/// It deliberately carries no room id, so no group stream ever shows it: a
/// display name alone is not a tenant boundary.
pub fn named_event_payload(target: &str, kind: &str, actor: &str, data: Value) -> Value {
    json!({
        "room": target,
        "room_id": Value::Null,
        "owner": Value::Null,
        "type": kind,
        "actor": actor,
        "at": chrono::Utc::now().to_rfc3339(),
        "data": data,
    })
}

/// Publish an event for a hub target that is not a group room (for example a
/// bot).
pub fn publish_named_event(target: &str, kind: &str, actor: &str, data: Value) {
    publish(named_event_payload(target, kind, actor, data));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str) -> GroupRow {
        GroupRow {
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

    fn message(room_id: &str, id: &str) -> GroupMessageRow {
        GroupMessageRow {
            id: id.into(),
            group_id: room_id.into(),
            from_bot: "coder".into(),
            to_bot: None,
            kind: "note".into(),
            content: "hello".into(),
            payload: "{}".into(),
            correlation_id: None,
            reply_to: None,
            status: "unread".into(),
            pinned: false,
            read_at: None,
            acked_at: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn a_room_event_carries_its_room_and_content() {
        let payload = group_event_payload(
            &room("grp_test"),
            "message",
            "coder",
            json!({ "id": "gmsg_test" }),
        );
        assert_eq!(payload["room"], "room-grp_test");
        assert_eq!(payload["room_id"], "grp_test");
        assert_eq!(payload["owner"], "owner-1");
        assert_eq!(payload["type"], "message");
        assert_eq!(payload["actor"], "coder");
        assert_eq!(payload["data"]["id"], "gmsg_test");
    }

    #[test]
    fn a_named_event_never_claims_a_room() {
        let payload = named_event_payload("bot-7", "routine", "system", json!({ "due": true }));
        assert!(payload["room_id"].is_null());
        assert!(payload["owner"].is_null());
        assert_eq!(payload["room"], "bot-7");
    }

    #[test]
    fn a_published_message_reaches_a_subscriber() {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let mut rx = hub().subscribe();
        let target = format!(
            "grp_delivery_{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        publish_group_message(&room(&target), &message(&target, "gmsg_test"));
        // Other tests publish on the same process hub; scan for this event.
        loop {
            match rx.try_recv() {
                Ok(event) if event["room_id"] == target.as_str() => {
                    assert_eq!(event["type"], "message");
                    assert_eq!(event["data"]["id"], "gmsg_test");
                    assert_eq!(event["data"]["content"], "hello");
                    return;
                }
                Ok(_) => continue,
                Err(error) => panic!("the published event was not delivered: {error}"),
            }
        }
    }
}
