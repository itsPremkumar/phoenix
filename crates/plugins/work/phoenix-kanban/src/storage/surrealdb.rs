//! SurrealDB-backed Kanban storage adapter.
//!
//! A card is a task row. The board it is pinned to is a scope, and the column
//! it is shown in is part of the row. The cards used to live in one JSON blob
//! in the key/value area, with no owner and no index, and every board on the
//! machine shared one list of them.
//!
//! The blob is not thrown away: the first time a board is read, any cards in
//! it are moved into the task table, once. Board activity events keep their
//! own small audit log, because a board event is not a card.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::{Store, TaskRepository, TaskRow};
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::KanbanRepository;
use crate::domain::{default_columns, BoardEvent, KanbanBoard, KanbanCard};

/// The board the operator's own work is on.
pub const DEFAULT_BOARD: &str = "default";

/// The board a project's work is on.
pub fn project_board(project_id: &str) -> String {
    format!("project:{project_id}")
}

/// The board a company's work is on.
pub fn company_board(company_id: &str) -> String {
    format!("company:{company_id}")
}

/// Storage adapter for Kanban board and cards backed by SurrealDB.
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
    /// How many metrics snapshots one board keeps.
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

    /// Move the cards of the old one-blob board into the card table, once.
    ///
    /// The blob is kept and marked migrated, so a downgrade still reads it and
    /// a second start does not copy the same cards twice.
    async fn migrate_legacy_cards(&self) -> Result<()> {
        if self.store.kv_get(Self::MIGRATED_KEY).await.ok().flatten().is_some() {
            return Ok(());
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::LEGACY_CARDS_KEY).await {
            if let Ok(cards) = serde_json::from_str::<Vec<KanbanCard>>(&raw) {
                for card in &cards {
                    let _ = self
                        .tasks
                        .insert_task(&Self::row(DEFAULT_BOARD, card))
                        .await;
                }
            }
        }
        let _ = self.store.kv_set(Self::MIGRATED_KEY, "1").await;
        Ok(())
    }

    /// Seed the starter cards the board opens with.
    ///
    /// Only when the board is empty, so a board that has been worked on is
    /// never re-seeded.
    async fn ensure_seed_cards(&self, board_id: &str) -> Result<()> {
        self.migrate_legacy_cards().await?;
        // A project's board and a company's board start empty. Only the
        // operator's own board opens with the starter cards.
        if board_id != DEFAULT_BOARD {
            return Ok(());
        }
        if !self.tasks.list_tasks_by_board(board_id, 1).await?.is_empty() {
            return Ok(());
        }
        let mut starters = Vec::new();
        let mut c1 = KanbanCard::new(
            "card-sys-init",
            "Initialize Autonomous Agent Swarm & System Diagnostics",
            crate::domain::CardStatus::Done,
        );
        c1.description = Some(
            "Ensure all core gateway routes and specialist worker daemons are healthy.".into(),
        );
        c1.assignee = Some("phoenix".into());
        c1.project_name = Some("Phoenix Core".into());
        starters.push(c1);

        let mut c2 = KanbanCard::new(
            "card-sys-kanban",
            "Integrate End-to-End Kanban Plugin & Reactive Sync",
            crate::domain::CardStatus::InProgress,
        );
        c2.description = Some(
            "Expose unified board APIs, real-time board events, and seamless task movement.".into(),
        );
        c2.assignee = Some("coder".into());
        c2.project_name = Some("Workflow Automation".into());
        starters.push(c2);

        let mut c3 = KanbanCard::new(
            "card-sys-review",
            "Verify Architecture Parity & Multi-Agent Claims",
            crate::domain::CardStatus::Review,
        );
        c3.description = Some(
            "Conduct rigorous verification across frontend board, tasks, and company catalogs."
                .into(),
        );
        c3.assignee = Some("reviewer".into());
        c3.project_name = Some("Quality Assurance".into());
        starters.push(c3);

        let mut c4 = KanbanCard::new(
            "card-sys-backlog",
            "Expand Proactive Strategy Engine & Autonomous Loops",
            crate::domain::CardStatus::Backlog,
        );
        c4.description = Some(
            "Configure self-healing worker heartbeat loops and scheduled background routines."
                .into(),
        );
        c4.assignee = Some("researcher".into());
        c4.project_name = Some("Intelligence".into());
        starters.push(c4);

        for card in &starters {
            self.tasks.insert_task(&Self::row(board_id, card)).await?;
        }
        self.log_event(&BoardEvent::new(
            "board_seeded",
            "system",
            format!("Kanban board '{board_id}' initialized with starter cards"),
        ))
        .await?;
        Ok(())
    }

    /// The cards of a board, as the board shows them.
    async fn board_cards(&self, board_id: &str) -> Result<Vec<KanbanCard>> {
        let rows = self.tasks.list_tasks_by_board(board_id, 500).await?;
        Ok(rows.into_iter().map(Self::card).collect())
    }

    /// A task row, as a card.
    /// The card's rich data (dependencies, history, attachments, work
    /// sessions, time) as one JSON document inside the task row.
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
        }
    }

    /// A card, as a task row.
    fn row(board_id: &str, card: &KanbanCard) -> TaskRow {
        TaskRow {
            id: card.id.clone(),
            goal_id: String::new(),
            parent_id: None,
            title: card.title.clone(),
            description: card.description.clone(),
            role: None,
            state: card.status.to_state().to_string(),
            priority: card.priority.score(),
            acceptance: None,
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
            payload: Some(
                serde_json::json!({
                    "dependencies": card.dependencies,
                    "files": card.files,
                    "tests": card.tests,
                    "history": card.history,
                    "attachments": card.attachments,
                    "estimate_hours": card.estimate_hours,
                    "time_spent_seconds": card.time_spent_seconds,
                    "work_sessions": card.work_sessions,
                })
                .to_string(),
            ),
        }
    }

    async fn flush_events(&self, events: &[BoardEvent]) {
        if let Ok(serialized) = serde_json::to_string(events) {
            let _ = self.store.kv_set(Self::EVENTS_KEY, &serialized).await;
        }
    }

    fn wip_key(board_id: &str) -> String {
        format!("{}{board_id}", Self::WIP_KEY_PREFIX)
    }

    fn metrics_key(board_id: &str) -> String {
        format!("{}{board_id}", Self::METRICS_KEY_PREFIX)
    }

    fn recurring_key(board_id: &str) -> String {
        format!("{}{board_id}", Self::RECURRING_KEY_PREFIX)
    }
}

