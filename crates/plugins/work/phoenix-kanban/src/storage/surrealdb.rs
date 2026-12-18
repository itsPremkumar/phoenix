use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::{record_id, value, Store, TaskRecord, TaskRepository, TaskRow};
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::KanbanRepository;
use crate::domain::{default_columns, BoardEvent, KanbanBoard, KanbanCard};

pub const DEFAULT_BOARD: &str = "default";

/// Hard cap on the cards returned by one board read. Reads larger than this
/// need pagination, which the board API does not offer yet.
pub const MAX_BOARD_CARDS: usize = 500;

/// Number of board events kept in the persisted log.
pub const EVENT_HISTORY_CAP: usize = 500;

/// Marker written into a card payload so a task row owned by another
/// subsystem is never addressed as a board card.
const CARD_KIND: &str = "kanban";
const CARD_KIND_KEY: &str = "card_kind";

pub fn project_board(project_id: &str) -> String {
    format!("project:{project_id}")
}

pub fn company_board(company_id: &str) -> String {
    format!("company:{company_id}")
}

/// A board id that names a real board scope even when it is empty.
///
/// `default` and the project/company scopes are created by the application;
/// any other id is only a board once it holds at least one card (see
/// [`SurrealKanbanStore::get_board`]). This is what stops a typo or a blank
/// query value from fabricating a board.
fn is_named_board(board_id: &str) -> bool {
    board_id == DEFAULT_BOARD
        || board_id
            .strip_prefix("project:")
            .is_some_and(|id| !id.trim().is_empty())
        || board_id
            .strip_prefix("company:")
            .is_some_and(|id| !id.trim().is_empty())
}

/// Normalize a board id: a blank value is the default board, never a board of
/// its own. The HTTP layer normalizes as well; the store must not depend on it.
fn board_scope(board_id: &str) -> &str {
    let trimmed = board_id.trim();
    if trimmed.is_empty() {
        DEFAULT_BOARD
    } else {
        trimmed
    }
}

/// Whether a task row belongs to the board's card id space.
///
/// A card is a row written by this card store (explicit marker), a row from
/// before the marker that still carries the full kanban envelope, or a row
/// from the older `/card` producers that use the `card-` id prefix. Anything
/// else - a goal plan, a run, a swarm task - is a task, not a card, and is
/// neither listed nor addressable through the board.
fn is_card(row_id: &str, raw_payload: Option<&str>) -> bool {
    if let Some(raw) = raw_payload {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) {
            if let Some(object) = value.as_object() {
                return match object
                    .get(CARD_KIND_KEY)
                    .and_then(serde_json::Value::as_str)
                {
                    Some(kind) => kind == CARD_KIND,
                    None => ["history", "attachments", "work_sessions"]
                        .iter()
                        .all(|key| object.contains_key(*key)),
                };
            }
        }
    }
    row_id.starts_with("card-")
}

#[derive(serde::Deserialize)]
struct CardPayload {
    #[serde(default)]
    dependencies: Vec<String>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    tests: Option<String>,
    #[serde(default)]
    history: Vec<crate::domain::HistoryEntry>,
    #[serde(default)]
    attachments: Vec<crate::domain::CardAttachment>,
    #[serde(default)]
    estimate_hours: Option<f64>,
    #[serde(default)]
    time_spent_seconds: u64,
    #[serde(default)]
    work_sessions: Vec<crate::domain::WorkSession>,
    /// Payload keys this type does not model. They are preserved verbatim so a
    /// card save never drops another capability's metadata.
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

pub struct SurrealKanbanStore {
    store: Store,
    tasks: Arc<dyn TaskRepository>,
    in_memory_events: Arc<RwLock<Vec<BoardEvent>>>,
}

impl SurrealKanbanStore {
    const EVENTS_KEY: &'static str = "plugin.kanban.events.v1";
    const LEGACY_CARDS_KEY: &'static str = "plugin.kanban.cards.v1";
    const MIGRATED_KEY: &'static str = "plugin.kanban.migrated.v2";
    const WIP_KEY_PREFIX: &'static str = "plugin.kanban.wip.v1:";
    const METRICS_KEY_PREFIX: &'static str = "plugin.kanban.metrics.v1:";
    const METRICS_HISTORY_CAP: usize = 400;
    const RECURRING_KEY_PREFIX: &'static str = "plugin.kanban.recurring.v1:";

