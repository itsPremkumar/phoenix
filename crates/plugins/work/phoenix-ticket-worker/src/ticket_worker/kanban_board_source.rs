//! Kanban-backed [`BoardSource`].
//!
//! This is the plugin-boundary bridge between the proactive engine's
//! provider-neutral board contract and the Kanban service: one snapshot read
//! maps the board's cards and WIP limits into [`BoardSnapshot`]. Polling the
//! snapshot is the durable primitive; `KanbanService::subscribe` can later
//! wake a poller early, but the snapshot stays authoritative.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_kanban::{KanbanCard, KanbanService};
use phoenix_proactive::board::{BoardCard, BoardSnapshot, BoardSource, ColumnWip};

/// [`BoardSource`] over a [`KanbanService`].
pub struct KanbanBoardSource {
    kanban: Arc<KanbanService>,
}

impl KanbanBoardSource {
    pub fn new(kanban: Arc<KanbanService>) -> Self {
        Self { kanban }
    }
}

/// One WIP limit as the snapshot's `u32`, refusing to silently drop a limit
/// that does not fit instead of reporting the column as unlimited.
fn wip_limit(column_id: &str, limit: Option<usize>) -> Result<Option<u32>, String> {
    limit
        .map(|limit| {
            u32::try_from(limit).map_err(|_| {
                format!("WIP limit for column '{column_id}' ({limit}) does not fit in u32")
            })
        })
        .transpose()
}

fn map_card(board_id: &str, card: KanbanCard) -> BoardCard {
    BoardCard {
        id: card.id,
        board_id: board_id.to_string(),
        title: card.title,
        status: card.status.as_str().to_string(),
        assignee: card.assignee,
        priority: card.priority.as_str().to_string(),
        project_id: card.project_id,
        company_id: card.company_id,
        dependencies: card.dependencies,
        deadline: card.deadline,
        blocked_reason: card.blocked_reason,
        evidence: card.evidence,
        progress: card.progress,
        created_at: card.created_at.to_rfc3339(),
        updated_at: card.updated_at.to_rfc3339(),
    }
}

