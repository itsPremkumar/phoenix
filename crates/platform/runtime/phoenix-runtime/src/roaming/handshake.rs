use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClientHello {
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HostAck {
    Accepted { agent_id: String },
    Rejected { code: String },
}

impl ClientHello {
    pub fn new(label: Option<String>) -> Self {
        Self { label }
    }
}
