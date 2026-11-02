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
}