    pub fn new(store: Store) -> Self {
        let tasks = store.repositories().tasks.clone();
        Self {
            store,
            tasks,
            in_memory_events: Arc::new(RwLock::new(Vec::new())),
        }
    }

    async fn migrate_legacy_cards(&self) -> Result<()> {
        if self.store.kv_get(Self::MIGRATED_KEY).await?.is_some() {
            return Ok(());
        }
        if let Some(raw) = self.store.kv_get(Self::LEGACY_CARDS_KEY).await? {
            let cards = serde_json::from_str::<Vec<KanbanCard>>(&raw).map_err(|error| {
                PhoenixError::Storage(format!("legacy kanban cards could not be decoded: {error}"))
            })?;
            for card in &cards {
                self.tasks
                    .insert_task(&Self::row(DEFAULT_BOARD, card))
                    .await?;
            }
        }
        self.store.kv_set(Self::MIGRATED_KEY, "1").await?;
        Ok(())
    }

    async fn board_cards(&self, board_id: &str) -> Result<Vec<KanbanCard>> {
        self.migrate_legacy_cards().await?;
        let rows = self
            .tasks
            .list_tasks_by_board(board_scope(board_id), MAX_BOARD_CARDS)
            .await?;
        Ok(rows
            .into_iter()
            .filter(|row| is_card(&row.id, row.payload.as_deref()))
            .map(Self::card)
            .collect())
    }

    fn card(row: TaskRow) -> KanbanCard {
        let status = crate::domain::CardStatus::of_column(&row.column_id);
        let now = chrono::Utc::now();
        let payload = row
            .payload
            .as_deref()
            .and_then(|raw| serde_json::from_str::<CardPayload>(raw).ok());
        KanbanCard {
            id: row.id.clone(),
            title: row.title.clone(),
            description: row.description.clone(),
            column_id: row.column_id.clone(),
            status,
            priority: crate::domain::CardPriority::of_score(row.priority),
            assignee: row.owner_agent.clone(),
            project_id: row.project_id.clone(),
            project_name: row.project_name.clone(),
            dependencies: payload
                .as_ref()
                .map(|data| data.dependencies.clone())
                .unwrap_or_default(),
            files: payload
                .as_ref()
                .map(|data| data.files.clone())
                .unwrap_or_default(),
            progress: row.progress,
            deadline: row.deadline.clone(),
            blocked_reason: row.blocked_reason.clone(),
            evidence: row.evidence.clone(),
            tests: payload.as_ref().and_then(|data| data.tests.clone()),
            history: payload
                .as_ref()
                .map(|data| data.history.clone())
                .unwrap_or_default(),
            attachments: payload
                .as_ref()
                .map(|data| data.attachments.clone())
                .unwrap_or_default(),
            estimate_hours: payload.as_ref().and_then(|data| data.estimate_hours),
            time_spent_seconds: payload
                .as_ref()
                .map(|data| data.time_spent_seconds)
                .unwrap_or(0),
            work_sessions: payload
                .as_ref()
                .map(|data| data.work_sessions.clone())
                .unwrap_or_default(),
            server_id: None,
            company_id: row.company_id.clone(),
            created_at: chrono::DateTime::parse_from_rfc3339(&row.created_at)
                .map(|value| value.with_timezone(&chrono::Utc))
                .unwrap_or(now),
            updated_at: row
                .updated_at
                .as_deref()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                .map(|value| value.with_timezone(&chrono::Utc))
                .unwrap_or(now),
            acceptance: row.acceptance.clone(),
            metadata: payload
                .as_ref()
                .map(|data| {
                    // The ownership marker is storage bookkeeping, never card
                    // metadata exposed to a client.
                    let mut extra = data.extra.clone();
                    extra.remove(CARD_KIND_KEY);
                    serde_json::Value::Object(extra)
                })
                .filter(|value| !value.as_object().is_some_and(serde_json::Map::is_empty))
                .unwrap_or(serde_json::Value::Null),
        }
    }

