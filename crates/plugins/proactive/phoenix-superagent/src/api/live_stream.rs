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

    pub fn subscribe(&self) -> broadcast::Receiver<LiveUpdateEvent> {
        self.sender.subscribe()
    }

    pub fn broadcast(&self, event: LiveUpdateEvent) {
        let _ = self.sender.send(event);
    }
}
