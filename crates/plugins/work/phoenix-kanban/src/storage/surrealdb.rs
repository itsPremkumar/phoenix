//! SurrealDB-backed Kanban storage adapter.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::KanbanRepository;
use crate::domain::{default_columns, BoardEvent, KanbanBoard, KanbanCard};

/// Storage adapter for Kanban board and cards backed by SurrealDB.
pub struct SurrealKanbanStore {
    store: Store,
    in_memory_cards: Arc<RwLock<Vec<KanbanCard>>>,
    in_memory_events: Arc<RwLock<Vec<BoardEvent>>>,
}

impl SurrealKanbanStore {
    const CARDS_KEY: &'static str = "plugin.kanban.cards.v1";
    const EVENTS_KEY: &'static str = "plugin.kanban.events.v1";

    pub fn new(store: Store) -> Self {
        Self {
            store,
            in_memory_cards: Arc::new(RwLock::new(Vec::new())),
            in_memory_events: Arc::new(RwLock::new(Vec::new())),
        }
    }

    async fn flush_cards(&self, cards: &[KanbanCard]) {
        if let Ok(serialized) = serde_json::to_string(cards) {
            let _ = self.store.kv_set(Self::CARDS_KEY, &serialized).await;
        }
    }

    async fn flush_events(&self, events: &[BoardEvent]) {
        if let Ok(serialized) = serde_json::to_string(events) {
            let _ = self.store.kv_set(Self::EVENTS_KEY, &serialized).await;
        }
    }

    /// Seed default tasks if empty to give an out-of-the-box working experience,
    /// hydrating from SurrealDB first when persisted cards exist.
    pub async fn ensure_seed_cards(&self, board_id: &str) -> Result<()> {
        let mut cards = self.in_memory_cards.write().await;
        if cards.is_empty() {
            if let Ok(Some(raw)) = self.store.kv_get(Self::CARDS_KEY).await {
                if let Ok(persisted) = serde_json::from_str::<Vec<KanbanCard>>(&raw) {
                    if !persisted.is_empty() {
                        *cards = persisted;
                        if let Ok(Some(raw_events)) = self.store.kv_get(Self::EVENTS_KEY).await {
                            if let Ok(persisted_events) =
                                serde_json::from_str::<Vec<BoardEvent>>(&raw_events)
                            {
                                *self.in_memory_events.write().await = persisted_events;
                            }
                        }
                        return Ok(());
                    }
                }
            }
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

            let mut c2 = KanbanCard::new(
                "card-sys-kanban",
                "Integrate End-to-End Kanban Plugin & Reactive Sync",
                crate::domain::CardStatus::InProgress,
            );
            c2.description = Some(
                "Expose unified board APIs, real-time board events, and seamless task movement."
                    .into(),
            );
            c2.assignee = Some("coder".into());
            c2.project_name = Some("Workflow Automation".into());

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

            cards.extend([c1, c2, c3, c4]);
            self.flush_cards(&cards).await;

            let mut events = self.in_memory_events.write().await;
            events.push(BoardEvent::new(
                "board_seeded",
                "system",
                format!("Kanban board '{board_id}' initialized with starter cards"),
            ));
            self.flush_events(&events).await;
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
        self.ensure_seed_cards("default").await?;
        let cards = self.in_memory_cards.read().await;
        Ok(cards.iter().find(|c| c.id == card_id).cloned())
    }

    async fn save_card(&self, board_id: &str, card: &KanbanCard) -> Result<()> {
        self.ensure_seed_cards(board_id).await?;
        let mut cards = self.in_memory_cards.write().await;
        if let Some(idx) = cards.iter().position(|c| c.id == card.id) {
            cards[idx] = card.clone();
        } else {
            cards.insert(0, card.clone());
        }
        self.flush_cards(&cards).await;
        Ok(())
    }

    async fn delete_card(&self, card_id: &str) -> Result<()> {
        self.ensure_seed_cards("default").await?;
        let mut cards = self.in_memory_cards.write().await;
        cards.retain(|c| c.id != card_id);
        self.flush_cards(&cards).await;
        Ok(())
    }

    async fn log_event(&self, event: &BoardEvent) -> Result<()> {
        let mut events = self.in_memory_events.write().await;
        events.insert(0, event.clone());
        if events.len() > 500 {
            events.truncate(500);
        }
        self.flush_events(&events).await;
        Ok(())
    }

    async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>> {
        let events = self.in_memory_events.read().await;
        Ok(events.iter().take(limit).cloned().collect())
    }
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
}