    fn row(board_id: &str, card: &KanbanCard) -> TaskRow {
        let mut payload = serde_json::json!({
            "dependencies": card.dependencies,
            "files": card.files,
            "tests": card.tests,
            "history": card.history,
            "attachments": card.attachments,
            "estimate_hours": card.estimate_hours,
            "time_spent_seconds": card.time_spent_seconds,
            "work_sessions": card.work_sessions,
        });
        if let serde_json::Value::Object(object) = &mut payload {
            object.insert(
                CARD_KIND_KEY.to_string(),
                serde_json::Value::String(CARD_KIND.to_string()),
            );
        }
        if let (Some(object), serde_json::Value::Object(extra)) =
            (payload.as_object_mut(), &card.metadata)
        {
            for (key, value) in extra {
                object.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
        TaskRow {
            id: card.id.clone(),
            goal_id: String::new(),
            parent_id: None,
            title: card.title.clone(),
            description: card.description.clone(),
            role: None,
            state: card.status.to_state().to_string(),
            priority: card.priority.score(),
            acceptance: card.acceptance.clone(),
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 1,
            model: None,
            created_at: card.created_at.to_rfc3339(),
            updated_at: Some(card.updated_at.to_rfc3339()),
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: card.assignee.clone(),
            board_id: board_id.to_string(),
            column_id: card.column_id.clone(),
            project_id: card.project_id.clone(),
            project_name: card.project_name.clone(),
            company_id: card.company_id.clone(),
            blocked_reason: card.blocked_reason.clone(),
            evidence: card.evidence.clone(),
            deadline: card.deadline.clone(),
            progress: card.progress,
            payload: Some(payload.to_string()),
        }
    }

    async fn flush_events(&self, events: &[BoardEvent]) -> Result<()> {
        let serialized = serde_json::to_string(events)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        self.store.kv_set(Self::EVENTS_KEY, &serialized).await
    }

    fn decode_events(raw: &str) -> Result<Vec<BoardEvent>> {
        serde_json::from_str(raw).map_err(|error| {
            PhoenixError::Storage(format!("kanban events could not be decoded: {error}"))
        })
    }

    fn wip_key(board_id: &str) -> String {
        format!("{}{}", Self::WIP_KEY_PREFIX, board_scope(board_id))
    }

    fn metrics_key(board_id: &str) -> String {
        format!("{}{}", Self::METRICS_KEY_PREFIX, board_scope(board_id))
    }

    fn recurring_key(board_id: &str) -> String {
        format!("{}{}", Self::RECURRING_KEY_PREFIX, board_scope(board_id))
    }

    /// Decode the stored recurring definitions.
    ///
    /// A corrupt blob is an error, never an empty list: every caller rewrites
    /// the whole list after a read, so decoding a damaged blob as "no
    /// definitions" would silently delete every definition on the board.
    fn decode_recurring(raw: Option<&str>) -> Result<Vec<crate::domain::RecurringCardDef>> {
        match raw {
            None => Ok(Vec::new()),
            Some(raw) => serde_json::from_str(raw).map_err(|error| {
                PhoenixError::Storage(format!(
                    "kanban recurring card definitions could not be decoded: {error}"
                ))
            }),
        }
    }
}

#[async_trait]
impl KanbanRepository for SurrealKanbanStore {
    async fn get_board(&self, board_id: &str) -> Result<KanbanBoard> {
        let board_id = board_scope(board_id);
        let cards = self.board_cards(board_id).await?;
        // A board id is not a board just because it was requested: only the
        // named scopes or an id that already holds cards resolve. Anything
        // else is a typo or a stale link, not an empty board with a made-up
        // name.
        if !is_named_board(board_id) && cards.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "KanbanBoard",
                id: board_id.to_string(),
            });
        }
        Ok(KanbanBoard {
            id: board_id.to_string(),
            name: board_name(board_id),
            columns: default_columns(),
            cards,
        })
    }

