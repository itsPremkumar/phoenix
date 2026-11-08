//! The swarm blackboard: shared memory between cooperating agents.
//!
//! A blackboard is the classic architecture for agents that cannot see each other's
//! context: one shared surface each agent reads from and writes to, where the write
//! itself carries the coordination. Phoenix's board is a SurrealDB table with keyed
//! revisioning — a keyed write supersedes the previous entry rather than duplicating
//! it, so a swarm's "current answer" for a question is always exactly one row — and
//! every write lands in a changefeed, so an agent that was busy can replay what it
//! missed by versionstamp rather than by polling the whole board.

use surrealdb::types::SurrealValue;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    BlackboardKind, BlackboardRecord, CognitionError, CognitionResult, OwnerScope,
};

/// Write one entry to a swarm's board.
///
/// A keyed write (`key` non-empty) supersedes the active entry with the same key;
/// an unkeyed write appends. The revision number the write returns is the board's
/// happens-before edge: a reader that saw revision 2 knows revision 3 came later.
pub async fn write(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    swarm_id: &str,
    topic: &str,
    key: &str,
    content: &str,
    kind: BlackboardKind,
    written_by: &str,
) -> CognitionResult<BlackboardRecord> {
    repo.board_write(
        owner, swarm_id, topic, key, content, kind, written_by, "swarm", None,
    )
    .await
}

/// Read a board's active entries, optionally narrowed to one topic.
pub async fn read_board(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    swarm_id: &str,
    topic: Option<&str>,
    limit: usize,
) -> CognitionResult<Vec<BlackboardRecord>> {
    repo.board_list(owner, swarm_id, topic, false, limit as u32)
        .await
}

/// Full-text search over one board's active entries.
pub async fn search(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    swarm_id: &str,
    query: &str,
    limit: usize,
) -> CognitionResult<Vec<BlackboardRecord>> {
    repo.board_search(owner, swarm_id, query, limit as u32)
        .await
}

/// The entries that changed on a board since a timestamp.
///
/// This is the polling twin of the board's changefeed: a swarm member that slept
/// through a phase asks for everything newer than the last revision it saw. Agents
/// that need push delivery subscribe with a `LIVE SELECT` on the same table.
pub async fn changes_since(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    swarm_id: &str,
    since_rfc3339: &str,
    limit: usize,
) -> CognitionResult<Vec<BlackboardRecord>> {
    let since = crate::cognition_engine::repo::datetime_from_rfc3339(since_rfc3339)?;
    #[derive(SurrealValue, serde::Deserialize)]
    struct Row {
        record_id: String,
        swarm_id: String,
        topic: String,
        key: String,
        content: String,
        written_by: String,
        revision: i64,
        supersedes: Option<String>,
        superseded_by: Option<String>,
        state: String,
        created_at: surrealdb::types::Datetime,
        updated_at: surrealdb::types::Datetime,
    }
    let rows: Vec<Row> = repo
        .engine()
        .query_with(
            "SELECT record_id, swarm_id, topic, key, content, written_by, revision, \
             supersedes, superseded_by, state, created_at, updated_at \
             FROM memory_blackboard \
             WHERE swarm_id = $swarm AND updated_at > $since \
             AND owner_id = $owner AND scope = $scope \
             ORDER BY updated_at ASC LIMIT $limit;",
            vec![
                (
                    "swarm",
                    phoenix_storage_surrealdb::engine::value(swarm_id.to_string()),
                ),
                ("since", phoenix_storage_surrealdb::engine::value(since)),
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value(owner.owner_id.clone()),
                ),
                (
                    "scope",
                    phoenix_storage_surrealdb::engine::value(owner.scope.clone()),
                ),
                (
                    "limit",
                    phoenix_storage_surrealdb::engine::value(limit as u32),
                ),
            ],
        )
        .await
        .map_err(|error| CognitionError::Storage(error.to_string()))?;
    Ok(rows
        .into_iter()
        .map(|row| BlackboardRecord {
            record_id: row.record_id,
            swarm_id: row.swarm_id,
            topic: row.topic,
            key: row.key,
            content: row.content,
            content_kind: BlackboardKind::Note,
            written_by: row.written_by,
            revision: row.revision,
            supersedes: row.supersedes,
            superseded_by: row.superseded_by,
            state: row.state,
            created_at: row.created_at.to_string(),
            updated_at: row.updated_at.to_string(),
        })
        .collect())
}

/// Render a board for a prompt: newest first, trimmed to a byte budget.
///
/// The board is untrusted reference data like every other memory surface, so the
/// rendering keeps the author visible — "who claimed this" is context a swarm
/// member needs before it trusts a claim.
pub fn render(entries: &[BlackboardRecord], budget_bytes: usize) -> String {
    let mut out = String::new();
    for entry in entries.iter().rev() {
        let line = format!(
            "[{}/{}#r{}] {}: {}\n",
            entry.topic,
            if entry.key.is_empty() {
                &entry.record_id
            } else {
                &entry.key
            },
            entry.revision,
            entry.written_by,
            entry.content.trim()
        );
        if out.len() + line.len() > budget_bytes {
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(topic: &str, key: &str, content: &str, by: &str, revision: i64) -> BlackboardRecord {
        BlackboardRecord {
            record_id: format!("rec-{revision}"),
            swarm_id: "swarm".into(),
            topic: topic.into(),
            key: key.into(),
            content: content.into(),
            content_kind: BlackboardKind::Note,
            written_by: by.into(),
            revision,
            supersedes: None,
            superseded_by: None,
            state: "active".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn render_shows_key_topic_revision_and_author() {
        let entries = vec![entry("plan", "q1", "use rocksdb", "bot-a", 1)];
        let text = render(&entries, 4096);
        assert!(
            text.contains("[plan/q1#r1] bot-a: use rocksdb"),
            "got: {text}"
        );
    }

    #[test]
    fn render_respects_the_byte_budget() {
        let entries = vec![
            entry("plan", "", &"x".repeat(200), "bot-a", 1),
            entry("plan", "", &"y".repeat(200), "bot-b", 2),
        ];
        let text = render(&entries, 250);
        // The 200-byte second entry renders first and fits; the older one would
        // overflow the budget and is dropped.
        assert!(text.contains('y') && !text.contains('x'), "got: {text}");
        assert!(text.len() <= 250);
    }

    #[test]
    fn render_is_newest_first() {
        let entries = vec![
            entry("t", "", "older", "bot-a", 1),
            entry("t", "", "newer", "bot-b", 2),
        ];
        let text = render(&entries, 4096);
        let older = text.find("older").expect("older present");
        let newer = text.find("newer").expect("newer present");
        assert!(newer < older, "newest must render first, got: {text}");
    }
}
