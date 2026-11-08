//! Memory handoffs between agents.
//!
//! A delegation loses the most when the child starts cold: the parent spent a turn
//! learning the terrain, and the child re-derives it. A handoff is a snapshot of
//! exactly what the receiver needs — distilled memory blocks, the working set, notes
//! about the entities involved — addressed to one agent and consumed exactly once,
//! so "what did the parent know" is a durable record rather than a rumor on the
//! stack.

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, HandoffRecord, OwnerScope, WorkingEntry};

/// Create a handoff addressed to one agent.
pub async fn create(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    from_agent: &str,
    to_agent: &str,
    summary: &str,
    payload: serde_json::Value,
) -> CognitionResult<HandoffRecord> {
    repo.create_handoff(owner, from_agent, to_agent, summary, payload, None)
        .await
}

/// The handoffs waiting for one agent, oldest first.
pub async fn pending(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    to_agent: &str,
) -> CognitionResult<Vec<HandoffRecord>> {
    repo.open_handoffs(owner, to_agent, 32).await
}

/// Consume a handoff: it is returned once and marked consumed.
///
/// Consumption is the receipt. A subagent that reads its handoff twice — once at
/// boot and once after a retry — must not double-count the parent's claims, and a
/// consumed handoff is the audit trail of what was actually transferred.
pub async fn consume(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    handoff_id: &str,
) -> CognitionResult<Option<HandoffRecord>> {
    repo.consume_handoff(owner, handoff_id).await
}

/// Build the canonical handoff payload from the three things a receiver needs.
///
/// The shape is deliberately stable — `memory_blocks`, `working_entries`,
/// `entity_notes` — so a receiver can project it into its own context without
/// knowing which parent wrote it.
pub fn build_payload(
    memory_blocks: &[String],
    working_entries: &[WorkingEntry],
    entity_notes: &[String],
) -> serde_json::Value {
    serde_json::json!({
        "memory_blocks": memory_blocks,
        "working_entries": working_entries
            .iter()
            .map(|entry| serde_json::json!({
                "key": entry.key,
                "text": entry.text,
                "pinned": entry.pinned,
            }))
            .collect::<Vec<_>>(),
        "entity_notes": entity_notes,
    })
}

/// Render handoffs as one line each, for a prompt or a log.
pub fn render(handoffs: &[HandoffRecord]) -> String {
    handoffs
        .iter()
        .map(|handoff| {
            format!(
                "=> {} -> {}: {}",
                handoff.from_agent,
                handoff.to_agent,
                handoff.summary.trim()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_payload_carries_all_three_sections() {
        let payload = build_payload(
            &["the user prefers tabs".into()],
            &[WorkingEntry {
                key: "task".into(),
                text: "port the store".into(),
                token_estimate: 5,
                pinned: true,
            }],
            &["Acme is the client".into()],
        );
        assert_eq!(payload["memory_blocks"][0], "the user prefers tabs");
        assert_eq!(payload["working_entries"][0]["key"], "task");
        assert_eq!(payload["working_entries"][0]["pinned"], true);
        assert_eq!(payload["entity_notes"][0], "Acme is the client");
    }

    #[test]
    fn build_payload_works_on_empty_inputs() {
        let payload = build_payload(&[], &[], &[]);
        assert!(payload["memory_blocks"].as_array().unwrap().is_empty());
        assert!(payload["working_entries"].as_array().unwrap().is_empty());
        assert!(payload["entity_notes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn render_lists_each_handoff_once() {
        let handoffs = vec![HandoffRecord {
            record_id: "h1".into(),
            from_agent: "parent".into(),
            to_agent: "child".into(),
            summary: "terrain mapped".into(),
            payload: serde_json::Value::Null,
            state: "open".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }];
        let text = render(&handoffs);
        assert_eq!(text, "=> parent -> child: terrain mapped");
    }
}