    async fn list_cards(
        &self,
        board_id: &str,
        status: Option<&str>,
        assignee: Option<&str>,
    ) -> Result<Vec<KanbanCard>> {
        let cards = self.board_cards(board_id).await?;
        Ok(cards
            .into_iter()
            .filter(|card| {
                if let Some(state) = status {
                    // One vocabulary: the filter accepts the same spellings
                    // as create/move (doing, verifying, ...) by parsing them
                    // into the same status the card stores.
                    if card.status != crate::domain::CardStatus::of_column(state) {
                        return false;
                    }
                }
                if let Some(who) = assignee {
                    if card.assignee.as_deref() != Some(who) {
                        return false;
                    }
                }
                true
            })
            .collect())
    }

    async fn get_card(&self, card_id: &str) -> Result<Option<KanbanCard>> {
        self.migrate_legacy_cards().await?;
        Ok(self
            .tasks
            .get_task_by_record_id(card_id)
            .await?
            // A task row owned by another subsystem (a goal plan, a run, a
            // swarm task) is not a board card, even though it shares the task
            // table.
            .filter(|row| is_card(&row.id, row.payload.as_deref()))
            .map(Self::card))
    }

    async fn save_card(&self, board_id: &str, card: &KanbanCard) -> Result<()> {
        self.migrate_legacy_cards().await?;
        self.tasks
            .insert_task(&Self::row(board_scope(board_id), card))
            .await
    }

