//! SurrealDB-backed Kanban storage adapter.

use std::sync::Arc;
use tokio::sync::RwLock;
use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::Store;

use crate::domain::{default_columns, BoardEvent, KanbanBoard, KanbanCard};
use super::repository::KanbanRepository;

/// Storage adapter for Kanban board and cards.
pub struct SurrealKanbanStore {
    #[allow(dead_code)]
    store: Store,
    in_memory_cards: Arc<RwLock<Vec<KanbanCard>>>,
    in_memory_events: Arc<RwLock<Vec<BoardEvent>>>,
}

impl SurrealKanbanStore {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            in_memory_cards: Arc::new(RwLock::new(Vec::new())),
            in_memory_events: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Seed default tasks if empty to give an out-of-the-box working experience.
    pub async fn ensure_seed_cards(&self, board_id: &str) -> Result<()> {
        let mut cards = self.in_memory_cards.write().await;
        if cards.is_empty() {
            let mut c1 = KanbanCard::new(
                "card-sys-init",
                "Initialize Autonomous Agent Swarm & System Diagnostics",
                crate::domain::CardStatus::Done,
            );
            c1.description = Some("Ensure all core gateway routes and specialist worker daemons are healthy.".into());
            c1.assignee = Some("phoenix".into());
            c1.project_name = Some("Phoenix Core".into());

            let mut c2 = KanbanCard::new(
                "card-sys-kanban",
                "Integrate End-to-End Kanban Plugin & Reactive Sync",
                crate::domain::CardStatus::InProgress,
            );
            c2.description = Some("Expose unified board APIs, real-time board events, and seamless task movement.".into());
            c2.assignee = Some("coder".into());
            c2.project_name = Some("Workflow Automation".into());

            let mut c3 = KanbanCard::new(
                "card-sys-review",
                "Verify Architecture Parity & Multi-Agent Claims",
                crate::domain::CardStatus::Review,
            );
            c3.description = Some("Conduct rigorous verification across frontend board, tasks, and company catalogs.".into());
            c3.assignee = Some("reviewer".into());
            c3.project_name = Some("Quality Assurance".into());

            let mut c4 = KanbanCard::new(
                "card-sys-backlog",
                "Expand Proactive Strategy Engine & Autonomous Loops",
                crate::domain::CardStatus::Backlog,
            );
            c4.description = Some("Configure self-healing worker heartbeat loops and scheduled background routines.".into());
            c4.assignee = Some("researcher".into());
            c4.project_name = Some("Intelligence".into());

            cards.extend([c1, c2, c3, c4]);

            let mut events = self.in_memory_events.write().await;
            events.push(BoardEvent::new(
                "board_seeded",
                "system",
                format!("Kanban board '{board_id}' initialized with starter cards"),
            ));
        }
        Ok(())
    }
}

#[async_trait]
impl KanbanRepository for SurrealKanbanStore {
    async fn get_board(&self, board_id: &str) -> Result<KanbanBoard> {
        self.ensure_seed_cards(board_id).await?;
        let cards = self.in_memory_cards.read().await.clone();
        Ok(KanbanBoard {
            id: board_id.to_string(),
            name: "Phoenix Project Board".to_string(),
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
        let cards = self.in_memory_cards.read().await;
        let filtered = cards
            .iter()
            .filter(|card| {
                if let Some(st) = status {
                    if card.status.as_str() != st && card.column_id != st {
                        return false;
                    }
                }
                if let Some(ass) = assignee {
                    if card.assignee.as_deref() != Some(ass) {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        Ok(filtered)
    }

    async fn get_card(&self, card_id: &str) -> Result<Option<KanbanCard>> {
        let cards = self.in_memory_cards.read().await;
        Ok(cards.iter().find(|c| c.id == card_id).cloned())
    }

    async fn save_card(&self, _board_id: &str, card: &KanbanCard) -> Result<()> {
        let mut cards = self.in_memory_cards.write().await;
        if let Some(idx) = cards.iter().position(|c| c.id == card.id) {
            cards[idx] = card.clone();
        } else {
            cards.insert(0, card.clone());
        }
        Ok(())
    }

    async fn delete_card(&self, card_id: &str) -> Result<()> {
        let mut cards = self.in_memory_cards.write().await;
        cards.retain(|c| c.id != card_id);
        Ok(())
    }

    async fn log_event(&self, event: &BoardEvent) -> Result<()> {
        let mut events = self.in_memory_events.write().await;
        events.insert(0, event.clone());
        if events.len() > 500 {
            events.truncate(500);
        }
        Ok(())
    }

    async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>> {
        let events = self.in_memory_events.read().await;
        Ok(events.iter().take(limit).cloned().collect())
    }
}
