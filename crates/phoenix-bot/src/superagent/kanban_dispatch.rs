//! Kanban Card Dispatcher: converts admitted proactive [`SuggestionCard`]s
//! into durable [`phoenix_kanban::KanbanCard`] tickets on a configured board.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_kanban::{CardPatch, CardPriority, CardStatus, KanbanService};
use phoenix_proactive::dispatch::{CardDispatcher, DispatchContext};
use phoenix_proactive::SuggestionCard;
use serde_json::json;

/// Dispatches non-shadow proactive cards onto a Kanban board.
pub struct KanbanCardDispatcher {
    kanban: Arc<KanbanService>,
    board_id: String,
    actor: String,
    default_assignee: Option<String>,
}

impl KanbanCardDispatcher {
    pub fn new(
        kanban: Arc<KanbanService>,
        board_id: impl Into<String>,
        actor: impl Into<String>,
    ) -> Self {
        Self {
            kanban,
            board_id: board_id.into(),
            actor: actor.into(),
            default_assignee: None,
        }
    }

    pub fn with_default_assignee(mut self, assignee: impl Into<String>) -> Self {
        self.default_assignee = Some(assignee.into());
        self
    }

    pub fn map_priority(priority: f64) -> CardPriority {
        if priority >= 75.0 {
            CardPriority::Urgent
        } else if priority >= 55.0 {
            CardPriority::High
        } else if priority >= 35.0 {
            CardPriority::Medium
        } else {
            CardPriority::Low
        }
    }

    pub fn map_status(verdict: &str) -> CardStatus {
        match verdict {
            "ask" => CardStatus::Approval,
            "suggest" => CardStatus::Ready,
            "act" => CardStatus::InProgress,
            _ => CardStatus::Backlog,
        }
    }
}

#[async_trait]
impl CardDispatcher for KanbanCardDispatcher {
    async fn dispatch(&self, card: &SuggestionCard, ctx: &DispatchContext) -> Result<(), String> {
        if card.shadow || ctx.shadow {
            return Err("shadow card must not be dispatched".to_string());
        }

        let title: String = card.title.chars().take(120).collect();
        let priority = Self::map_priority(ctx.priority);
        let status = Self::map_status(&ctx.verdict);

        let mut description = card.description.clone();
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str(&format!(
            "[proactive] card={} signature={} kind={} verdict={} policy_version={}",
            card.id, ctx.signature, ctx.signal_kind, ctx.verdict, ctx.policy_version
        ));
        if !card.evidence.is_empty() {
            description.push_str("\nEvidence:");
            for item in card.evidence.iter().take(10) {
                description.push_str(&format!(
                    "\n- [{}] {}: {} (w={:.2})",
                    item.source, item.reference, item.note, item.weight
                ));
            }
        }

        let created = self
            .kanban
            .create_card(
                &self.board_id,
                &title,
                Some(description),
                Some(status),
                self.default_assignee.clone(),
                Some(priority),
                &self.actor,
            )
            .await
            .map_err(|e| e.to_string())?;

        // Attach structured proactive provenance in the card's `evidence` field
        // so the TicketWorker can attribute feedback to the right SignalKind.
        let metadata = json!({
            "proactive_card_id": card.id,
            "signature": ctx.signature,
            "signal_kind": ctx.signal_kind,
            "verdict": ctx.verdict,
            "policy_version": ctx.policy_version,
            "priority": ctx.priority,
        });
        let _ = self
            .kanban
            .update_card(
                &self.board_id,
                &created.id,
                CardPatch {
                    evidence: Some(metadata.to_string()),
                    ..Default::default()
                },
                &self.actor,
            )
            .await;

        Ok(())
    }

    fn name(&self) -> &'static str {
        "kanban"
    }
}
