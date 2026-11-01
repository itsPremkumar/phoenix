//! Apex executive loop and strategic deliberation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApexDirective {
    pub directive_id: String,
    pub title: String,
    pub strategic_intent: String,
    pub status: String,
}
