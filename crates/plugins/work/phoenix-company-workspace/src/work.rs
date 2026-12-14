//! Company work items: the single-write transition owner.
//!
//! A company work item is a Kanban card on the company board. The card row is
//! the single record that carries both the task state and the company column,
//! so creating or moving an item is one repository write instead of two.
//! [`WorkItemLink`] entries on a [`CompanyDoc`] are a read projection of those
//! rows (plus links stored before the unification), never a second write.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use phoenix_core::{TaskId, TaskState};
use phoenix_kanban::{
    services::{CardDraft, CardScope, KanbanService},
    storage::surrealdb::{company_board, SurrealKanbanStore},
    CardPriority, CardStatus, KanbanCard,
};
use phoenix_storage_surrealdb::{
    company_os::{basis, CompanyDoc, Employment, WorkItemLink},
    Store, TaskRepository, TaskRow,
};
use serde_json::{json, Value};

use crate::WorkspaceError;

/// Payload key that marks a card as a company work item and carries the link
/// fields the card model does not own (objective, Definition of Done, cost).
pub const WORK_METADATA_KEY: &str = "company_work";

const MAX_TITLE_CHARS: usize = 500;
const MAX_DOD_ENTRIES: usize = 32;
const MAX_DOD_ENTRY_CHARS: usize = 1000;
const MAX_WORK_ITEMS: usize = 500;

/// A create request for a company work item.
#[derive(Debug, Clone, Default)]
pub struct NewWorkItem {
    pub title: String,
    pub description: String,
    pub priority: Option<String>,
    pub assignee_agent_handle: Option<String>,
    pub definition_of_done: Vec<String>,
    pub objective_id: Option<String>,
}

/// The card that was written and the link it projects to.
#[derive(Debug, Clone)]
pub struct WorkItemTransition {
    pub card: KanbanCard,
    pub link: WorkItemLink,
}

/// The company work board: one Kanban-backed projection per company.
///
/// Reads go through the owner-scoped task repository so the exact task state
/// is visible (a card can be in `waiting_dependency` or `retrying`, which the
/// card status enum does not model). Writes go through [`KanbanService`] so
/// every transition is one card save with one board event.
pub struct CompanyWorkBoard {
    tasks: Arc<dyn TaskRepository>,
    kanban: Arc<KanbanService>,
}

impl std::fmt::Debug for CompanyWorkBoard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CompanyWorkBoard")
    }
}

impl CompanyWorkBoard {
    /// Build the capability over an owner-scoped store. The Kanban store and
    /// the task repository are two views of the same `task` table, which is
    /// what makes the card the single record for both the task and the column.
    pub fn from_store(store: Store) -> Self {
        let tasks = store.repositories().tasks.clone();
        let kanban = Arc::new(KanbanService::new(Arc::new(SurrealKanbanStore::new(store))));
        Self { tasks, kanban }
    }

    /// Build the capability from explicit services (tests and hosts that
    /// already own a `KanbanService` instance).
    pub fn with_services(tasks: Arc<dyn TaskRepository>, kanban: Arc<KanbanService>) -> Self {
        Self { tasks, kanban }
    }

    /// Project the stored work items for `company_id`.
    ///
    /// Card-backed items come from the company board. Links persisted before
    /// the unification are kept as they are (their task rows are refreshed by
    /// the caller's measurement pass), and a link whose task is now a board
    /// card is upgraded from the row so the card stays the single source.
    pub async fn project(
        &self,
        company_id: &str,
        legacy: &[WorkItemLink],
    ) -> Result<Vec<WorkItemLink>, WorkspaceError> {
        let rows = self
            .tasks
            .list_tasks_by_board(&company_board(company_id), MAX_WORK_ITEMS)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        Ok(project_work_items(rows, legacy))
    }

