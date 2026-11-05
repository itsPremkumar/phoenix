//! Compact Model-Facing Projections (Cards) for Attention and Context Optimization.

use serde::{Deserialize, Serialize};

use crate::domain::model::{Ticket, Trigger};
use crate::domain::stage::TicketStage;

/// Generates a collapsed 160-char display preview for prompt context optimization.
pub fn preview_text(text: &str, max_len: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_len {
        collapsed
    } else {
        let truncated: String = collapsed.chars().take(max_len).collect();
        format!("{truncated}...")
    }
}

/// Compact Trigger Card representation sent to LLM Router / Assessor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerCard {
    pub trigger_id: String,
    pub thread_id: String,
    pub sender: String,
    pub is_bot: bool,
    pub addresses_agent: bool,
    pub preview: String,
    pub chars_total: usize,
    pub received_at: String,
}

impl TriggerCard {
    pub fn from_trigger(trigger: &Trigger) -> Self {
        let text_content = trigger.payload.to_string();
        Self {
            trigger_id: trigger.id.clone(),
            thread_id: trigger.thread_id.clone(),
            sender: trigger.sender_name.clone(),
            is_bot: trigger.is_bot,
            addresses_agent: trigger.addresses_agent,
            preview: preview_text(&text_content, 160),
            chars_total: text_content.len(),
            received_at: trigger.received_at.to_rfc3339(),
        }
    }
}

/// Compact Ticket Card representation sent in context lists.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketCard {
    pub ticket_id: String,
    pub short_slug: String,
    pub title: String,
    pub stage: TicketStage,
    pub stage_label: &'static str,
    pub strength: String,
    pub pull_request_url: Option<String>,
    pub attention_question: Option<String>,
    pub latest_summary: Option<String>,
}

impl TicketCard {
    pub fn from_ticket(ticket: &Ticket) -> Self {
        Self {
            ticket_id: ticket.id.clone(),
            short_slug: ticket.short_slug.clone(),
            title: ticket.title.clone(),
            stage: ticket.stage,
            stage_label: ticket.stage.display_label(),
            strength: format!("{:?}", ticket.mandate.strength),
            pull_request_url: ticket
                .latest_report
                .as_ref()
                .and_then(|r| r.pull_request_url.clone()),
            attention_question: ticket.active_attention.as_ref().map(|a| a.prompt.clone()),
            latest_summary: ticket
                .latest_report
                .as_ref()
                .map(|r| preview_text(&r.summary, 120)),
        }
    }
}