    async fn delete_card(&self, card_id: &str) -> Result<()> {
        self.migrate_legacy_cards().await?;
        // A task row owned by another subsystem is not deletable through the
        // board, even when its id exists in the shared task table.
        if self.get_card(card_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "KanbanCard",
                id: card_id.to_string(),
            });
        }
        if !self.tasks.delete_task(card_id).await? {
            return Err(PhoenixError::NotFound {
                entity: "KanbanCard",
                id: card_id.to_string(),
            });
        }
        Ok(())
    }

    /// Compare-and-set on the stored card version.
    ///
    /// The guard and the write are one SurrealQL statement, so a concurrent
    /// writer either loses the guard or commits first and makes this statement
    /// match nothing. Only the fields a move owns are written: the state, the
    /// company column, the payload (metadata and the activity trail) and the
    /// version. Goal, dependencies, lease, acceptance and priority of the task
    /// record stay with their own owners.
    async fn save_card_if_unchanged(
        &self,
        board_id: &str,
        card: &KanbanCard,
        expected_updated_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool> {
        self.migrate_legacy_cards().await?;
        let row = Self::row(board_scope(board_id), card);
        let owner = self.store.owner_id().to_string();
        let updated_at = row
            .updated_at
            .clone()
            .unwrap_or_else(|| card.updated_at.to_rfc3339());
        let written: Vec<TaskRecord> = self
            .store
            .repositories()
            .engine
            .query_with(
                "UPDATE $record SET \
                   state = $state, column_id = $column_id, payload = $payload, \
                   updated_at = type::datetime($updated_at) \
                 WHERE owner_id = $owner AND updated_at = type::datetime($expected) \
                 RETURN AFTER;",
                vec![
                    ("record", value(record_id("task", row.id.clone()))),
                    ("owner", value(owner)),
                    ("expected", value(expected_updated_at.to_rfc3339())),
                    ("updated_at", value(updated_at)),
                    ("state", value(row.state)),
                    ("column_id", value(row.column_id)),
                    ("payload", value(row.payload)),
                ],
            )
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(!written.is_empty())
    }

    async fn wip_limits(
        &self,
        board_id: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        let raw = self.store.kv_get(&Self::wip_key(board_id)).await?;
        Ok(raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    }

    async fn save_wip_limits(
        &self,
        board_id: &str,
        limits: &std::collections::BTreeMap<String, usize>,
    ) -> Result<()> {
        if limits.is_empty() {
            let _ = self.store.kv_del(&Self::wip_key(board_id)).await;
            return Ok(());
        }
        let serialized = serde_json::to_string(limits)
            .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.store
            .kv_set(&Self::wip_key(board_id), &serialized)
            .await?;
        Ok(())
    }

    async fn metrics_history(
        &self,
        board_id: &str,
        limit: usize,
    ) -> Result<Vec<crate::domain::MetricsSnapshot>> {
        let raw = self.store.kv_get(&Self::metrics_key(board_id)).await?;
        let all: Vec<crate::domain::MetricsSnapshot> = raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let start = all.len().saturating_sub(limit);
        Ok(all[start..].to_vec())
    }

    async fn record_metrics_snapshot(
        &self,
        board_id: &str,
        snapshot: &crate::domain::MetricsSnapshot,
    ) -> Result<()> {
        let raw = self.store.kv_get(&Self::metrics_key(board_id)).await?;
        let mut all: Vec<crate::domain::MetricsSnapshot> = raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        all.push(snapshot.clone());
        if all.len() > Self::METRICS_HISTORY_CAP {
            let drop = all.len() - Self::METRICS_HISTORY_CAP;
            all.drain(0..drop);
        }
        let serialized = serde_json::to_string(&all)
            .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.store
            .kv_set(&Self::metrics_key(board_id), &serialized)
            .await?;
        Ok(())
    }

    async fn list_recurring(&self, board_id: &str) -> Result<Vec<crate::domain::RecurringCardDef>> {
        let raw = self.store.kv_get(&Self::recurring_key(board_id)).await?;
        Self::decode_recurring(raw.as_deref())
    }

    async fn save_recurring(
        &self,
        board_id: &str,
        defs: &[crate::domain::RecurringCardDef],
    ) -> Result<()> {
        if defs.is_empty() {
            let _ = self.store.kv_del(&Self::recurring_key(board_id)).await?;
            return Ok(());
        }
        let serialized = serde_json::to_string(defs)
            .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.store
            .kv_set(&Self::recurring_key(board_id), &serialized)
            .await?;
        Ok(())
    }

    async fn log_event(&self, event: &BoardEvent) -> Result<()> {
        let mut events = self.in_memory_events.write().await;
        if events.is_empty() {
            if let Some(raw) = self.store.kv_get(Self::EVENTS_KEY).await? {
                *events = Self::decode_events(&raw)?;
            }
        }
        events.insert(0, event.clone());
        if events.len() > EVENT_HISTORY_CAP {
            events.truncate(EVENT_HISTORY_CAP);
        }
        self.flush_events(&events).await
    }

    async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>> {
        let loaded = {
            let events = self.in_memory_events.read().await;
            if events.is_empty() {
                None
            } else {
                Some(events.clone())
            }
        };
        let events = match loaded {
            Some(events) => events,
            None => match self.store.kv_get(Self::EVENTS_KEY).await? {
                Some(raw) => Self::decode_events(&raw)?,
                None => Vec::new(),
            },
        };
        Ok(events.into_iter().take(limit).collect())
    }
}

fn board_name(board_id: &str) -> String {
    if board_id == DEFAULT_BOARD {
        return "Phoenix Project Board".to_string();
    }
    if let Some(project) = board_id.strip_prefix("project:") {
        return format!("{project} board");
    }
    if let Some(company) = board_id.strip_prefix("company:") {
        return format!("{company} board");
    }
    format!("{board_id} board")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::CardStatus;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn surreal_kanban_store_persists_cards_across_reloads() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo_a = SurrealKanbanStore::new(store.clone());
        let card = KanbanCard::new(
            "card-persisted-1",
            "Persisted SurrealDB Card",
            CardStatus::Ready,
        );
        repo_a.save_card("default", &card).await.unwrap();

        let repo_b = SurrealKanbanStore::new(store);
        let loaded = repo_b.get_card("card-persisted-1").await.unwrap();
        assert!(loaded.is_some());
        assert_eq!(loaded.unwrap().title, "Persisted SurrealDB Card");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn event_flush_and_list_propagate_datastore_errors() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        store.repositories().engine.shutdown().await.unwrap();
        let repo = SurrealKanbanStore::new(store);

        assert!(
            repo.list_events(10).await.is_err(),
            "a failed event read must not look like an empty history"
        );
        let event = BoardEvent::new("card_moved", "tester", "moved");
        assert!(
            repo.log_event(&event).await.is_err(),
            "a failed event write must not be reported as logged"
        );
    }

    #[test]
    fn a_corrupt_recurring_blob_is_an_error_not_an_empty_list() {
        let error = SurrealKanbanStore::decode_recurring(Some("{not json"))
            .expect_err("a corrupt blob must not read as an empty list");
        assert!(matches!(error, PhoenixError::Storage(_)), "{error}");
        assert!(SurrealKanbanStore::decode_recurring(None)
            .unwrap()
            .is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_board_is_a_scope() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);
        repo.save_card("default", &KanbanCard::new("card-a", "A", CardStatus::Todo))
            .await
            .unwrap();
        repo.save_card(
            "project:alpha",
            &KanbanCard::new("card-b", "B", CardStatus::Todo),
        )
        .await
        .unwrap();

        let default = repo.list_cards("default", None, None).await.unwrap();
        let alpha = repo.list_cards("project:alpha", None, None).await.unwrap();
        assert!(default.iter().any(|card| card.id == "card-a"));
        assert!(!default.iter().any(|card| card.id == "card-b"));
        assert!(alpha.iter().any(|card| card.id == "card-b"));
        assert!(!alpha.iter().any(|card| card.id == "card-a"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn card_metadata_survives_a_store_round_trip() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);
        let mut card = KanbanCard::new("card-meta", "Metadata", CardStatus::Todo);
        card.acceptance = Some("criterion".into());
        card.metadata = serde_json::json!({"company_work": {"objective_id": "obj-1"}});
        repo.save_card("default", &card).await.unwrap();

        let loaded = repo.get_card("card-meta").await.unwrap().unwrap();
        assert_eq!(loaded.metadata["company_work"]["objective_id"], "obj-1");
        assert_eq!(loaded.acceptance.as_deref(), Some("criterion"));

        // A later move rewrites the payload and must keep the metadata.
        let mut moved = loaded;
        moved.move_to(CardStatus::InProgress, None);
        repo.save_card("default", &moved).await.unwrap();
        let reloaded = repo.get_card("card-meta").await.unwrap().unwrap();
        assert_eq!(reloaded.metadata["company_work"]["objective_id"], "obj-1");
        assert_eq!(reloaded.status, CardStatus::InProgress);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn events_keep_their_board_across_a_store_reload() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo_a = SurrealKanbanStore::new(store.clone());
        repo_a
            .log_event(
                &BoardEvent::new("card_moved", "tester", "moved").with_board("project:alpha"),
            )
            .await
            .unwrap();
        repo_a
            .log_event(&BoardEvent::new("card_moved", "tester", "moved").with_board("default"))
            .await
            .unwrap();

        let repo_b = SurrealKanbanStore::new(store);
        let events = repo_b.list_events(10).await.unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].board_id, "default", "newest first");
        assert_eq!(events[1].board_id, "project:alpha");

        // An event written before the field existed still decodes.
        let legacy: BoardEvent =
            serde_json::from_str(r#"{"id":"evt-1","event_type":"card_moved","card_id":null,"from_status":null,"to_status":null,"actor":"tester","message":"moved","payload":{},"timestamp":"2026-01-01T00:00:00Z"}"#)
                .unwrap();
        assert_eq!(legacy.board_id, "");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn compare_and_set_writes_once_and_rejects_a_stale_version() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);
        let card = KanbanCard::new("card-cas", "CAS", CardStatus::Todo);
        repo.save_card("default", &card).await.unwrap();
        let stored = repo.get_card("card-cas").await.unwrap().unwrap();
        let first_version = stored.updated_at;

        let mut first = stored.clone();
        first.move_to(CardStatus::InProgress, None);
        assert!(
            repo.save_card_if_unchanged("default", &first, first_version)
                .await
                .unwrap(),
            "the first writer wins"
        );

        let mut stale = stored;
        stale.move_to(CardStatus::Done, None);
        assert!(
            !repo
                .save_card_if_unchanged("default", &stale, first_version)
                .await
                .unwrap(),
            "a stale writer must not overwrite the winner"
        );
        let persisted = repo.get_card("card-cas").await.unwrap().unwrap();
        assert_eq!(persisted.status, CardStatus::InProgress);
    }

    /// A task row written by another subsystem shares the task table but is
    /// not a board card: it must not be readable or deletable through the
    /// board's id space.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_foreign_task_row_is_not_a_board_card() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store.clone());
        let foreign = TaskRow {
            id: "task-foreign".into(),
            title: "Goal task".into(),
            state: "pending".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            board_id: DEFAULT_BOARD.into(),
            column_id: "todo".into(),
            ..TaskRow::default()
        };
        store
            .repositories()
            .tasks
            .insert_task(&foreign)
            .await
            .unwrap();

        assert!(repo.get_card("task-foreign").await.unwrap().is_none());
        assert!(
            repo.list_cards(DEFAULT_BOARD, None, None)
                .await
                .unwrap()
                .is_empty(),
            "a foreign task must not be listed as a card either"
        );
        let error = repo.delete_card("task-foreign").await.unwrap_err();
        assert!(matches!(error, PhoenixError::NotFound { .. }), "{error}");
        assert!(
            store
                .repositories()
                .tasks
                .get_task_by_record_id("task-foreign")
                .await
                .unwrap()
                .is_some(),
            "the foreign task must survive the refused delete"
        );
    }

    /// The older `/card` producers write task rows with a `card-` id and no
    /// payload; they stay cards instead of disappearing from the board.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_legacy_card_row_without_a_payload_stays_addressable() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store.clone());
        let legacy = TaskRow {
            id: "card-legacy".into(),
            title: "Legacy".into(),
            state: "pending".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            board_id: DEFAULT_BOARD.into(),
            column_id: "todo".into(),
            ..TaskRow::default()
        };
        store
            .repositories()
            .tasks
            .insert_task(&legacy)
            .await
            .unwrap();

        let card = repo
            .get_card("card-legacy")
            .await
            .unwrap()
            .expect("the older card producer is still a card");
        assert_eq!(card.id, "card-legacy");
        let listed = repo.list_cards(DEFAULT_BOARD, None, None).await.unwrap();
        assert!(listed.iter().any(|card| card.id == "card-legacy"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deleting_a_missing_card_is_not_a_success() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);
        let error = repo.delete_card("card-missing").await.unwrap_err();
        assert!(matches!(error, PhoenixError::NotFound { .. }), "{error}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_unnamed_empty_board_is_not_found() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);

        let error = repo.get_board("typo-board").await.unwrap_err();
        assert!(matches!(error, PhoenixError::NotFound { .. }), "{error}");

        assert!(repo.get_board(DEFAULT_BOARD).await.is_ok());
        assert!(
            repo.get_board("project:alpha").await.is_ok(),
            "a named scope is a board even when it is empty"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_blank_board_id_is_the_default_board() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);
        repo.save_card(
            "   ",
            &KanbanCard::new("card-blank", "Blank", CardStatus::Todo),
        )
        .await
        .unwrap();

        let board = repo.get_board("").await.unwrap();
        assert_eq!(board.id, DEFAULT_BOARD);
        assert!(board.cards.iter().any(|card| card.id == "card-blank"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_custom_board_with_cards_keeps_an_honest_name() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);
        repo.save_card(
            "custom-board",
            &KanbanCard::new("card-custom", "Custom", CardStatus::Todo),
        )
        .await
        .unwrap();

        let board = repo.get_board("custom-board").await.unwrap();
        assert_eq!(board.name, "custom-board board");
        assert_eq!(board.cards.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stage_filter_accepts_the_same_aliases_as_move() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealKanbanStore::new(store);
        repo.save_card(
            "default",
            &KanbanCard::new("card-doing", "Doing", CardStatus::InProgress),
        )
        .await
        .unwrap();
        repo.save_card(
            "default",
            &KanbanCard::new("card-verify", "Verifying", CardStatus::Testing),
        )
        .await
        .unwrap();

        let doing = repo
            .list_cards("default", Some("doing"), None)
            .await
            .unwrap();
        assert_eq!(doing.len(), 1, "doing is the move alias of in_progress");
        assert_eq!(doing[0].id, "card-doing");

        let verifying = repo
            .list_cards("default", Some("verifying"), None)
            .await
            .unwrap();
        assert_eq!(verifying.len(), 1, "verifying is the move alias of testing");
        assert_eq!(verifying[0].id, "card-verify");
    }
}