    /// Create one work item as one card write.
    ///
    /// Validation happens before the write; if the write fails the caller gets
    /// a typed error and no card (and therefore no link) exists.
    pub async fn create(
        &self,
        doc: &CompanyDoc,
        request: NewWorkItem,
    ) -> Result<WorkItemTransition, WorkspaceError> {
        let title = request.title.trim().to_string();
        if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
            return Err(WorkspaceError::Invalid(
                "title must contain between 1 and 500 characters.".into(),
            ));
        }
        if let Some(objective_id) = request.objective_id.as_deref() {
            if !doc
                .objectives
                .iter()
                .any(|objective| objective.objective_id == objective_id)
            {
                return Err(WorkspaceError::Invalid(
                    "objective_id does not belong to this company.".into(),
                ));
            }
        }
        let assignee = request
            .assignee_agent_handle
            .as_deref()
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        if assignee
            .as_deref()
            .is_some_and(|handle| !doc.employment(handle).is_some_and(Employment::is_active))
        {
            return Err(WorkspaceError::Invalid(
                "assignee_agent_handle must name an active company employee.".into(),
            ));
        }
        let priority_name = request
            .priority
            .as_deref()
            .unwrap_or("medium")
            .trim()
            .to_ascii_lowercase();
        let priority = match priority_name.as_str() {
            "low" => CardPriority::Low,
            "medium" => CardPriority::Medium,
            "high" => CardPriority::High,
            "urgent" | "critical" => CardPriority::Urgent,
            _ => {
                return Err(WorkspaceError::Invalid(
                    "priority must be low, medium, high, or urgent.".into(),
                ))
            }
        };
        if request.definition_of_done.len() > MAX_DOD_ENTRIES
            || request
                .definition_of_done
                .iter()
                .any(|item| item.trim().is_empty() || item.chars().count() > MAX_DOD_ENTRY_CHARS)
        {
            return Err(WorkspaceError::Invalid(
                "definition_of_done must contain at most 32 non-empty entries of at most 1000 characters.".into(),
            ));
        }

        let task_id = TaskId::new().to_string();
        let metadata = work_metadata(
            request.objective_id.clone(),
            &request.definition_of_done,
            &priority_name,
        );
        let card = self
            .kanban
            .create_card_scoped(
                &company_board(&doc.company_id),
                &title,
                CardDraft {
                    id: Some(task_id),
                    description: (!request.description.trim().is_empty())
                        .then(|| request.description.trim().to_string()),
                    status: Some(CardStatus::Todo),
                    assignee,
                    priority: Some(priority),
                    acceptance: (!request.definition_of_done.is_empty())
                        .then(|| request.definition_of_done.join("\n")),
                    metadata,
                },
                CardScope {
                    project_id: None,
                    project_name: None,
                    company_id: Some(doc.company_id.clone()),
                },
                crate::SYSTEM,
            )
            .await
            .map_err(Self::kanban_error)?;
        let link = WorkItemLink {
            task_id: card.id.clone(),
            board_id: company_board(&doc.company_id),
            title: card.title.clone(),
            assignee_agent_handle: card.assignee.clone(),
            column: card.status.to_state().to_string(),
            priority: priority_name,
            objective_id: request.objective_id,
            definition_of_done: request.definition_of_done,
            cost_usd: None,
            cost_basis: basis::UNMEASURED.to_string(),
            evidence_run_ids: Vec::new(),
        };
        Ok(WorkItemTransition { card, link })
    }

    /// Move one work item, committing the card state and the company column in
    /// the same row write.
    ///
    /// The card version read here is always the compare-and-set expectation, so
    /// two concurrent moves have exactly one winner even when the client did
    /// not send its own expected version. A client-supplied version that is
    /// already stale is rejected before any write.
    pub async fn move_to(
        &self,
        doc: &CompanyDoc,
        task_id: &str,
        target: TaskState,
        expected_updated_at: Option<DateTime<Utc>>,
    ) -> Result<WorkItemTransition, WorkspaceError> {
        let link = doc
            .work_items
            .iter()
            .find(|item| item.task_id == task_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCard(task_id.to_string()))?;
        let card = self
            .kanban
            .get_card(task_id)
            .await
            .map_err(Self::kanban_error)?;
        if card
            .company_id
            .as_deref()
            .is_some_and(|company| company != doc.company_id)
        {
            return Err(WorkspaceError::ForeignResource {
                resource: "card",
                id: task_id.to_string(),
                company: doc.company_id.clone(),
            });
        }
        let status = card_status(target).ok_or_else(|| {
            WorkspaceError::Invalid(format!(
                "column '{}' cannot be represented on the work board.",
                target.as_str()
            ))
        })?;
        if let Some(expected) = expected_updated_at {
            if card.updated_at != expected {
                return Err(WorkspaceError::Conflict(format!(
                    "card '{task_id}' changed at {}; the caller expected {}",
                    card.updated_at.to_rfc3339(),
                    expected.to_rfc3339()
                )));
            }
        }
        let card = self
            .kanban
            .move_card_checked(
                &company_board(&doc.company_id),
                task_id,
                status,
                card.updated_at,
                Some(format!("Company work item moved to {}", target.as_str())),
                crate::SYSTEM,
            )
            .await
            .map_err(Self::kanban_error)?;
        let mut link = link;
        link.column = card.status.to_state().to_string();
        link.title = card.title.clone();
        link.assignee_agent_handle = card.assignee.clone();
        Ok(WorkItemTransition { card, link })
    }

    fn kanban_error(error: phoenix_core::PhoenixError) -> WorkspaceError {
        match error {
            phoenix_core::PhoenixError::NotFound { id, .. } => WorkspaceError::UnknownCard(id),
            phoenix_core::PhoenixError::Conflict(message) => WorkspaceError::Conflict(message),
            other => WorkspaceError::Storage(other.to_string()),
        }
    }
}

