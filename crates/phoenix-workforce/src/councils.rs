//! Specialist councils and consensus deliberations.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouncilCase {
    pub case_id: String,
    pub topic: String,
    pub specialists: Vec<String>,
    pub outcome: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct CouncilRegistry {
    cases: Vec<CouncilCase>,
}

impl CouncilRegistry {
    pub fn new() -> Self {
        Self { cases: Vec::new() }
    }

    pub fn submit_case(&mut self, topic: &str, specialists: Vec<String>) -> CouncilCase {
        let entry = CouncilCase {
            case_id: format!("case_{}", Utc::now().timestamp_micros()),
            topic: topic.to_string(),
            specialists,
            outcome: None,
            created_at: Utc::now(),
        };
        self.cases.push(entry.clone());
        entry
    }

    pub fn list(&self) -> &[CouncilCase] {
        &self.cases
    }
}