#[async_trait]
impl BoardSource for KanbanBoardSource {
    async fn snapshot(&self, board_id: &str) -> Result<BoardSnapshot, String> {
        // The board read comes first: an unreadable board fails the snapshot
        // instead of yielding a snapshot with silently missing columns.
        let board = self
            .kanban
            .get_board(board_id)
            .await
            .map_err(|error| error.to_string())?;
        let cards = self
            .kanban
            .list_cards(board_id, None, None)
            .await
            .map_err(|error| error.to_string())?;
        let limits = self
            .kanban
            .wip_limits(board_id)
            .await
            .map_err(|error| error.to_string())?;

        let mut wip: Vec<ColumnWip> = Vec::with_capacity(board.columns.len());
        for column in &board.columns {
            wip.push(ColumnWip {
                column_id: column.id.clone(),
                limit: wip_limit(&column.id, limits.get(&column.id).copied())?,
            });
        }
        // A limit may be configured for a status that is not a board column
        // (for example `ready`); the snapshot keeps it instead of losing it.
        for (column_id, limit) in &limits {
            if !wip.iter().any(|entry| entry.column_id == *column_id) {
                wip.push(ColumnWip {
                    column_id: column_id.clone(),
                    limit: wip_limit(column_id, Some(*limit))?,
                });
            }
        }

        Ok(BoardSnapshot {
            board_id: board_id.to_string(),
            cards: cards
                .into_iter()
                .map(|card| map_card(board_id, card))
                .collect(),
            wip,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ticket_worker::test_support::{test_kanban, test_kanban_with_repo};
    use phoenix_kanban::{CardPriority, CardStatus, KanbanCard, KanbanRepository};
    use phoenix_proactive::board::BoardSource;
    use std::collections::BTreeMap;
    use std::sync::atomic::Ordering;

    #[tokio::test]
    async fn maps_kanban_cards_and_column_wip_into_a_board_snapshot() {
        let kanban = test_kanban();
        kanban
            .create_card(
                "project:p1",
                "A card",
                None,
                Some(CardStatus::InProgress),
                Some("bot-a".to_string()),
                None,
                "operator",
            )
            .await
            .unwrap();
        let source = KanbanBoardSource::new(kanban);
        let snapshot = source.snapshot("project:p1").await.unwrap();
        assert_eq!(snapshot.board_id, "project:p1");
        assert_eq!(snapshot.cards.len(), 1);
        assert_eq!(snapshot.cards[0].status, "in_progress");
        assert_eq!(snapshot.cards[0].assignee.as_deref(), Some("bot-a"));
        assert!(
            !snapshot.wip.is_empty(),
            "every board column is reported even without a limit"
        );
    }

    #[tokio::test]
    async fn maps_every_card_field_into_the_snapshot_card() {
        let (kanban, repo) = test_kanban_with_repo();
        let mut card = KanbanCard::new("card-1", "Full card", CardStatus::Blocked)
            .with_assignee("bot-a")
            .with_priority(CardPriority::High);
        card.project_id = Some("p1".to_string());
        card.company_id = Some("c1".to_string());
        card.dependencies = vec!["card-0".to_string()];
        card.deadline = Some("2027-01-01".to_string());
        card.blocked_reason = Some("waiting on upstream".to_string());
        card.evidence = Some("{\"passed\":false}".to_string());
        card.progress = Some(0.4);
        repo.save_card("project:p1", &card).await.unwrap();

        let source = KanbanBoardSource::new(kanban);
        let snapshot = source.snapshot("project:p1").await.unwrap();
        let mapped = &snapshot.cards[0];
        assert_eq!(mapped.id, "card-1");
        assert_eq!(mapped.board_id, "project:p1");
        assert_eq!(mapped.title, "Full card");
        assert_eq!(mapped.status, "blocked");
        assert_eq!(mapped.assignee.as_deref(), Some("bot-a"));
        assert_eq!(mapped.priority, "high");
        assert_eq!(mapped.project_id.as_deref(), Some("p1"));
        assert_eq!(mapped.company_id.as_deref(), Some("c1"));
        assert_eq!(mapped.dependencies, vec!["card-0"]);
        assert_eq!(mapped.deadline.as_deref(), Some("2027-01-01"));
        assert_eq!(
            mapped.blocked_reason.as_deref(),
            Some("waiting on upstream")
        );
        assert_eq!(mapped.evidence.as_deref(), Some("{\"passed\":false}"));
        assert_eq!(mapped.progress, Some(0.4));
        assert_eq!(mapped.created_at, card.created_at.to_rfc3339());
        assert_eq!(mapped.updated_at, card.updated_at.to_rfc3339());
    }

    #[tokio::test]
    async fn reports_configured_wip_limits_per_column() {
        let kanban = test_kanban();
        kanban
            .set_wip_limits(
                "project:p1",
                BTreeMap::from([("in_progress".to_string(), 3), ("ready".to_string(), 2)]),
                "operator",
            )
            .await
            .unwrap();
        let source = KanbanBoardSource::new(kanban);
        let snapshot = source.snapshot("project:p1").await.unwrap();
        let limit = |column: &str| {
            snapshot
                .wip
                .iter()
                .find(|entry| entry.column_id == column)
                .map(|entry| entry.limit)
        };
        assert_eq!(limit("in_progress"), Some(Some(3)));
        assert_eq!(
            limit("done"),
            Some(None),
            "a column without a limit is still reported"
        );
        assert_eq!(
            limit("ready"),
            Some(Some(2)),
            "a limit for a column outside the default set is kept"
        );
    }

    #[tokio::test]
    async fn surfaces_a_board_read_failure_as_a_snapshot_error() {
        let (kanban, repo) = test_kanban_with_repo();
        repo.fail_board_reads.store(true, Ordering::Relaxed);
        let source = KanbanBoardSource::new(kanban);
        let error = source.snapshot("project:p1").await.unwrap_err();
        assert!(
            error.contains("board store offline"),
            "unexpected error: {error}"
        );
    }
}