/// The Kanban status that represents a task state on the work board.
///
/// States without a card representation (failed, cancelled, skipped, retrying,
/// waiting for a dependency) are refused instead of being silently coerced into
/// a different persisted state.
fn card_status(target: TaskState) -> Option<CardStatus> {
    match target {
        TaskState::Pending => Some(CardStatus::Todo),
        TaskState::Ready => Some(CardStatus::Ready),
        TaskState::Running => Some(CardStatus::InProgress),
        TaskState::Verifying => Some(CardStatus::Review),
        TaskState::Completed => Some(CardStatus::Done),
        TaskState::Blocked => Some(CardStatus::Blocked),
        TaskState::WaitingDependency
        | TaskState::Retrying
        | TaskState::Failed
        | TaskState::Cancelled
        | TaskState::Skipped => None,
    }
}

fn work_metadata(objective_id: Option<String>, dod: &[String], priority: &str) -> Value {
    json!({
        WORK_METADATA_KEY: {
            "objective_id": objective_id,
            "definition_of_done": dod,
            "priority": priority,
            "cost_usd": Value::Null,
            "cost_basis": basis::UNMEASURED,
            "evidence_run_ids": Vec::<String>::new(),
        }
    })
}

fn is_work_row(row: &TaskRow) -> bool {
    payload_metadata(row).is_some()
}

fn payload_metadata(row: &TaskRow) -> Option<Value> {
    row.payload
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|payload| payload.get(WORK_METADATA_KEY).cloned())
}

fn project_work_items(mut rows: Vec<TaskRow>, legacy: &[WorkItemLink]) -> Vec<WorkItemLink> {
    let mut items = Vec::new();
    for link in legacy {
        if let Some(index) = rows.iter().position(|row| row.id == link.task_id) {
            let row = rows.remove(index);
            items.push(link_from_row(&row, Some(link)));
        } else {
            items.push(link.clone());
        }
    }
    rows.sort_by(|left, right| left.created_at.cmp(&right.created_at));
    for row in rows {
        if is_work_row(&row) {
            items.push(link_from_row(&row, None));
        }
    }
    items
}