#[async_trait]
impl KanbanRepository for SurrealKanbanStore {
    async fn get_board(&self, board_id: &str) -> Result<KanbanBoard> {
        self.ensure_seed_cards(board_id).await?;
        let cards = self.board_cards(board_id).await?;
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
        self.ensure_seed_cards(board_id).await?;
        let cards = self.board_cards(board_id).await?;
        Ok(cards
            .into_iter()
            .filter(|card| {
                if let Some(state) = status {
                    if card.column_id != state && card.status.as_str() != state {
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
        Ok(self
            .tasks
            .get_task_by_record_id(card_id)
            .await?
            .map(Self::card))
    }

    async fn save_card(&self, board_id: &str, card: &KanbanCard) -> Result<()> {
        self.tasks.insert_task(&Self::row(board_id, card)).await
    }

    async fn delete_card(&self, card_id: &str) -> Result<()> {
        self.tasks.delete_task(card_id).await?;
        Ok(())
    }

    async fn wip_limits(
        &self,
        board_id: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        let raw = self
            .store
            .kv_get(&Self::wip_key(board_id))
            .await?;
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
        let serialized = serde_json::to_string(limits).map_err(|error| {
            phoenix_core::PhoenixError::Storage(error.to_string())
        })?;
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
        let raw = self
            .store
            .kv_get(&Self::metrics_key(board_id))
            .await?;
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
        let raw = self
            .store
            .kv_get(&Self::metrics_key(board_id))
            .await?;
        let mut all: Vec<crate::domain::MetricsSnapshot> = raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        all.push(snapshot.clone());
        if all.len() > Self::METRICS_HISTORY_CAP {
            let drop = all.len() - Self::METRICS_HISTORY_CAP;
            all.drain(0..drop);
        }
        let serialized = serde_json::to_string(&all).map_err(|error| {
            phoenix_core::PhoenixError::Storage(error.to_string())
        })?;
        self.store
            .kv_set(&Self::metrics_key(board_id), &serialized)
            .await?;
        Ok(())
    }

    async fn list_recurring(
        &self,
        board_id: &str,
    ) -> Result<Vec<crate::domain::RecurringCardDef>> {
        let raw = self
            .store
            .kv_get(&Self::recurring_key(board_id))
            .await?;
        Ok(raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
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
            if let Ok(Some(raw)) = self.store.kv_get(Self::EVENTS_KEY).await {
                if let Ok(persisted) = serde_json::from_str::<Vec<BoardEvent>>(&raw) {
                    *events = persisted;
                }
            }
        }
        events.insert(0, event.clone());
        if events.len() > 500 {
            events.truncate(500);
        }
        self.flush_events(&events).await;
        Ok(())
    }

    async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>> {
        let loaded = {
            let events = self.in_memory_events.read().await;
            if !events.is_empty() {
                Some(events.clone())
            } else {
                None
            }
        };
        let events = match loaded {
            Some(events) => events,
            None => self
                .store
                .kv_get(Self::EVENTS_KEY)
                .await
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<Vec<BoardEvent>>(&raw).ok())
                .unwrap_or_default(),
        };
        Ok(events.into_iter().take(limit).collect())
    }
}

/// The name a board is shown under.
///
/// A board is a scope, so its name follows the scope: the operator's own
/// board, a project's board, a company's board.
fn board_name(board_id: &str) -> String {
    if let Some(project) = board_id.strip_prefix("project:") {
        return format!("{project} board");
    }
    if let Some(company) = board_id.strip_prefix("company:") {
        return format!("{company} board");
    }
    "Phoenix Project Board".to_string()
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
}
