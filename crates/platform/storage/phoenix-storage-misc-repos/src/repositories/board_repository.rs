use crate::board::{BoardMessage, CONTENT_MAX_BYTES, STATUS_OPEN, STATUS_READ, TOPIC_MAX_BYTES};
use crate::{BoardRepository, SurrealEngine};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use surrealdb::types::{RecordId, SurrealValue};

use super::common::storage_error;
use crate::engine::value;

#[derive(Debug, Clone, SurrealValue)]
struct BoardMessageRecord {
    record_id: String,
    thread_id: Option<String>,
    task_id: Option<String>,
    topic: String,
    from_agent: Option<String>,
    content: String,
    status: String,
    created_at: String,
}

impl From<BoardMessageRecord> for BoardMessage {
    fn from(row: BoardMessageRecord) -> Self {
        Self {
            id: row.record_id,
            thread_id: row.thread_id,
            task_id: row.task_id,
            topic: row.topic,
            from_agent: row.from_agent,
            content: row.content,
            status: row.status,
            created_at: row.created_at,
        }
    }
}

const TABLE: &str = "phoenix_board_message";

#[derive(Clone)]
pub struct SurrealBoardRepository {
    engine: SurrealEngine,
}

impl SurrealBoardRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
}

fn validate_addressing(
    thread_id: Option<&str>,
    task_id: Option<&str>,
) -> Result<(Option<String>, Option<String>)> {
    let thread_id = thread_id.map(str::trim).filter(|id| !id.is_empty());
    let task_id = task_id.map(str::trim).filter(|id| !id.is_empty());
    if thread_id.is_none() && task_id.is_none() {
        return Err(PhoenixError::Invalid(
            "a board message needs a thread or a task: a message addressed to nothing is never readable".into(),
        ));
    }
    Ok((thread_id.map(str::to_owned), task_id.map(str::to_owned)))
}

