//! Apex executive steering loops and autonomous directives.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApexDirective {
    pub directive_id: String,
    pub company_id: String,
    pub title: String,
    pub priority: String,
    pub status: String,
    pub outcome: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl ApexDirective {
    pub fn new(
        id: impl Into<String>,
        company_id: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            directive_id: id.into(),
            company_id: company_id.into(),
            title: title.into(),
            priority: "high".into(),
            status: "active".into(),
            outcome: None,
            created_at: Utc::now(),
        }
    }
}
