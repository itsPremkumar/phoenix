//! Transactional Outbox Queue for Reliable At-Least-Once Delivery.

use chrono::Utc;
use serde_json::Value;

use crate::domain::model::OutboxItem;
use crate::storage::SuperagentRepository;

pub struct OutboxQueue {
    repo: SuperagentRepository,
}

impl OutboxQueue {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self { repo }
    }

    /// Enqueues a message for reliable delivery to an external source or channel.
    pub async fn enqueue(
        &self,
        ticket_id: Option<String>,
        source_id: &str,
        channel_address: &str,
        content: Value,
    ) -> Result<String, String> {
        let item_id = uuid::Uuid::new_v4().to_string();
        let item = OutboxItem {
            id: item_id.clone(),
            ticket_id,
            source_id: source_id.to_string(),
            channel_address: channel_address.to_string(),
            content,
            attempts: 0,
            next_attempt_at: Utc::now(),
            delivered_at: None,
            receipt: None,
            last_error: None,
        };

        self.repo.enqueue_outbox(&item).await?;
        Ok(item_id)
    }
}
