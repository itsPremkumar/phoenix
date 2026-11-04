//! Company OS structures and organizational hierarchy.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Department {
    pub id: String,
    pub name: String,
    pub mission: String,
    pub head_agent_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanySpec {
    pub id: String,
    pub name: String,
    pub industry: String,
    pub departments: Vec<Department>,
    pub created_at: DateTime<Utc>,
}
