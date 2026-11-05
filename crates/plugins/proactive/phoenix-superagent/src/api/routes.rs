//! HTTP Management REST Endpoints for Phoenix Superagent Web Panel.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::domain::{cards::TicketCard, policy::AcceptMode, stage::TicketStage};
use crate::engine::coordinator::SuperagentCoordinator;
use crate::prompts::{PromptAssembler, PromptRole};

#[derive(Serialize)]
pub struct OverviewResponse {
    pub needs_person: Vec<TicketCard>,
    pub active_worker_slots: usize,
    pub active_human_slots: usize,
    pub max_worker_slots: usize,
    pub total_open_tickets: usize,
}

#[derive(Serialize)]
pub struct ExecutionResponse {
    pub tickets: Vec<TicketCard>,
    pub active_slots: (usize, usize),
}

#[derive(Serialize)]
pub struct PromptsResponse {
    pub assembled_router_prompt: String,
    pub assembled_worker_prompt: String,
    pub custom_sections: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
pub struct UpdatePolicyRequest {
    pub accept_mode: AcceptMode,
    pub rules: Vec<crate::domain::policy::PolicyRule>,
}

pub struct SuperagentPanelApi {
    coordinator: Arc<SuperagentCoordinator>,
    assembler: PromptAssembler,
}

impl SuperagentPanelApi {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            coordinator,
            assembler: PromptAssembler::new(),
        }
    }

    /// 1. Overview Tab: Items needing human action
    pub async fn get_overview(&self) -> Result<Value, String> {
        let open_tickets = self.coordinator.repo().list_open_tickets().await?;
        let (active_workers, active_humans) = self.coordinator.slots().active_count().await;

        let mut needs_person = Vec::new();
        for ticket in &open_tickets {
            if ticket.stage.is_waiting_for_person() {
                needs_person.push(TicketCard::from_ticket(ticket));
            }
        }

        let resp = OverviewResponse {
            needs_person,
            active_worker_slots: active_workers,
            active_human_slots: active_humans,
            max_worker_slots: 4,
            total_open_tickets: open_tickets.len(),
        };

        Ok(serde_json::to_value(resp).unwrap_or_default())
    }

    /// 2. Execution Tab: All tickets, stages, and worktree slots
    pub async fn get_execution(&self) -> Result<Value, String> {
        let tickets = self.coordinator.repo().list_open_tickets().await?;
        let cards: Vec<TicketCard> = tickets.iter().map(TicketCard::from_ticket).collect();
        let slots = self.coordinator.slots().active_count().await;

        let resp = ExecutionResponse {
            tickets: cards,
            active_slots: slots,
        };

        Ok(serde_json::to_value(resp).unwrap_or_default())
    }

    /// 3. Eval Tab: Policy, Admission Matrix, and Active Rules
    pub async fn get_eval_policy(&self) -> Result<Value, String> {
        let policy = self
            .coordinator
            .repo()
            .get_active_policy()
            .await?
            .unwrap_or_default();
        Ok(serde_json::to_value(policy).unwrap_or_default())
    }

    pub async fn update_eval_policy(&self, req: UpdatePolicyRequest) -> Result<(), String> {
        let mut policy = self
            .coordinator
            .repo()
            .get_active_policy()
            .await?
            .unwrap_or_default();
        policy.accept_mode = req.accept_mode;
        policy.rules = req.rules;
        policy.version = format!("{}.{}.{}", 1, 0, chrono::Utc::now().timestamp());
        self.coordinator.repo().save_policy(&policy).await
    }

    /// 4. Prompts Tab: 8-Layer Assembled Prompts and 3-Way Diff
    pub async fn get_prompts(&self) -> Result<Value, String> {
        let policy = self.coordinator.repo().get_active_policy().await?;
        let router_prompt = self.assembler.assemble(
            PromptRole::Router,
            &std::collections::HashMap::new(),
            policy.as_ref(),
        );
        let worker_prompt = self.assembler.assemble(
            PromptRole::Worker,
            &std::collections::HashMap::new(),
            policy.as_ref(),
        );

        Ok(json!({
            "router_prompt": router_prompt,
            "worker_prompt": worker_prompt,
        }))
    }

    /// 5. Sources Tab: Configured Event Sources
    pub async fn get_sources(&self) -> Result<Value, String> {
        let sources = self.coordinator.repo().list_sources().await?;
        Ok(serde_json::to_value(sources).unwrap_or_default())
    }

    /// Action: Retry a blocked or failed ticket
    pub async fn retry_ticket(&self, ticket_id: &str) -> Result<(), String> {
        self.coordinator
            .repo()
            .update_ticket_stage(ticket_id, TicketStage::Queued)
            .await?;
        let _ = self
            .coordinator
            .slots()
            .try_acquire_slot(ticket_id, true)
            .await;
        self.coordinator.launch_assignment(ticket_id).await?;
        Ok(())
    }

    /// Action: Abort/End a ticket
    pub async fn abort_ticket(&self, ticket_id: &str, reason: &str) -> Result<(), String> {
        self.coordinator
            .repo()
            .end_ticket(ticket_id, reason)
            .await?;
        self.coordinator.slots().release_slot(ticket_id).await;
        Ok(())
    }
}
