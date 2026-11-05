//! Release tracking and canary deployment gates.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseGate {
    pub gate_id: String,
    pub name: String,
    pub passed: bool,
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseTracker {
    pub release_id: String,
    pub company_id: String,
    pub version: String,
    pub status: String,
    pub gates: Vec<ReleaseGate>,
    pub created_at: DateTime<Utc>,
}

impl ReleaseTracker {
    pub fn new(
        id: impl Into<String>,
        company_id: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            release_id: id.into(),
            company_id: company_id.into(),
            version: version.into(),
            status: "staged".into(),
            gates: vec![
                ReleaseGate {
                    gate_id: "gate-build".into(),
                    name: "Compilation & Zero Warnings".into(),
                    passed: true,
                    checks: vec!["cargo check".into()],
                },
                ReleaseGate {
                    gate_id: "gate-test".into(),
                    name: "Automated Suite Verification".into(),
                    passed: true,
                    checks: vec!["integration test".into()],
                },
            ],
            created_at: Utc::now(),
        }
    }
}
