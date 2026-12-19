//! Reassembly of the daemon's chunked session snapshot frames.
//!
//! The daemon streams a resynchronization as `session_snapshot_begin`,
//! one or more `session_snapshot_chunk` frames and `session_snapshot_end`.
//! A snapshot is only applied when every announced chunk arrived: a partial
//! assembly must never be presented as complete history.

use super::Value;

#[derive(Debug, Default)]
pub(crate) struct SnapshotStream {
    active_session_id: String,
    snapshot_id: String,
    snapshot: Value,
    messages: Vec<Value>,
    next_index: u64,
}

impl SnapshotStream {
    /// Start assembling from the begin frame. The frame's flattened snapshot
    /// metadata (state, summary, ...) is kept; protocol keys are stripped.
    #[must_use]
    pub(crate) fn begin(active_session_id: String, snapshot_id: String, frame: &Value) -> Self {
        let mut snapshot = frame.clone();
        if let Some(object) = snapshot.as_object_mut() {
            for key in [
                "type",
                "activeSessionId",
                "snapshotId",
                "messageCount",
                "targetChunkBytes",
                "purpose",
                "messages",
            ] {
                object.remove(key);
            }
        }
        Self {
            active_session_id,
            snapshot_id,
            snapshot,
            messages: Vec::new(),
            next_index: 0,
        }
    }

    /// Add one chunk. Chunks must arrive in order for the same snapshot.
    pub(crate) fn chunk(
        &mut self,
        active_session_id: &str,
        snapshot_id: &str,
        index: u64,
        messages: &[Value],
    ) -> Result<(), String> {
        if active_session_id != self.active_session_id || snapshot_id != self.snapshot_id {
            return Err("the snapshot chunk belongs to another snapshot".to_string());
        }
        if index != self.next_index {
            return Err(format!(
                "the snapshot skipped chunk {index} (expected {})",
                self.next_index
            ));
        }
        self.messages.extend_from_slice(messages);
        self.next_index += 1;
        Ok(())
    }

    /// Finish the assembly into the same shape [`crate::snapshot::attach_data_from_response`]
    /// accepts. Refuses to complete when chunks are missing.
    pub(crate) fn finish(
        mut self,
        active_session_id: &str,
        snapshot_id: &str,
        chunk_count: u64,
        last_event_sequence: u64,
        last_event_cursor: Option<Value>,
    ) -> Result<Value, String> {
        if active_session_id != self.active_session_id || snapshot_id != self.snapshot_id {
            return Err("the snapshot end belongs to another snapshot".to_string());
        }
        if self.next_index != chunk_count {
            return Err(format!(
                "the snapshot ended after {} of {chunk_count} chunks",
                self.next_index
            ));
        }
        let messages = std::mem::take(&mut self.messages);
        let mut snapshot = self.snapshot;
        if let Some(object) = snapshot.as_object_mut() {
            object.insert("messages".to_string(), Value::Array(messages));
            object.insert(
                "lastEventSequence".to_string(),
                Value::from(last_event_sequence),
            );
            if let Some(cursor) = last_event_cursor.clone() {
                object.insert("lastEventCursor".to_string(), cursor);
            }
        }
        let mut data = serde_json::json!({
            "activeSessionId": self.active_session_id,
            "snapshot": snapshot,
            "lastEventSequence": last_event_sequence,
        });
        if let Some(cursor) = last_event_cursor {
            if let Some(object) = data.as_object_mut() {
                object.insert("lastEventCursor".to_string(), cursor);
            }
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn begin_frame() -> Value {
        json!({
            "type": "session_snapshot_begin",
            "activeSessionId": "s1",
            "snapshotId": "snap-1",
            "summary": { "cwd": "/tmp" },
            "state": { "sessionId": "sess-1", "isStreaming": false },
            "messageCount": 2,
            "targetChunkBytes": 4096,
            "purpose": "resync",
        })
    }

    #[test]
    fn a_complete_stream_assembles_into_attach_shaped_data() {
        let mut stream = SnapshotStream::begin(
            "s1".to_string(),
            "snap-1".to_string(),
            &begin_frame(),
        );
        stream
            .chunk(
                "s1",
                "snap-1",
                0,
                &[json!({ "role": "user", "content": "hello", "timestamp": 1 })],
            )
            .expect("first chunk");
        stream
            .chunk(
                "s1",
                "snap-1",
                1,
                &[json!({ "role": "assistant", "content": "hi", "timestamp": 2 })],
            )
            .expect("second chunk");
        let data = stream
            .finish(
                "s1",
                "snap-1",
                2,
                9,
                Some(json!({ "generation": "g", "sequence": 9 })),
            )
            .expect("the complete stream finishes");
        let attach = crate::snapshot::attach_data_from_response(data).expect("attach-shaped");
        assert_eq!(attach.active_session_id, "s1");
        let view = crate::snapshot::reconstruct(&attach);
        assert_eq!(view.chat.len(), 2, "both chunks landed in order");
        assert_eq!(view.session_id, "sess-1");
        assert_eq!(view.last_event_sequence, 9);
        assert_eq!(view.event_generation, "g");
    }

    #[test]
    fn an_out_of_order_chunk_is_refused() {
        let mut stream =
            SnapshotStream::begin("s1".to_string(), "snap-1".to_string(), &begin_frame());
        let error = stream
            .chunk("s1", "snap-1", 1, &[json!({ "role": "user" })])
            .expect_err("a skipped chunk is a gap");
        assert!(error.contains("skipped chunk 1"), "{error}");
    }

    #[test]
    fn a_chunk_for_another_snapshot_is_refused() {
        let mut stream =
            SnapshotStream::begin("s1".to_string(), "snap-1".to_string(), &begin_frame());
        assert!(stream.chunk("s2", "snap-1", 0, &[]).is_err());
        assert!(stream.chunk("s1", "snap-2", 0, &[]).is_err());
    }

    #[test]
    fn a_truncated_stream_never_finishes_as_complete() {
        let mut stream =
            SnapshotStream::begin("s1".to_string(), "snap-1".to_string(), &begin_frame());
        stream.chunk("s1", "snap-1", 0, &[json!({ "role": "user" })]).unwrap();
        let error = stream
            .finish("s1", "snap-1", 2, 9, None)
            .expect_err("one of two chunks is not a complete snapshot");
        assert!(error.contains("1 of 2 chunks"), "{error}");
    }

    #[test]
    fn an_end_for_another_snapshot_is_refused() {
        let stream = SnapshotStream::begin("s1".to_string(), "snap-1".to_string(), &begin_frame());
        assert!(stream.finish("s1", "snap-2", 0, 0, None).is_err());
    }
}