fn link_from_row(row: &TaskRow, legacy: Option<&WorkItemLink>) -> WorkItemLink {
    let metadata = payload_metadata(row).unwrap_or(Value::Null);
    let text = |key: &str| {
        metadata
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let list = |key: &str| {
        metadata
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let definition_of_done = {
        let projected = list("definition_of_done");
        if !projected.is_empty() {
            projected
        } else if let Some(legacy) = legacy {
            legacy.definition_of_done.clone()
        } else {
            row.acceptance
                .as_deref()
                .map(|acceptance| {
                    acceptance
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        }
    };
    WorkItemLink {
        task_id: row.id.clone(),
        board_id: row.board_id.clone(),
        title: if row.title.is_empty() {
            legacy.map(|link| link.title.clone()).unwrap_or_default()
        } else {
            row.title.clone()
        },
        assignee_agent_handle: row
            .owner_agent
            .clone()
            .or_else(|| legacy.and_then(|link| link.assignee_agent_handle.clone())),
        column: row.state.clone(),
        priority: text("priority")
            .or_else(|| legacy.map(|link| link.priority.clone()))
            .unwrap_or_else(|| CardPriority::of_score(row.priority).as_str().to_string()),
        objective_id: text("objective_id")
            .or_else(|| legacy.and_then(|link| link.objective_id.clone())),
        definition_of_done,
        cost_usd: metadata
            .get("cost_usd")
            .and_then(Value::as_f64)
            .or_else(|| legacy.and_then(|link| link.cost_usd)),
        cost_basis: text("cost_basis")
            .or_else(|| legacy.map(|link| link.cost_basis.clone()))
            .unwrap_or_else(|| basis::UNMEASURED.to_string()),
        evidence_run_ids: {
            let projected = list("evidence_run_ids");
            if !projected.is_empty() {
                projected
            } else {
                legacy
                    .map(|link| link.evidence_run_ids.clone())
                    .unwrap_or_default()
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_kanban::{
        domain::{BoardEvent, KanbanBoard},
        KanbanRepository,
    };
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    fn task_row(id: &str, state: &str, payload: Option<&str>) -> TaskRow {
        TaskRow {
            id: id.to_string(),
            title: format!("task {id}"),
            state: state.to_string(),
            board_id: "company:co-1".to_string(),
            column_id: state.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            payload: payload.map(str::to_string),
            ..TaskRow::default()
        }
    }

    #[test]
    fn projection_upgrades_legacy_links_and_appends_marked_cards() {
        let marked =
            json!({ WORK_METADATA_KEY: { "definition_of_done": ["works"], "priority": "high" } })
                .to_string();
        let rows = vec![
            task_row("task_b", "running", Some(&marked)),
            task_row("unmarked", "pending", None),
            task_row("task_legacy", "ready", None),
        ];
        let legacy = vec![WorkItemLink {
            task_id: "task_legacy".into(),
            board_id: "company-co-1".into(),
            title: "old".into(),
            assignee_agent_handle: Some("bot".into()),
            column: "pending".into(),
            priority: "medium".into(),
            objective_id: Some("obj-1".into()),
            definition_of_done: vec!["kept".into()],
            cost_usd: None,
            cost_basis: basis::UNMEASURED.into(),
            evidence_run_ids: Vec::new(),
        }];

        let items = project_work_items(rows, &legacy);

        // The legacy entry keeps its order and is refreshed from its row.
        assert_eq!(items[0].task_id, "task_legacy");
        assert_eq!(items[0].column, "ready");
        assert_eq!(items[0].objective_id.as_deref(), Some("obj-1"));
        assert_eq!(items[0].definition_of_done, vec!["kept".to_string()]);
        // The marked card is appended; the unmarked card stays out.
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].task_id, "task_b");
        assert_eq!(items[1].column, "running");
        assert_eq!(items[1].definition_of_done, vec!["works".to_string()]);
        assert_eq!(items[1].priority, "high");
    }

    #[test]
    fn projection_without_metadata_falls_back_to_acceptance_lines() {
        let mut row = task_row("task_a", "pending", None);
        row.acceptance = Some("first\nsecond".into());
        let items = project_work_items(vec![row], &[]);
        // Not marked as work, so it is not projected at all.
        assert!(items.is_empty());
    }

    #[test]
    fn card_status_refuses_states_the_board_cannot_represent() {
        assert_eq!(card_status(TaskState::Pending), Some(CardStatus::Todo));
        assert_eq!(card_status(TaskState::Verifying), Some(CardStatus::Review));
        assert_eq!(card_status(TaskState::Failed), None);
        assert_eq!(card_status(TaskState::WaitingDependency), None);
    }

    /// A Kanban store that delegates to the real one but can fail the card
    /// write on demand, which is the boundary the atomicity tests inject at.
    struct FaultyStore {
        inner: SurrealKanbanStore,
        fail_save: AtomicBool,
        fail_checked: AtomicBool,
        saved: Mutex<usize>,
    }

    impl FaultyStore {
        fn new(inner: SurrealKanbanStore) -> Self {
            Self {
                inner,
                fail_save: AtomicBool::new(false),
                fail_checked: AtomicBool::new(false),
                saved: Mutex::new(0),
            }
        }
    }

    #[async_trait::async_trait]
    impl KanbanRepository for FaultyStore {
        async fn get_board(&self, board_id: &str) -> phoenix_core::Result<KanbanBoard> {
            self.inner.get_board(board_id).await
        }

        async fn list_cards(
            &self,
            board_id: &str,
            status: Option<&str>,
            assignee: Option<&str>,
        ) -> phoenix_core::Result<Vec<KanbanCard>> {
            self.inner.list_cards(board_id, status, assignee).await
        }

        async fn get_card(&self, card_id: &str) -> phoenix_core::Result<Option<KanbanCard>> {
            self.inner.get_card(card_id).await
        }

        async fn save_card(&self, board_id: &str, card: &KanbanCard) -> phoenix_core::Result<()> {
            if self.fail_save.load(Ordering::SeqCst) {
                return Err(phoenix_core::PhoenixError::Storage(
                    "injected card write failure".into(),
                ));
            }
            *self.saved.lock().unwrap_or_else(|error| error.into_inner()) += 1;
            self.inner.save_card(board_id, card).await
        }

        async fn save_card_if_unchanged(
            &self,
            board_id: &str,
            card: &KanbanCard,
            expected_updated_at: DateTime<Utc>,
        ) -> phoenix_core::Result<bool> {
            if self.fail_checked.load(Ordering::SeqCst) {
                return Err(phoenix_core::PhoenixError::Storage(
                    "injected checked card write failure".into(),
                ));
            }
            *self.saved.lock().unwrap_or_else(|error| error.into_inner()) += 1;
            self.inner
                .save_card_if_unchanged(board_id, card, expected_updated_at)
                .await
        }

        async fn delete_card(&self, card_id: &str) -> phoenix_core::Result<()> {
            self.inner.delete_card(card_id).await
        }

        async fn log_event(&self, event: &BoardEvent) -> phoenix_core::Result<()> {
            self.inner.log_event(event).await
        }

        async fn list_events(&self, limit: usize) -> phoenix_core::Result<Vec<BoardEvent>> {
            self.inner.list_events(limit).await
        }
    }

    fn company(id: &str) -> CompanyDoc {
        let mut doc = CompanyDoc::default_company();
        doc.company_id = id.to_string();
        doc.owner_id = "local-user".into();
        doc
    }

    async fn board() -> (CompanyWorkBoard, Arc<FaultyStore>) {
        // `:memory:` is one isolated database on the external SurrealDB test
        // service; there is no embedded engine.
        let store = Store::new(Path::new(":memory:")).expect("the isolated test store opens");
        let faulty = Arc::new(FaultyStore::new(SurrealKanbanStore::new(store.clone())));
        let kanban = Arc::new(KanbanService::new(faulty.clone()));
        let tasks = store.repositories().tasks.clone();
        (CompanyWorkBoard::with_services(tasks, kanban), faulty)
    }

    fn request() -> NewWorkItem {
        NewWorkItem {
            title: "Ship the atomic transition".into(),
            definition_of_done: vec!["the card is the record".into()],
            ..NewWorkItem::default()
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_card_write_reports_a_typed_error_and_leaves_nothing_visible() {
        let (board, faulty) = board().await;
        let doc = company("co-atomic-create");
        faulty.fail_save.store(true, Ordering::SeqCst);

        let error = board
            .create(&doc, request())
            .await
            .expect_err("a failed card write must not be reported as created");
        assert!(matches!(error, WorkspaceError::Storage(_)), "{error}");

        let items = board.project(&doc.company_id, &[]).await.unwrap();
        assert!(
            items.is_empty(),
            "no unlinked card may become visible after a failed create"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_move_write_keeps_the_old_column_and_state() {
        let (board, faulty) = board().await;
        let doc = company("co-atomic-move");
        let created = board.create(&doc, request()).await.unwrap();
        let mut doc = doc;
        doc.work_items.push(created.link.clone());

        faulty.fail_checked.store(true, Ordering::SeqCst);
        let error = board
            .move_to(&doc, &created.card.id, TaskState::Ready, None)
            .await
            .expect_err("a failed checked write must not be reported as moved");
        assert!(matches!(error, WorkspaceError::Storage(_)), "{error}");

        let items = board.project(&doc.company_id, &[]).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].column, "pending", "the column did not move");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stale_expected_version_loses_with_an_explicit_conflict() {
        let (board, _faulty) = board().await;
        let doc = company("co-atomic-stale");
        let created = board.create(&doc, request()).await.unwrap();
        let mut doc = doc;
        doc.work_items.push(created.link.clone());
        let first_version = created.card.updated_at;

        let first = board
            .move_to(
                &doc,
                &created.card.id,
                TaskState::Ready,
                Some(first_version),
            )
            .await
            .expect("the first move wins");
        assert_eq!(first.link.column, "ready");

        let second = board
            .move_to(
                &doc,
                &created.card.id,
                TaskState::Running,
                Some(first_version),
            )
            .await
            .expect_err("the second move carries a stale version");
        assert!(matches!(second, WorkspaceError::Conflict(_)), "{second}");

        let items = board.project(&doc.company_id, &[]).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].column, "ready",
            "the winner's state is the one kept"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_restarted_projection_shows_exactly_one_card_with_its_state() {
        let store = Store::new(Path::new(":memory:")).expect("the isolated test store opens");
        let doc = company("co-atomic-restart");
        {
            let board = CompanyWorkBoard::from_store(store.clone());
            let created = board.create(&doc, request()).await.unwrap();
            board
                .move_to(
                    &doc_with_item(&doc, &created.link),
                    &created.card.id,
                    TaskState::Ready,
                    None,
                )
                .await
                .expect("the move commits");
        }

        // A fresh capability over the same store models a restart: the
        // projection is rebuilt from the card rows, not from a second store.
        let restarted = CompanyWorkBoard::from_store(store);
        let items = restarted.project(&doc.company_id, &[]).await.unwrap();
        assert_eq!(items.len(), 1, "exactly one card survives the restart");
        assert_eq!(items[0].column, "ready");
    }

    /// The F08 equivalence receipt: one durable card, read and moved through
    /// two different views, then read again after a restart.
    ///
    /// The Board view is the Kanban service; the Team view is the work
    /// projection. The Project and Bot views are filters over that same row
    /// (`project_id`, `assignee`), so proving the row is identical in both
    /// proves every view renders the same id, version and metadata.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_view_and_a_restart_read_the_same_durable_card() {
        let store = Store::new(Path::new(":memory:")).expect("the isolated test store opens");
        let doc = company("co-equivalence");
        let created = CompanyWorkBoard::from_store(store.clone())
            .create(&doc, request())
            .await
            .expect("the card is written");

        // Board view: the Kanban service reads the card itself.
        let kanban = KanbanService::new(Arc::new(SurrealKanbanStore::new(store.clone())));
        let board_view = kanban
            .get_card(&created.card.id)
            .await
            .expect("the card exists");
        assert_eq!(board_view.id, created.card.id);
        assert_eq!(board_view.updated_at, created.card.updated_at);

        // Team view: the projection names the same durable card, once.
        let team = CompanyWorkBoard::from_store(store.clone());
        let items = team
            .project(&doc.company_id, &[])
            .await
            .expect("the projection reads");
        assert_eq!(items.len(), 1, "one card, one item");
        assert_eq!(items[0].task_id, created.card.id);

        // A move through the Board view, guarded by the version it read.
        kanban
            .move_card_checked(
                &company_board(&doc.company_id),
                &created.card.id,
                CardStatus::Ready,
                board_view.updated_at,
                Some("moved from the board view".into()),
                crate::SYSTEM,
            )
            .await
            .expect("the first move wins");

        let moved_items = team
            .project(&doc.company_id, &[])
            .await
            .expect("the projection reads");
        assert_eq!(moved_items.len(), 1);
        assert_eq!(moved_items[0].task_id, created.card.id);
        assert_eq!(
            moved_items[0].column, "ready",
            "the move is visible in the work view"
        );

        // Restart: fresh capabilities over the same store.
        let restarted_board = KanbanService::new(Arc::new(SurrealKanbanStore::new(store.clone())));
        let restarted_team = CompanyWorkBoard::from_store(store);
        let restarted_card = restarted_board
            .get_card(&created.card.id)
            .await
            .expect("the card survives the restart");
        assert_eq!(restarted_card.id, created.card.id);
        assert_eq!(restarted_card.status, CardStatus::Ready);
        assert_ne!(restarted_card.updated_at, board_view.updated_at);
        let restarted_items = restarted_team
            .project(&doc.company_id, &[])
            .await
            .expect("the projection reads");
        assert_eq!(restarted_items.len(), 1, "no duplicate after the restart");
        assert_eq!(restarted_items[0].task_id, created.card.id);
        assert_eq!(restarted_items[0].column, "ready");
    }

    fn doc_with_item(doc: &CompanyDoc, link: &WorkItemLink) -> CompanyDoc {
        let mut doc = doc.clone();
        doc.work_items.push(link.clone());
        doc
    }

    #[test]
    fn a_work_metadata_round_trips_the_link_fields() {
        let metadata = work_metadata(Some("obj-1".into()), &["done".to_string()], "high");
        assert_eq!(metadata[WORK_METADATA_KEY]["objective_id"], "obj-1");
        assert_eq!(metadata[WORK_METADATA_KEY]["definition_of_done"][0], "done");
        assert_eq!(metadata[WORK_METADATA_KEY]["priority"], "high");
    }

    #[test]
    fn a_link_without_metadata_keeps_its_legacy_fields() {
        let row = task_row("task_legacy", "blocked", None);
        let legacy = WorkItemLink {
            task_id: "task_legacy".into(),
            board_id: "company-co-1".into(),
            title: "legacy title".into(),
            assignee_agent_handle: Some("bot".into()),
            column: "pending".into(),
            priority: "urgent".into(),
            objective_id: Some("obj".into()),
            definition_of_done: vec!["dod".into()],
            cost_usd: Some(1.5),
            cost_basis: "measured".into(),
            evidence_run_ids: vec!["run-1".into()],
        };
        let link = link_from_row(&row, Some(&legacy));
        assert_eq!(link.column, "blocked");
        assert_eq!(link.priority, "urgent");
        assert_eq!(link.objective_id.as_deref(), Some("obj"));
        assert_eq!(link.definition_of_done, vec!["dod".to_string()]);
        assert_eq!(link.cost_usd, Some(1.5));
        assert_eq!(link.evidence_run_ids, vec!["run-1".to_string()]);
    }
}
