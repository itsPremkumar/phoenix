//! Kanban repository interface.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::domain::{BoardEvent, BoardMetrics, KanbanBoard, KanbanCard};

#[async_trait]
pub trait KanbanRepository: Send + Sync {
    /// Retrieve the default or scoped board.
    async fn get_board(&self, board_id: &str) -> Result<KanbanBoard>;

    /// List cards on a board with optional status or assignee filter.
    async fn list_cards(
        &self,
        board_id: &str,
        status: Option<&str>,
        assignee: Option<&str>,
    ) -> Result<Vec<KanbanCard>>;

    /// Get a single card by its ID.
    async fn get_card(&self, card_id: &str) -> Result<Option<KanbanCard>>;

    /// Save or create a card.
    async fn save_card(&self, board_id: &str, card: &KanbanCard) -> Result<()>;

    /// Delete a card by ID.
    async fn delete_card(&self, card_id: &str) -> Result<()>;

    /// Log a board activity event.
    async fn log_event(&self, event: &BoardEvent) -> Result<()>;

    /// List recent board events.
    async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>>;

    /// Compute board metrics.
    async fn get_metrics(&self, board_id: &str) -> Result<BoardMetrics> {
        let board = self.get_board(board_id).await?;
        Ok(board.metrics())
    }

    /// The board's column WIP limits, when the operator set any. A store
    /// without limits answers empty, so a test double needs no override.
    async fn wip_limits(
        &self,
        _board_id: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        Ok(Default::default())
    }

    /// Replace the board's column WIP limits. A `None`-free map deletes
    /// limits by omission: only the columns in the map carry limits.
    async fn save_wip_limits(
        &self,
        _board_id: &str,
        _limits: &std::collections::BTreeMap<String, usize>,
    ) -> Result<()> {
        Ok(())
    }

    /// The board's metrics history, oldest first. A store without history
    /// answers empty.
    async fn metrics_history(
        &self,
        _board_id: &str,
        _limit: usize,
    ) -> Result<Vec<crate::domain::MetricsSnapshot>> {
        Ok(Vec::new())
    }

    /// Append one metrics snapshot to the board's history.
    async fn record_metrics_snapshot(
        &self,
        _board_id: &str,
        _snapshot: &crate::domain::MetricsSnapshot,
    ) -> Result<()> {
        Ok(())
    }

    /// The board's recurring card definitions. A store without them answers
    /// empty, so a test double needs no override.
    async fn list_recurring(
        &self,
        _board_id: &str,
    ) -> Result<Vec<crate::domain::RecurringCardDef>> {
        Ok(Vec::new())
    }

    /// Replace the board's recurring definitions with this list.
    async fn save_recurring(
        &self,
        _board_id: &str,
        _defs: &[crate::domain::RecurringCardDef],
    ) -> Result<()> {
        Ok(())
    }
}
