//! Kanban business service.

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::domain::{BoardEvent, BoardMetrics, CardPriority, CardStatus, KanbanBoard, KanbanCard};
use crate::storage::KanbanRepository;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CardPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<CardStatus>,
    pub priority: Option<CardPriority>,
    pub assignee: Option<Option<String>>,
    pub project_name: Option<String>,
    pub progress: Option<Option<f64>>,
    pub deadline: Option<String>,
    pub evidence: Option<String>,
}

pub type EventBroadcaster = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

pub struct KanbanService {
    repository: Arc<dyn KanbanRepository>,
    broadcaster: Option<EventBroadcaster>,
}

impl KanbanService {
    pub fn new(repository: Arc<dyn KanbanRepository>) -> Self {
        Self {
            repository,
            broadcaster: None,
        }
    }

    pub fn with_broadcaster(mut self, broadcaster: EventBroadcaster) -> Self {
        self.broadcaster = Some(broadcaster);
        self
    }

    pub async fn get_board(&self, board_id: &str) -> Result<KanbanBoard> {
        self.repository.get_board(board_id).await
    }

    pub async fn get_metrics(&self, board_id: &str) -> Result<BoardMetrics> {
        self.repository.get_metrics(board_id).await
    }

    pub async fn list_cards(
        &self,
        board_id: &str,
        status: Option<&str>,
        assignee: Option<&str>,
    ) -> Result<Vec<KanbanCard>> {
        self.repository.list_cards(board_id, status, assignee).await
    }

    pub async fn get_card(&self, card_id: &str) -> Result<KanbanCard> {
        self.repository
            .get_card(card_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "KanbanCard".into(),
                id: card_id.to_string(),
            })
    }

    pub async fn create_card(
        &self,
        board_id: &str,
        title: &str,
        description: Option<String>,
        status: Option<CardStatus>,
        assignee: Option<String>,
        priority: Option<CardPriority>,
        actor: &str,
    ) -> Result<KanbanCard> {
        let card_id = format!("card-{}", uuid::Uuid::new_v4());
        let st = status.unwrap_or(CardStatus::Backlog);
        let mut card = KanbanCard::new(&card_id, title, st);
        card.description = description;
        card.assignee = assignee;
        if let Some(p) = priority {
            card.priority = p;
        }

        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "card_created",
            &card_id,
            actor,
            None,
            Some(card.status.as_str().to_string()),
            format!("Card '{title}' created in {}", card.status),
        );
        let _ = self.repository.log_event(&event).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                "kanban-system",
                &format!(
                    "📋 [Kanban] New card created: '{title}' in column {}",
                    card.status
                ),
            );
        }

        Ok(card)
    }

    pub async fn move_card(
        &self,
        board_id: &str,
        card_id: &str,
        new_status: CardStatus,
        note: Option<String>,
        actor: &str,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        let old_status = card.status.as_str().to_string();
        card.move_to(new_status.clone(), note.clone());

        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "card_moved",
            card_id,
            actor,
            Some(old_status.clone()),
            Some(new_status.as_str().to_string()),
            note.unwrap_or_else(|| format!("Moved card to {new_status}")),
        );
        let _ = self.repository.log_event(&event).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                actor,
                &format!(
                    "🚀 [Kanban] Card '{}' moved: {} -> {}",
                    card.title, old_status, new_status
                ),
            );
        }

        Ok(card)
    }

    pub async fn update_card(
        &self,
        board_id: &str,
        card_id: &str,
        patch: CardPatch,
        actor: &str,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        let old_status = card.status.as_str().to_string();

        if let Some(title) = patch.title {
            card.title = title;
        }
        if let Some(description) = patch.description {
            card.description = Some(description);
        }
        if let Some(status) = patch.status {
            card.move_to(status, Some("Status updated via API".into()));
        }
        if let Some(priority) = patch.priority {
            card.priority = priority;
        }
        if let Some(assignee) = patch.assignee {
            card.assignee = assignee;
        }
        if let Some(project_name) = patch.project_name {
            card.project_name = Some(project_name);
        }
        if let Some(progress) = patch.progress {
            card.progress = progress;
        }
        if let Some(deadline) = patch.deadline {
            card.deadline = Some(deadline);
        }
        if let Some(evidence) = patch.evidence {
            card.evidence = Some(evidence);
        }

        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "card_updated",
            card_id,
            actor,
            Some(old_status),
            Some(card.status.as_str().to_string()),
            "Card updated",
        );
        let _ = self.repository.log_event(&event).await;

        Ok(card)
    }

    pub async fn delete_card(&self, card_id: &str, actor: &str) -> Result<()> {
        self.repository.delete_card(card_id).await?;
        let event = BoardEvent::new(
            "card_deleted",
            actor,
            format!("Card '{card_id}' deleted from board"),
        );
        let _ = self.repository.log_event(&event).await;
        Ok(())
    }

    pub async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>> {
        self.repository.list_events(limit).await
    }

    pub async fn sync_cards(&self, board_id: &str, cards: Vec<KanbanCard>) -> Result<usize> {
        let count = cards.len();
        for card in cards {
            self.repository.save_card(board_id, &card).await?;
        }
        Ok(count)
    }
}
