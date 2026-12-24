//! Shared in-memory Kanban repository for ticket-worker unit tests.
//!
//! It mirrors the subset of `KanbanRepository` the worker and board-source
//! tests exercise: cards keyed by `(board, card id)`, a logged event trail,
//! WIP limits, and switchable read/write failures.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result as PhoenixResult};
use phoenix_kanban::{BoardEvent, KanbanBoard, KanbanCard, KanbanRepository, KanbanService};

#[derive(Default)]
pub(crate) struct InMemoryKanbanRepo {
    pub(crate) cards: Mutex<HashMap<(String, String), KanbanCard>>,
    pub(crate) events: Mutex<Vec<BoardEvent>>,
    pub(crate) wip: Mutex<BTreeMap<String, usize>>,
    pub(crate) refuse_verified_evidence: AtomicBool,
    pub(crate) fail_board_reads: AtomicBool,
}

#[async_trait]
impl KanbanRepository for InMemoryKanbanRepo {
    async fn get_board(&self, board_id: &str) -> PhoenixResult<KanbanBoard> {
        if self.fail_board_reads.load(Ordering::Relaxed) {
            return Err(PhoenixError::Unavailable("board store offline".into()));
        }
        let mut board = KanbanBoard::new(board_id, format!("Board {board_id}"));
        let map = self.cards.lock().unwrap();
        board.cards = map
            .iter()
            .filter(|((b, _), _)| b == board_id)
            .map(|(_, card)| card.clone())
            .collect();
        Ok(board)
    }

    async fn list_cards(
        &self,
        board_id: &str,
        status: Option<&str>,
        assignee: Option<&str>,
    ) -> PhoenixResult<Vec<KanbanCard>> {
        let map = self.cards.lock().unwrap();
        let mut out: Vec<KanbanCard> = map
            .iter()
            .filter(|((b, _), card)| {
                if b != board_id {
                    return false;
                }
                if let Some(st) = status {
                    if card.status.as_str() != st {
                        return false;
                    }
                }
                if let Some(asgn) = assignee {
                    if card.assignee.as_deref() != Some(asgn) {
                        return false;
                    }
                }
                true
            })
            .map(|(_, card)| card.clone())
            .collect();
        out.sort_by_key(|card| card.created_at);
        Ok(out)
    }

    async fn get_card(&self, card_id: &str) -> PhoenixResult<Option<KanbanCard>> {
        let map = self.cards.lock().unwrap();
        Ok(map
            .iter()
            .find(|((_, id), _)| id == card_id)
            .map(|(_, c)| c.clone()))
    }

    async fn save_card(&self, board_id: &str, card: &KanbanCard) -> PhoenixResult<()> {
        if self.refuse_verified_evidence.load(Ordering::Relaxed)
            && card
                .evidence
                .as_deref()
                .is_some_and(|evidence| evidence.contains("ticket_execution"))
        {
            return Err(PhoenixError::Storage(
                "fixture evidence write failure".into(),
            ));
        }
        let mut map = self.cards.lock().unwrap();
        map.insert((board_id.to_string(), card.id.clone()), card.clone());
        Ok(())
    }

    async fn delete_card(&self, card_id: &str) -> PhoenixResult<()> {
        let mut map = self.cards.lock().unwrap();
        map.retain(|(_, id), _| id != card_id);
        Ok(())
    }

    async fn log_event(&self, event: &BoardEvent) -> PhoenixResult<()> {
        self.events.lock().unwrap().push(event.clone());
        Ok(())
    }

    async fn list_events(&self, limit: usize) -> PhoenixResult<Vec<BoardEvent>> {
        let events = self.events.lock().unwrap();
        Ok(events.iter().take(limit).cloned().collect())
    }

    async fn wip_limits(&self, _board_id: &str) -> PhoenixResult<BTreeMap<String, usize>> {
        Ok(self.wip.lock().unwrap().clone())
    }

    async fn save_wip_limits(
        &self,
        _board_id: &str,
        limits: &BTreeMap<String, usize>,
    ) -> PhoenixResult<()> {
        *self.wip.lock().unwrap() = limits.clone();
        Ok(())
    }
}

pub(crate) fn test_kanban() -> Arc<KanbanService> {
    test_kanban_with_repo().0
}

/// The service plus the concrete repository behind it, for tests that need to
/// toggle a store failure or inspect what was written.
pub(crate) fn test_kanban_with_repo() -> (Arc<KanbanService>, Arc<InMemoryKanbanRepo>) {
    let repo = Arc::new(InMemoryKanbanRepo::default());
    let service = Arc::new(KanbanService::new(repo.clone()));
    (service, repo)
}
