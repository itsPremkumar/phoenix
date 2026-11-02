//! Cryptographic evidence ledger for runtime governance.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceRecord {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub statement: String,
    pub source: String,
    pub verified: bool,
}

#[derive(Debug, Clone, Default)]
pub struct EvidenceLedger {
    records: Vec<EvidenceRecord>,
}

impl EvidenceLedger {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    pub fn record(&mut self, statement: &str, source: &str, verified: bool) -> EvidenceRecord {
        let entry = EvidenceRecord {
            id: format!("ev_{}", Utc::now().timestamp_micros()),
            timestamp: Utc::now(),
            statement: statement.to_string(),
            source: source.to_string(),
            verified,
        };
        self.records.push(entry.clone());
        entry
    }

    pub fn list(&self) -> &[EvidenceRecord] {
        &self.records
    }
}
