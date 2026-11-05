//! Multi-Source Trigger Intake, Idempotent Deduplication, and Subscription Fan-out.

use chrono::Utc;
use sha2::{Digest, Sha256};
use tracing::info;

use crate::domain::model::{Thread, Trigger};
use crate::storage::SuperagentRepository;

pub enum IntakeOutcome {
    /// Fan-out delivered directly to subscribed tickets as context (bypasses gate).
    DeliveredToSubscribedTickets(Vec<String>),
    /// Trigger is new and ready for evaluation by the EvalEngine.
    ReadyForEval { trigger: Trigger, thread: Thread },
    /// Duplicate event, dropped idempotently.
    DuplicateDropped,
}

pub struct TriggerIntake {
    repo: SuperagentRepository,
}

impl TriggerIntake {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self { repo }
    }

    /// Ingests an incoming raw trigger, deduplicates, assigns to thread, and fans out.
    pub async fn ingest(
        &self,
        source_id: &str,
        external_thread_id: &str,
        external_event_id: &str,
        sender_id: &str,
        sender_name: &str,
        is_bot: bool,
        addresses_agent: bool,
        payload: serde_json::Value,
        thread_title: Option<String>,
    ) -> Result<IntakeOutcome, String> {
        // 1. Resolve or create Thread
        let thread = self
            .repo
            .get_or_create_thread(source_id, external_thread_id, thread_title)
            .await?;

        // 2. Check Deduplication
        if self
            .repo
            .trigger_exists(&thread.id, external_event_id)
            .await?
        {
            info!(
                source = %source_id,
                thread = %thread.id,
                event = %external_event_id,
                "trigger already exists, dropping duplicate idempotently"
            );
            return Ok(IntakeOutcome::DuplicateDropped);
        }

        // 3. Compute cryptographic payload digest
        let mut hasher = Sha256::new();
        hasher.update(payload.to_string().as_bytes());
        let payload_hash = format!("{:x}", hasher.finalize());

        let trigger = Trigger {
            id: uuid::Uuid::new_v4().to_string(),
            thread_id: thread.id.clone(),
            external_event_id: external_event_id.to_string(),
            sender_id: sender_id.to_string(),
            sender_name: sender_name.to_string(),
            is_bot,
            addresses_agent,
            payload,
            payload_hash,
            received_at: Utc::now(),
        };

        // Persist trigger in immutable stream
        self.repo.insert_trigger(&trigger).await?;

        // 4. Check Thread Subscriptions for direct Context Fan-Out
        let subscribed_tickets = self
            .repo
            .get_subscribed_tickets_for_thread(&thread.id)
            .await?;

        if !subscribed_tickets.is_empty() {
            info!(
                trigger_id = %trigger.id,
                subscribed_count = subscribed_tickets.len(),
                "fanning out trigger directly to subscribed tickets as context (bypasses gate)"
            );
            return Ok(IntakeOutcome::DeliveredToSubscribedTickets(
                subscribed_tickets,
            ));
        }

        // 5. Unsubscribed: Ready for Eval
        Ok(IntakeOutcome::ReadyForEval { trigger, thread })
    }
}
