//! Direct message thread model.

use super::message::ChatMessage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DmThread {
    pub id: String,
    pub peer: String,
    pub messages: Vec<ChatMessage>,
}

impl DmThread {
    pub fn new(id: impl Into<String>, peer: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            peer: peer.into(),
            messages: Vec::new(),
        }
    }
}
