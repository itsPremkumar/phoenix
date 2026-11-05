//! Company aggregate and organization domain models.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Charter {
    pub mission: String,
    pub vision: String,
    pub values: Vec<String>,
    pub constraints: Vec<String>,
    pub autonomy_tier: String,
    pub budget_daily_usd: Option<f64>,
    pub budget_total_usd: Option<f64>,
    pub currency: String,
}

impl Default for Charter {
    fn default() -> Self {
        Self {
            mission: "Build autonomous multi-agent operating systems that empower human engineers."
                .into(),
            vision: "A resilient, self-healing network of specialized intelligent agents.".into(),
            values: vec![
                "Autonomy".into(),
                "Verification".into(),
                "Transparency".into(),
            ],
            constraints: vec![
                "Never delete human code".into(),
                "Strict security gates".into(),
            ],
            autonomy_tier: "T2_collaborative".into(),
            budget_daily_usd: Some(100.0),
            budget_total_usd: Some(5000.0),
            currency: "USD".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Department {
    pub id: String,
    pub name: String,
    pub description: String,
    pub lead_agent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyRole {
    pub role_id: String,
    pub title: String,
    pub department: String,
    pub responsibilities: Vec<String>,
    pub required_capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Employment {
    pub employment_id: String,
    pub bot_name: String,
    pub role_id: String,
    pub department_id: String,
    pub employment_type: String,
    pub status: String,
    pub performance_score: Option<f64>,
    pub hired_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanySpec {
    pub company_id: String,
    pub name: String,
    pub slug: String,
    pub archetype: String,
    pub description: String,
    pub state: String,
    pub charter: Charter,
    pub departments: Vec<Department>,
    pub roles: Vec<CompanyRole>,
    pub employments: Vec<Employment>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl CompanySpec {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        archetype: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        let n = name.into();
        let slug = n.to_lowercase().replace(' ', "-");
        Self {
            company_id: id.into(),
            name: n,
            slug,
            archetype: archetype.into(),
            description: String::new(),
            state: "active".into(),
            charter: Charter::default(),
            departments: Vec::new(),
            roles: Vec::new(),
            employments: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }
}
