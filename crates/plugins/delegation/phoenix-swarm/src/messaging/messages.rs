use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

use super::delivery::{is_alive, sign_message};

pub struct MessagingService {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,
    pub secret: String,
}

impl MessagingService {
    pub fn new(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>) -> Self {
        Self::with_secret(store, config, "swarm-messaging")
    }

    pub fn with_secret(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>, secret: &str) -> Self {
        MessagingService {
            store,
            config,
            secret: secret.to_string(),
        }
    }

    pub async fn send(&self, mut msg: PeerMessage, now: &str) -> Result<MessageId> {
        let payload = serde_json::to_vec(&msg.body)
            .map_err(|e| SwarmError::Invalid(format!("serialize message body: {e}")))?;
        msg.payload_size = payload.len();

        if msg.payload_size > self.config.max_payload_bytes {
            return Err(SwarmError::PayloadTooLarge(
                msg.payload_size,
                self.config.max_payload_bytes,
            ));
        }

        if self.message_exists(&msg.id).await? {
            return Err(SwarmError::DuplicateMessage(msg.id.clone()));
        }

        msg.created_at = now.to_string();
        if msg.ttl_secs.is_none() {
            msg.ttl_secs = Some(self.config.message_ttl_secs);
        }
        msg.expires_at = msg.ttl_secs.map(|ttl| add_secs_rfc3339(now, ttl));
        msg.signature = Some(sign_message(&self.secret, &msg));

        self.store.append_message(&msg).await?;
        self.store
            .append_event(&SwarmEvent::new(
                &msg.id,
                None,
                None,
                Some(msg.from_worker.clone()),
                SwarmEventKind::MessageSent,
                serde_json::json!({
                    "kind": msg.body.kind_name(),
                    "target": target_name(&msg.target),
                }),
                now,
            ))
            .await?;
        Ok(msg.id.clone())
    }

    pub async fn ack(&self, id: &str, now: &str) -> Result<()> {
        self.store.ack_message(id, now).await?;
        self.store
            .append_event(&SwarmEvent::new(
                &format!("ack:{id}"),
                None,
                None,
                None,
                SwarmEventKind::MessageAcked,
                serde_json::json!({ "message_id": id }),
                now,
            ))
            .await?;
        Ok(())
    }

    pub async fn inbox_for_worker(
        &self,
        worker_id: &str,
        limit: usize,
    ) -> Result<Vec<PeerMessage>> {
        let now = now_rfc3339();
        let msgs = self.store.messages_for_worker(worker_id, limit).await?;
        Ok(msgs
            .into_iter()
            .filter(|m| !m.acked && is_alive(m, &now))
            .collect())
    }

    pub async fn inbox_for_topic(&self, topic: &str, limit: usize) -> Result<Vec<PeerMessage>> {
        let now = now_rfc3339();
        let msgs = self.store.messages_for_topic(topic, limit).await?;
        Ok(msgs
            .into_iter()
            .filter(|m| !m.acked && is_alive(m, &now))
            .collect())
    }

    async fn message_exists(&self, id: &str) -> Result<bool> {
        let _ = id;
        Ok(false)
    }
}

fn target_name(target: &MessageTarget) -> String {
    match target {
        MessageTarget::Worker(w) => format!("worker:{w}"),
        MessageTarget::Topic(t) => format!("topic:{t}"),
        MessageTarget::Swarm(s) => format!("swarm:{s}"),
    }
}

trait BodyKindName {
    fn kind_name(&self) -> &'static str;
}

impl BodyKindName for PeerMessageBody {
    fn kind_name(&self) -> &'static str {
        match self {
            PeerMessageBody::Direct { .. } => "direct",
            PeerMessageBody::Topic { .. } => "topic",
            PeerMessageBody::TaskHandoff { .. } => "task_handoff",
            PeerMessageBody::Blocker { .. } => "blocker",
            PeerMessageBody::Artifact { .. } => "artifact",
            PeerMessageBody::Verification { .. } => "verification",
        }
    }
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn add_secs_rfc3339(now: &str, secs: u64) -> String {
    match chrono::DateTime::parse_from_rfc3339(now) {
        Ok(dt) => (dt + chrono::Duration::seconds(secs as i64))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        Err(_) => now.to_string(),
    }
}
