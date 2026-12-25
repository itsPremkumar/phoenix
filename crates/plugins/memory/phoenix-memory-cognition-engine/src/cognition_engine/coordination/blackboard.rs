use surrealdb::types::SurrealValue;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    BlackboardKind, BlackboardRecord, BlackboardWriteInput, CognitionError, CognitionResult,
    OwnerScope,
};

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
        owner,
        BlackboardWriteInput {
            swarm_id,
            topic,
            key,
            content,
            content_kind: kind,
            written_by,
            visibility: "swarm",
            expires_at: None,
        },
    )
    .await
}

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
