use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    Manager,
    Member,
    Viewer,
}

impl Role {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "owner" => Self::Owner,
            "admin" => Self::Admin,
            "manager" => Self::Manager,
            "member" => Self::Member,
            "viewer" => Self::Viewer,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Manager => "manager",
            Self::Member => "member",
            Self::Viewer => "viewer",
        }
    }

    pub fn allows(self, capability: Capability) -> bool {
        match capability {
            Capability::View => true,
            Capability::ManageCompany => matches!(self, Self::Owner | Self::Admin),
            Capability::ManageBoard => matches!(self, Self::Owner | Self::Admin | Self::Manager),
            Capability::PostMessage => {
                matches!(
                    self,
                    Self::Owner | Self::Admin | Self::Manager | Self::Member
                )
            }
            Capability::RunSession => matches!(self, Self::Owner | Self::Admin | Self::Manager),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    View,
    ManageCompany,
    ManageBoard,
    PostMessage,
    RunSession,
}

impl Capability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::ManageCompany => "manage_company",
            Self::ManageBoard => "manage_board",
            Self::PostMessage => "post_message",
            Self::RunSession => "run_session",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub role: Role,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompanyPolicy {
    pub autonomy_tier: String,
    pub daily_budget_usd: f64,
    pub approval_threshold_usd: f64,
    pub allowed_tools: Vec<String>,
    pub require_review_before_done: bool,
}

impl Default for CompanyPolicy {
    fn default() -> Self {
        Self {
            autonomy_tier: "T2_collaborative".into(),
            daily_budget_usd: 100.0,
            approval_threshold_usd: 25.0,
            allowed_tools: Vec::new(),
            require_review_before_done: true,
        }
    }
}

impl CompanyPolicy {
    pub fn validate(&self) -> Result<(), String> {
        let tiers = ["T1_supervised", "T2_collaborative", "T3_autonomous"];
        if !tiers.contains(&self.autonomy_tier.as_str()) {
            return Err(format!("autonomy tier must be one of {}", tiers.join(", ")));
        }
        if !self.daily_budget_usd.is_finite() || self.daily_budget_usd < 0.0 {
            return Err("daily budget must be a finite non-negative number".into());
        }
        if !self.approval_threshold_usd.is_finite() || self.approval_threshold_usd < 0.0 {
            return Err("approval threshold must be a finite non-negative number".into());
        }
        if self.approval_threshold_usd > self.daily_budget_usd {
            return Err("approval threshold cannot exceed the daily budget".into());
        }
        Ok(())
    }
}
