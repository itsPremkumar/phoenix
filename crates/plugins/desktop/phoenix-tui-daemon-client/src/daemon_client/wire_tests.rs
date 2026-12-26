//! Every frame the daemon contract defines must be routed somewhere.
//!
//! These tests are platform independent (unlike `tests.rs`, which needs a unix
//! socket) because they only exercise the pure frame-to-event mapping.

use phoenix_agent_types::daemon::DaemonOutbound;
use serde_json::{json, Value};

use super::{client_event_from_value, DaemonClientEvent};

fn message() -> Value {
    json!({
        "role": "user",
        "content": "hi",
        "timestamp": 1,
    })
}

/// One wire sample per `DaemonOutbound` variant, in contract order.
fn contract_samples() -> Vec<Value> {
    vec![
        json!({"type": "response", "id": "r1", "command": "attach", "success": true}),
        json!({"type": "session_list_progress", "command": "list", "loaded": 2, "total": 5}),
        json!({
            "type": "session_list_item",
            "command": "list",
            "session": {
                "path": "/sessions/s1.jsonl",
                "id": "s1",
                "cwd": "/work",
                "created": "2026-01-01T00:00:00Z",
                "modified": "2026-01-02T00:00:00Z",
                "messageCount": 3,
                "firstMessage": "hi",
            },
        }),
        json!({
            "type": "daemon_hello",
            "socketPath": "/run/phoenix.sock",
            "protocol": {"name": "phoenix-agent.daemon", "version": 7},
            "clientId": "c1",
            "serverCapabilities": [],
        }),
        json!({"type": "daemon_closing", "reason": "shutdown"}),
        json!({"type": "heartbeats_changed"}),
        json!({"type": "model_catalog_changed"}),
        json!({"type": "roster_update", "changed": [], "removed": [], "resync": true}),
        json!({
            "type": "session_event",
            "activeSessionId": "s1",
            "event": {"type": "turn_start"},
            "meta": {
                "id": "s1:4",
                "protocol": {"name": "phoenix-agent.daemon", "version": 7},
                "emittedAt": "2026-01-01T00:00:00Z",
                "sequence": 4,
            },
        }),
        json!({
            "type": "side_question_event",
            "activeSessionId": "s1",
            "event": {"type": "delta"},
        }),
        json!({
            "type": "session_replaced",
            "activeSessionId": "s1",
            "state": {"sessionId": "sess-1"},
            "messages": [message()],
        }),
        json!({
            "type": "session_resynced",
            "activeSessionId": "s1",
            "snapshot": {
                "activeSessionId": "s1",
                "summary": {},
                "state": {"sessionId": "sess-1"},
                "messages": [message()],
                "lastEventSequence": 5,
            },
        }),
        json!({
            "type": "session_attached",
            "activeSessionId": "s1",
            "state": {"sessionId": "sess-1"},
            "messages": [message()],
            "replay": {"status": "complete", "toSequence": 5},
            "lastEventSequence": 5,
        }),
        json!({
            "type": "session_snapshot_begin",
            "activeSessionId": "s1",
            "snapshotId": "snap-1",
            "summary": {},
            "state": {"sessionId": "sess-1"},
            "lastEventSequence": 5,
            "messageCount": 1,
            "targetChunkBytes": 4096,
            "purpose": "resync",
        }),
        json!({
            "type": "session_snapshot_chunk",
            "activeSessionId": "s1",
            "snapshotId": "snap-1",
            "index": 0,
            "messages": [message()],
        }),
        json!({
            "type": "session_snapshot_end",
            "activeSessionId": "s1",
            "snapshotId": "snap-1",
            "chunkCount": 1,
            "lastEventSequence": 5,
            "lastEventCursor": {"generation": "g", "sequence": 5},
        }),
        json!({
            "type": "session_snapshot_failed",
            "activeSessionId": "s1",
            "snapshotId": "snap-1",
            "error": "the snapshot could not be produced",
        }),
        json!({"type": "session_detached", "activeSessionId": "s1"}),
        json!({
            "type": "session_binding",
            "previousActiveSessionId": "a",
            "activeSessionId": "b",
        }),
        json!({"type": "session_closed", "activeSessionId": "s1", "reason": "shutdown"}),
    ]
}

/// The wire tag of each contract frame. Written as an exhaustive match on
/// purpose: a frame added to the contract must break this test's build so the
/// client is updated instead of silently dropping it.
fn contract_frame_type(frame: &DaemonOutbound) -> &'static str {
    match frame {
        DaemonOutbound::Response { .. } => "response",
        DaemonOutbound::SessionListProgress { .. } => "session_list_progress",
        DaemonOutbound::SessionListItem { .. } => "session_list_item",
        DaemonOutbound::DaemonHello { .. } => "daemon_hello",
        DaemonOutbound::DaemonClosing { .. } => "daemon_closing",
        DaemonOutbound::HeartbeatsChanged { .. } => "heartbeats_changed",
        DaemonOutbound::ModelCatalogChanged { .. } => "model_catalog_changed",
        DaemonOutbound::RosterUpdate { .. } => "roster_update",
        DaemonOutbound::SessionEvent { .. } => "session_event",
        DaemonOutbound::SideQuestionEvent { .. } => "side_question_event",
        DaemonOutbound::SessionReplaced { .. } => "session_replaced",
        DaemonOutbound::SessionResynced { .. } => "session_resynced",
        DaemonOutbound::SessionAttached { .. } => "session_attached",
        DaemonOutbound::SessionSnapshotBegin { .. } => "session_snapshot_begin",
        DaemonOutbound::SessionSnapshotChunk { .. } => "session_snapshot_chunk",
        DaemonOutbound::SessionSnapshotEnd { .. } => "session_snapshot_end",
        DaemonOutbound::SessionSnapshotFailed { .. } => "session_snapshot_failed",
        DaemonOutbound::SessionDetached { .. } => "session_detached",
        DaemonOutbound::SessionBinding { .. } => "session_binding",
        DaemonOutbound::SessionClosed { .. } => "session_closed",
    }
}