#[async_trait]
impl BoardRepository for SurrealBoardRepository {
    async fn post_board_message(
        &self,
        thread_id: Option<&str>,
        task_id: Option<&str>,
        topic: &str,
        from_agent: Option<&str>,
        content: &str,
    ) -> Result<BoardMessage> {
        let (thread_id, task_id) = validate_addressing(thread_id, task_id)?;
        let topic = topic.trim();
        if topic.is_empty() {
            return Err(PhoenixError::Invalid(
                "a board message needs a topic".into(),
            ));
        }
        if topic.len() > TOPIC_MAX_BYTES {
            return Err(PhoenixError::Invalid(format!(
                "a board message topic must be at most {TOPIC_MAX_BYTES} bytes"
            )));
        }
        let content = content.trim();
        if content.is_empty() {
            return Err(PhoenixError::Invalid(
                "a board message needs content".into(),
            ));
        }
        if content.len() > CONTENT_MAX_BYTES {
            return Err(PhoenixError::Invalid(format!(
                "a board message must be at most {CONTENT_MAX_BYTES} bytes"
            )));
        }
        let row = BoardMessageRecord {
            record_id: phoenix_core::EventId::new().to_string(),
            thread_id,
            task_id,
            topic: topic.into(),
            from_agent: from_agent
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
            content: content.into(),
            status: STATUS_OPEN.into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let created: std::result::Result<Option<BoardMessageRecord>, _> = self
            .engine
            .db()
            .create(RecordId::new(TABLE, row.record_id.clone()))
            .content(row.clone())
            .await;
        created
            .map_err(|error| PhoenixError::Storage(error.to_string()))?
            .map(Into::into)
            .ok_or_else(|| {
                PhoenixError::Storage("the datastore did not return the posted message".to_string())
            })
    }

    async fn list_board_messages(
        &self,
        thread_id: Option<&str>,
        task_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BoardMessage>> {
        let thread_id = thread_id.map(str::trim).filter(|id| !id.is_empty());
        let task_id = task_id.map(str::trim).filter(|id| !id.is_empty());
        let mut statement = format!("SELECT * FROM {TABLE}");
        match (thread_id, task_id) {
            (Some(_), Some(_)) => {
                statement.push_str(" WHERE thread_id = $thread AND task_id = $task");
            }
            (Some(_), None) => statement.push_str(" WHERE thread_id = $thread"),
            (None, Some(_)) => statement.push_str(" WHERE task_id = $task"),
            (None, None) => {}
        }
        statement.push_str(" ORDER BY created_at DESC, record_id DESC LIMIT $limit;");
        let mut params = vec![("limit", value(limit.clamp(1, 500) as i64))];
        if let Some(thread) = thread_id {
            params.push(("thread", value(thread.to_owned())));
        }
        if let Some(task) = task_id {
            params.push(("task", value(task.to_owned())));
        }
        let rows: Vec<BoardMessageRecord> = self
            .engine
            .query_with(&statement, params)
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn mark_board_message_read(&self, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Err(PhoenixError::Invalid(
                "marking a message read needs the message id".into(),
            ));
        }
        let rows: Vec<BoardMessageRecord> = self
            .engine
            .query_with(
                "UPDATE phoenix_board_message SET status = $read WHERE record_id = $id AND status = $open RETURN AFTER;",
                vec![
                    ("read", value(STATUS_READ.to_owned())),
                    ("id", value(id.to_owned())),
                    ("open", value(STATUS_OPEN.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn repository() -> SurrealBoardRepository {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("the isolated datastore opens");
        SurrealBoardRepository::new(engine)
    }

    #[tokio::test]
    async fn a_posted_message_is_read_back_newest_first() {
        let repo = repository().await;
        let first = repo
            .post_board_message(
                Some("thr_a"),
                None,
                "findings",
                Some("bot-1"),
                "the build is green",
            )
            .await
            .expect("the first message posts");
        let second = repo
            .post_board_message(
                Some("thr_a"),
                None,
                "findings",
                Some("bot-2"),
                "tests pass too",
            )
            .await
            .expect("the second message posts");

        let messages = repo
            .list_board_messages(Some("thr_a"), None, 10)
            .await
            .expect("the thread's messages list");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].id, second.id, "newest first");
        assert_eq!(messages[1].id, first.id);
        assert_eq!(messages[1].status, STATUS_OPEN);
        assert_eq!(messages[1].from_agent.as_deref(), Some("bot-1"));
    }

    #[tokio::test]
    async fn a_message_addressed_to_nothing_is_refused() {
        let repo = repository().await;
        assert!(repo
            .post_board_message(None, None, "findings", None, "orphan")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn list_filters_by_task_and_marks_read_once() {
        let repo = repository().await;
        let for_task = repo
            .post_board_message(
                None,
                Some("task_1"),
                "handoff",
                Some("bot-1"),
                "the cache is warm",
            )
            .await
            .expect("the task message posts");
        repo.post_board_message(Some("thr_b"), None, "handoff", Some("bot-2"), "thread note")
            .await
            .expect("the thread message posts");

        let by_task = repo
            .list_board_messages(None, Some("task_1"), 10)
            .await
            .expect("the task's messages list");
        assert_eq!(by_task.len(), 1);
        assert_eq!(by_task[0].id, for_task.id);

        assert!(repo
            .mark_board_message_read(&for_task.id)
            .await
            .expect("the mark succeeds"));
        assert!(
            !repo
                .mark_board_message_read(&for_task.id)
                .await
                .expect("a second mark is not an error"),
            "an already-read message is not marked twice"
        );

        let after = repo
            .list_board_messages(None, Some("task_1"), 10)
            .await
            .expect("the messages list");
        assert_eq!(after[0].status, STATUS_READ);
        assert!(
            !repo
                .mark_board_message_read("msg_missing")
                .await
                .expect("an unknown id is not an error"),
            "an unknown message reports no mark"
        );
    }

    #[tokio::test]
    async fn oversized_and_empty_bodies_are_refused() {
        let repo = repository().await;
        let oversized = "x".repeat(CONTENT_MAX_BYTES + 1);
        assert!(repo
            .post_board_message(Some("thr_a"), None, "findings", None, &oversized)
            .await
            .is_err());
        assert!(repo
            .post_board_message(Some("thr_a"), None, "  ", None, "body")
            .await
            .is_err());
        assert!(repo
            .post_board_message(Some("thr_a"), None, "findings", None, "   ")
            .await
            .is_err());
    }
}
