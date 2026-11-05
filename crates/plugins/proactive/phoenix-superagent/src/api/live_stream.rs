//! Real-Time Live Query WebSocket Stream Broadcaster for Panel UI.

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum LiveUpdateEvent {
    TicketCreated {
        ticket_id: String,
        slug: String,
        stage: String,
    },
    TicketStageChanged {
        ticket_id: String,
        stage: String,
    },
    TriggerReceived {
        trigger_id: String,
        thread_id: String,
        sender: String,
    },
    AttentionPosed {
        ticket_id: String,
        prompt: String,
    },
    OutboxDispatched {
        outbox_id: String,
        channel: String,
    },
}

#[derive(Clone)]
pub struct LiveStreamBroadcaster {
    sender: broadcast::Sender<LiveUpdateEvent>,
}

impl Default for LiveStreamBroadcaster {
    fn default() -> Self {
        Self::new(1024)
    }
}

impl LiveStreamBroadcaster {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }

    /// Subscribes a new WebSocket client to the live update broadcast.
    pub fn subscribe(&self) -> broadcast::Receiver<LiveUpdateEvent> {
        self.sender.subscribe()
    }

    /// Broadcasts an event to all connected web clients.
    pub fn broadcast(&self, event: LiveUpdateEvent) {
        let _ = self.sender.send(event);
    }
}
