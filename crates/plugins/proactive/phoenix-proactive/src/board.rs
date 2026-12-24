//! Board source contract for the proactive engine.
//!
//! Snapshot polling is the durable primitive: a consumer always reads the
//! whole board at once, so anything it missed while it was down is recovered
//! on the next read instead of being lost with an event. `KanbanService::subscribe`
//! (SSE) can later short-circuit a poll by waking it early, but the snapshot
//! stays authoritative.

use async_trait::async_trait;

#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use tokio::sync::Mutex;

/// One board card in the engine's provider-neutral shape.
///
/// This is a plain data projection: it carries what a proactive decision needs
/// (state, owner, priority, scope, blocking, progress) and no Kanban internals.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardCard {
    pub id: String,
    pub board_id: String,
    pub title: String,
    /// Wire name of the card's column state, for example `in_progress`.
    pub status: String,
    pub assignee: Option<String>,
    pub priority: String,
    pub project_id: Option<String>,
    pub company_id: Option<String>,
    pub dependencies: Vec<String>,
    pub deadline: Option<String>,
    pub blocked_reason: Option<String>,
    pub evidence: Option<String>,
    pub progress: Option<f64>,
    /// RFC 3339 timestamp.
    pub created_at: String,
    /// RFC 3339 timestamp.
    pub updated_at: String,
}

/// WIP limit of one board column; `None` means the column is unlimited.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColumnWip {
    pub column_id: String,
    pub limit: Option<u32>,
}

/// One complete read of a board: its cards plus the per-column WIP limits.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoardSnapshot {
    pub board_id: String,
    pub cards: Vec<BoardCard>,
    pub wip: Vec<ColumnWip>,
}

/// Read authority for one board.
///
/// Implementations map a concrete board store into [`BoardSnapshot`]; the
/// engine never talks to the store directly.
#[async_trait]
pub trait BoardSource: Send + Sync {
    /// Read the board's current cards and WIP limits.
    ///
    /// # Errors
    /// Returns the store's message when the board cannot be read.
    async fn snapshot(&self, board_id: &str) -> Result<BoardSnapshot, String>;

    /// The board that owns a project. Matches the Kanban store's naming so a
    /// project-scoped board is addressed identically on both sides.
    fn board_for_project(&self, project_id: &str) -> String {
        format!("project:{project_id}")
    }
}

/// Test double: a board source with fixed cards and an optional read failure.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct FakeBoardSource {
    cards: Arc<Mutex<Vec<BoardCard>>>,
    failure: Arc<Mutex<Option<String>>>,
}

#[cfg(test)]
impl FakeBoardSource {
    pub(crate) fn new(cards: Vec<BoardCard>) -> Self {
        Self {
            cards: Arc::new(Mutex::new(cards)),
            failure: Arc::new(Mutex::new(None)),
        }
    }

    /// A source whose every read fails with `reason`.
    pub(crate) fn failing(reason: impl Into<String>) -> Self {
        Self {
            cards: Arc::new(Mutex::new(Vec::new())),
            failure: Arc::new(Mutex::new(Some(reason.into()))),
        }
    }

    /// Replace the cards a successful read returns.
    pub(crate) async fn set_cards(&self, cards: Vec<BoardCard>) {
        *self.cards.lock().await = cards;
    }

    /// Make every later read fail with `reason` (or succeed again with `None`).
    pub(crate) async fn set_failure(&self, reason: Option<String>) {
        *self.failure.lock().await = reason;
    }
}

#[cfg(test)]
#[async_trait]
impl BoardSource for FakeBoardSource {
    async fn snapshot(&self, board_id: &str) -> Result<BoardSnapshot, String> {
        if let Some(reason) = self.failure.lock().await.clone() {
            return Err(reason);
        }
        Ok(BoardSnapshot {
            board_id: board_id.to_string(),
            cards: self.cards.lock().await.clone(),
            wip: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FakeBoardSource;

    fn sample_board_card(id: &str, status: &str) -> BoardCard {
        BoardCard {
            id: id.to_string(),
            board_id: "project:p1".to_string(),
            title: format!("Card {id}"),
            status: status.to_string(),
            assignee: Some("bot-a".to_string()),
            priority: "medium".to_string(),
            project_id: Some("p1".to_string()),
            company_id: None,
            dependencies: vec!["card-0".to_string()],
            deadline: None,
            blocked_reason: None,
            evidence: None,
            progress: Some(0.5),
            created_at: "2026-12-23T00:00:00+00:00".to_string(),
            updated_at: "2026-12-23T00:00:00+00:00".to_string(),
        }
    }

    #[tokio::test]
    async fn fake_source_returns_the_snapshot_it_was_given() {
        let card = sample_board_card("card-1", "doing");
        let source = FakeBoardSource::new(vec![card.clone()]);
        let snapshot = source.snapshot("project:p1").await.unwrap();
        assert_eq!(snapshot.board_id, "project:p1");
        assert_eq!(snapshot.cards, vec![card]);
        assert_eq!(source.board_for_project("p1"), "project:p1");
    }

    #[tokio::test]
    async fn fake_source_can_report_a_read_failure() {
        let source = FakeBoardSource::failing("store offline");
        assert_eq!(
            source.snapshot("default").await.unwrap_err(),
            "store offline"
        );
    }

    #[tokio::test]
    async fn fake_source_cards_can_be_replaced() {
        let source = FakeBoardSource::new(Vec::new());
        let card = sample_board_card("card-2", "ready");
        source.set_cards(vec![card.clone()]).await;
        let snapshot = source.snapshot("default").await.unwrap();
        assert_eq!(snapshot.cards, vec![card]);
    }
}
