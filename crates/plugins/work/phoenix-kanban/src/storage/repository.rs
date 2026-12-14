use async_trait::async_trait;
use phoenix_core::Result;

use crate::domain::{BoardEvent, BoardMetrics, KanbanBoard, KanbanCard};

#[async_trait]
pub trait KanbanRepository: Send + Sync {
    async fn get_board(&self, board_id: &str) -> Result<KanbanBoard>;

    async fn list_cards(
        &self,
        board_id: &str,
        status: Option<&str>,
        assignee: Option<&str>,
    ) -> Result<Vec<KanbanCard>>;

    async fn get_card(&self, card_id: &str) -> Result<Option<KanbanCard>>;

    async fn save_card(&self, board_id: &str, card: &KanbanCard) -> Result<()>;

    /// Save a card only if the stored record still carries
    /// `expected_updated_at`.
    ///
    /// Returns `Ok(true)` when the write happened and `Ok(false)` when another
    /// writer already changed the card (the caller must report a conflict and
    /// re-read). Stores without compare-and-set support refuse instead of
    /// silently performing an unchecked write.
    async fn save_card_if_unchanged(
        &self,
        _board_id: &str,
        _card: &KanbanCard,
        _expected_updated_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "this card store does not support compare-and-set writes".into(),
        ))
    }

    async fn delete_card(&self, card_id: &str) -> Result<()>;

    async fn log_event(&self, event: &BoardEvent) -> Result<()>;

    async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>>;

    async fn get_metrics(&self, board_id: &str) -> Result<BoardMetrics> {
        let board = self.get_board(board_id).await?;
        Ok(board.metrics())
    }

    async fn wip_limits(
        &self,
        _board_id: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        Ok(Default::default())
    }

    async fn save_wip_limits(
        &self,
        _board_id: &str,
        _limits: &std::collections::BTreeMap<String, usize>,
    ) -> Result<()> {
        Ok(())
    }

    async fn metrics_history(
        &self,
        _board_id: &str,
        _limit: usize,
    ) -> Result<Vec<crate::domain::MetricsSnapshot>> {
        Ok(Vec::new())
    }

    async fn record_metrics_snapshot(
        &self,
        _board_id: &str,
        _snapshot: &crate::domain::MetricsSnapshot,
    ) -> Result<()> {
        Ok(())
    }

    async fn list_recurring(
        &self,
        _board_id: &str,
    ) -> Result<Vec<crate::domain::RecurringCardDef>> {
        Ok(Vec::new())
    }

    async fn save_recurring(
        &self,
        _board_id: &str,
        _defs: &[crate::domain::RecurringCardDef],
    ) -> Result<()> {
        Ok(())
    }
}
