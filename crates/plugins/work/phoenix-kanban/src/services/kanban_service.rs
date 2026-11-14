//! Kanban business service.

use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::domain::{
    BoardEvent, BoardMetrics, CardPriority, CardStatus, KanbanBoard, KanbanCard, MetricsSnapshot,
    WorkSession,
};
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
    /// The effort the card is expected to take, in hours.
    pub estimate_hours: Option<f64>,
}

pub type EventBroadcaster = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

pub struct KanbanService {
    repository: Arc<dyn KanbanRepository>,
    broadcaster: Option<EventBroadcaster>,
    /// Live board events, fan-out to every open subscriber (the SSE stream).
    events_tx: tokio::sync::broadcast::Sender<BoardEvent>,
}

impl KanbanService {
    /// The live event channel's capacity: a slow subscriber drops after this
    /// many events rather than holding the board back.
    const EVENT_CHANNEL_CAPACITY: usize = 256;

    pub fn new(repository: Arc<dyn KanbanRepository>) -> Self {
        let (events_tx, _) = tokio::sync::broadcast::channel(Self::EVENT_CHANNEL_CAPACITY);
        Self {
            repository,
            broadcaster: None,
            events_tx,
        }
    }

    /// Subscribe to live board events. Events published before the
    /// subscription are not replayed; the HTTP events list covers history.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<BoardEvent> {
        self.events_tx.subscribe()
    }

    /// Fan one event out to live subscribers. A board with nobody watching
    /// sends into a channel with no receivers, which is not an error.
    fn publish(&self, event: &BoardEvent) {
        let _ = self.events_tx.send(event.clone());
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
        self.publish(&event);
        self.record_snapshot(board_id).await;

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
        // A card may only reach the finishing columns when every card it
        // depends on is done. The move is refused with the open dependency
        // ids, so the caller can show what is still in the way.
        if matches!(
            new_status,
            CardStatus::Review | CardStatus::Testing | CardStatus::Approval | CardStatus::Done
        ) {
            // Dependency statuses are fetched up front: a sync closure cannot
            // await, and a missing dependency card no longer blocks.
            let mut dependency_done: std::collections::HashMap<String, bool> =
                Default::default();
            for dep_id in &card.dependencies {
                let is_done = match self.get_card(dep_id).await {
                    Ok(dep) => dep.status == CardStatus::Done,
                    Err(_) => true,
                };
                dependency_done.insert(dep_id.clone(), is_done);
            }
            let open = card.blocked_by_open_dependencies(&|dep_id: &str| {
                dependency_done.get(dep_id).copied().unwrap_or(true)
            });
            if !open.is_empty() {
                return Err(phoenix_core::PhoenixError::Invalid(format!(
                    "card '{}' is blocked by unfinished dependencies: {}",
                    card.title,
                    open.join(", ")
                )));
            }
        }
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
        self.publish(&event);
        self.record_snapshot(board_id).await;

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
        if let Some(estimate_hours) = patch.estimate_hours {
            card.estimate_hours = Some(estimate_hours);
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
        self.publish(&event);
        self.record_snapshot(board_id).await;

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
        self.publish(&event);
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

    // ------------------------------------------------------------ work time

    /// Open a work session on a card. A second start closes the first: a
    /// card never runs two live timers.
    pub async fn start_work(
        &self,
        board_id: &str,
        card_id: &str,
        who: &str,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        card.start_work(who);
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "work_started",
            card_id,
            who,
            None,
            None,
            format!("Work started on '{}'", card.title),
        );
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    /// Close every open work session on a card and bank the elapsed time.
    pub async fn stop_work(&self, board_id: &str, card_id: &str) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        let closed = card.stop_work();
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "work_stopped",
            card_id,
            card.assignee.clone().unwrap_or_else(|| "human".into()),
            None,
            None,
            format!(
                "Work stopped on '{}' ({} session(s) closed, {}s total)",
                card.title, closed, card.time_spent_seconds
            ),
        );
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    /// Bank one manually logged stretch of work.
    pub async fn log_time(
        &self,
        board_id: &str,
        card_id: &str,
        who: &str,
        seconds: u64,
        note: Option<String>,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        card.log_time(who, seconds, note.clone());
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "time_logged",
            card_id,
            who,
            None,
            None,
            format!(
                "Logged {} on '{}' ({:.1}h total)",
                humantime_word(seconds),
                card.title,
                card.time_spent_seconds as f64 / 3600.0
            ),
        );
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    // --------------------------------------------------------- dependencies

    /// Replace a card's dependency list. A card may depend only on cards of
    /// the same board, and never on itself.
    pub async fn set_dependencies(
        &self,
        board_id: &str,
        card_id: &str,
        dependencies: Vec<String>,
        actor: &str,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        let mut cleaned: Vec<String> = Vec::new();
        for dep in dependencies {
            let dep = dep.trim().to_string();
            if dep.is_empty() || dep == card.id || cleaned.iter().any(|existing| existing == &dep) {
                continue;
            }
            self.get_card(&dep).await?;
            cleaned.push(dep);
        }
        card.dependencies = cleaned.clone();
        card.history.push(crate::domain::HistoryEntry {
            at: Utc::now(),
            text: format!("Dependencies set: {}", if cleaned.is_empty() { "none".to_string() } else { cleaned.join(", ") }),
        });
        card.updated_at = Utc::now();
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "dependencies_set",
            card_id,
            actor,
            None,
            None,
            format!(
                "Dependencies set on '{}': {}",
                card.title,
                if cleaned.is_empty() { "none".to_string() } else { cleaned.join(", ") }
            ),
        );
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    // ------------------------------------------------------------ WIP limits

    /// The board's column WIP limits, when any are set.
    pub async fn wip_limits(
        &self,
        board_id: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        self.repository.wip_limits(board_id).await
    }

    /// Replace the board's column WIP limits.
    pub async fn set_wip_limits(
        &self,
        board_id: &str,
        limits: std::collections::BTreeMap<String, usize>,
        actor: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        self.repository.save_wip_limits(board_id, &limits).await?;
        let event = BoardEvent::new(
            "wip_limits_set",
            actor,
            format!(
                "WIP limits set for board '{board_id}': {}",
                limits
                    .iter()
                    .map(|(column, limit)| format!("{column}={limit}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(limits)
    }

    // ------------------------------------------------------- metrics history

    /// The board's metrics history, oldest first.
    pub async fn metrics_history(
        &self,
        board_id: &str,
        limit: usize,
    ) -> Result<Vec<crate::domain::MetricsSnapshot>> {
        self.repository.metrics_history(board_id, limit).await
    }

    /// Take one metrics snapshot of the board now. Best effort: a failed
    /// snapshot never turns a board mutation into an error.
    pub async fn record_snapshot(&self, board_id: &str) {
        let counts = match self.repository.get_board(board_id).await {
            Ok(board) => {
                let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
                for card in &board.cards {
                    *counts.entry(card.status.as_str().to_string()).or_default() += 1;
                }
                counts
            }
            Err(_) => return,
        };
        let snapshot = crate::domain::MetricsSnapshot {
            id: format!("snap-{}", uuid::Uuid::new_v4()),
            board_id: board_id.to_string(),
            taken_at: Utc::now(),
            counts,
        };
        if let Err(error) = self.repository.record_metrics_snapshot(board_id, &snapshot).await {
            tracing::warn!(%error, board = board_id, "kanban metrics snapshot failed");
        }
    }
}

/// A human word for a duration in seconds.
fn humantime_word(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{:.1}h", seconds as f64 / 3600.0)
    } else if seconds >= 60 {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}
