//! Domain Event Notice Dispatcher and Human Follow-up Relays.

use serde_json::json;
use std::sync::Arc;
use tracing::info;

use crate::domain::model::Ticket;
use crate::outbox::OutboxQueue;

pub struct EventNoticeDispatcher {
    outbox: Arc<OutboxQueue>,
}

impl EventNoticeDispatcher {
    pub fn new(outbox: Arc<OutboxQueue>) -> Self {
        Self { outbox }
    }

    /// Emits a completion notice to the ticket's originating channels.
    pub async fn emit_ticket_completed_notice(
        &self,
        ticket: &Ticket,
        outcome_label: &str,
    ) -> Result<(), String> {
        let content = json!({
            "title": format!("Ticket Completed: {}", ticket.title),
            "ticket_slug": ticket.short_slug,
            "outcome": outcome_label,
            "pull_request": ticket.latest_report.as_ref().and_then(|r| r.pull_request_url.clone()),
            "summary": ticket.latest_report.as_ref().map(|r| r.summary.clone()).unwrap_or_default(),
        });

        for channel in &ticket.channels {
            self.outbox
                .enqueue(
                    Some(ticket.id.clone()),
                    &ticket.mandate.source_id,
                    channel,
                    content.clone(),
                )
                .await?;
            info!(ticket_id = %ticket.id, channel = %channel, "enqueued completion notice card to outbox");
        }

        Ok(())
    }

    /// Relays an attention question to channel as an interactive card.
    pub async fn emit_attention_question_card(
        &self,
        ticket: &Ticket,
        prompt: &str,
        options: &[String],
    ) -> Result<(), String> {
        let content = json!({
            "type": "attention_card",
            "ticket_id": ticket.id,
            "ticket_slug": ticket.short_slug,
            "prompt": prompt,
            "options": options,
        });

        for channel in &ticket.channels {
            self.outbox
                .enqueue(
                    Some(ticket.id.clone()),
                    &ticket.mandate.source_id,
                    channel,
                    content.clone(),
                )
                .await?;
            info!(ticket_id = %ticket.id, channel = %channel, "enqueued attention card to outbox");
        }

        Ok(())
    }
}
