//! Enterprise release gates and audit records.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseGate {
    pub id: String,
    pub company_id: String,
    pub version: String,
    pub status: String,
    pub approved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default)]
pub struct ReleaseTracker {
    gates: Vec<ReleaseGate>,
}

impl ReleaseTracker {
    pub fn new() -> Self {
        Self { gates: Vec::new() }
    }

    pub fn record_release(&mut self, gate: ReleaseGate) {
        self.gates.push(gate);
    }

    pub fn list(&self) -> &[ReleaseGate] {
        &self.gates
    }
}
