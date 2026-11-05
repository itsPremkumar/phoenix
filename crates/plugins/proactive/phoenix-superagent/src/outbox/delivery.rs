//! Reliable Outbox Delivery Loop with Exponential Backoff.

use async_trait::async_trait;
use std::sync::Arc;
use tracing::{error, info, warn};

use crate::domain::model::OutboxItem;
use crate::storage::SuperagentRepository;

#[async_trait]
pub trait ChannelSender: Send + Sync {
    async fn send_message(
        &self,
        source_id: &str,
        channel_address: &str,
        content: &serde_json::Value,
    ) -> Result<serde_json::Value, String>;
}

/// Default mock channel sender for logging/local runs.
pub struct LoggingChannelSender;

#[async_trait]
impl ChannelSender for LoggingChannelSender {
    async fn send_message(
        &self,
        source_id: &str,
        channel_address: &str,
        content: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        info!(
            source_id = %source_id,
            channel = %channel_address,
            content = %content,
            "dispatched message to external channel"
        );
        Ok(serde_json::json!({ "status": "sent", "timestamp": chrono::Utc::now().to_rfc3339() }))
    }
}

pub struct OutboxDeliveryWorker {
    repo: SuperagentRepository,
    sender: Arc<dyn ChannelSender>,
}

impl OutboxDeliveryWorker {
    pub fn new(repo: SuperagentRepository, sender: Arc<dyn ChannelSender>) -> Self {
        Self { repo, sender }
    }

    /// Processes pending due outbox entries.
    pub async fn process_due_entries(&self, batch_size: usize) -> usize {
        let entries = match self.repo.fetch_due_outbox(batch_size).await {
            Ok(e) => e,
            Err(err) => {
                error!(error = %err, "failed to query due outbox items");
                return 0;
            }
        };

        let count = entries.len();
        for item in entries {
            self.deliver_item(item).await;
        }
        count
    }

    async fn deliver_item(&self, item: OutboxItem) {
        match self
            .sender
            .send_message(&item.source_id, &item.channel_address, &item.content)
            .await
        {
            Ok(receipt) => {
                info!(outbox_id = %item.id, "outbox item delivered successfully");
                let _ = self
                    .repo
                    .mark_outbox_delivered(&item.id, Some(receipt))
                    .await;
            }
            Err(err) => {
                let attempts = item.attempts + 1;
                // Exponential backoff: 2^min(attempts, 6) seconds
                let backoff_secs = 1u64 << attempts.min(6);
                warn!(
                    outbox_id = %item.id,
                    attempts,
                    next_attempt_in_secs = backoff_secs,
                    error = %err,
                    "outbox item delivery failed, scheduling retry with backoff"
                );
                let _ = self
                    .repo
                    .mark_outbox_failure(&item.id, attempts, backoff_secs, &err)
                    .await;
            }
        }
    }
}