#[test]
fn every_contract_outbound_frame_is_routed() {
    for sample in contract_samples() {
        // The sample must be a frame the contract actually defines...
        let outbound: DaemonOutbound = serde_json::from_value(sample.clone())
            .unwrap_or_else(|error| panic!("not a contract frame ({error}): {sample}"));
        let frame_type = sample
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        assert_eq!(
            frame_type,
            contract_frame_type(&outbound),
            "the sample must exercise the variant it names: {sample}"
        );
        // ...and the client must never silently discard it.
        let routed = client_event_from_value(&sample);
        match outbound {
            // The connection reader resolves responses and consumes the
            // handshake before the event mapper sees them.
            DaemonOutbound::Response { .. } | DaemonOutbound::DaemonHello { .. } => {
                assert!(
                    routed.is_none(),
                    "{frame_type} is handled by the connection reader"
                );
            }
            _ => assert!(routed.is_some(), "{frame_type} was silently discarded"),
        }
    }
}

#[test]
fn an_unknown_frame_type_is_not_invented_as_an_event() {
    assert!(client_event_from_value(&json!({"type": "some_future_frame"})).is_none());
    assert!(client_event_from_value(&json!({})).is_none());
}

#[test]
fn snapshot_frames_carry_their_identifiers() {
    match client_event_from_value(&json!({
        "type": "session_snapshot_begin",
        "activeSessionId": "s1",
        "snapshotId": "snap-1",
        "messageCount": 3,
        "purpose": "resync",
        "state": {},
    })) {
        Some(DaemonClientEvent::SnapshotBegin {
            active_session_id,
            snapshot_id,
            message_count,
            purpose,
            ..
        }) => {
            assert_eq!(active_session_id, "s1");
            assert_eq!(snapshot_id, "snap-1");
            assert_eq!(message_count, 3);
            assert_eq!(purpose.as_deref(), Some("resync"));
        }
        other => panic!("the begin frame must parse: {other:?}"),
    }
    match client_event_from_value(&json!({
        "type": "session_snapshot_chunk",
        "activeSessionId": "s1",
        "snapshotId": "snap-1",
        "index": 2,
        "messages": [message()],
    })) {
        Some(DaemonClientEvent::SnapshotChunk {
            index, messages, ..
        }) => {
            assert_eq!(index, 2);
            assert_eq!(messages.len(), 1);
        }
        other => panic!("the chunk frame must parse: {other:?}"),
    }
    match client_event_from_value(&json!({
        "type": "session_snapshot_end",
        "activeSessionId": "s1",
        "snapshotId": "snap-1",
        "chunkCount": 3,
        "lastEventSequence": 9,
        "lastEventCursor": {"generation": "g", "sequence": 9},
    })) {
        Some(DaemonClientEvent::SnapshotEnd {
            chunk_count,
            last_event_sequence,
            last_event_cursor,
            ..
        }) => {
            assert_eq!(chunk_count, 3);
            assert_eq!(last_event_sequence, 9);
            assert!(last_event_cursor.is_some());
        }
        other => panic!("the end frame must parse: {other:?}"),
    }
    match client_event_from_value(&json!({
        "type": "session_snapshot_failed",
        "activeSessionId": "s1",
        "snapshotId": "snap-1",
        "error": "boom",
    })) {
        Some(DaemonClientEvent::SnapshotFailed { error, .. }) => assert_eq!(error, "boom"),
        other => panic!("the failed frame must parse: {other:?}"),
    }
}

#[test]
fn attachment_frames_keep_the_payload_for_the_session_ui() {
    for frame_type in ["session_attached", "session_replaced", "session_resynced"] {
        let frame = json!({
            "type": frame_type,
            "activeSessionId": "s1",
            "state": {"sessionId": "sess-1"},
            "messages": [message()],
        });
        let event = client_event_from_value(&frame).expect("the frame is routed");
        let data = match event {
            DaemonClientEvent::SessionAttached {
                active_session_id,
                data,
            }
            | DaemonClientEvent::SessionReplaced {
                active_session_id,
                data,
            }
            | DaemonClientEvent::SessionResynced {
                active_session_id,
                data,
            } => {
                assert_eq!(active_session_id, "s1");
                data
            }
            other => panic!("{frame_type} parsed as {other:?}"),
        };
        assert_eq!(data["type"], json!(frame_type));
    }
}
