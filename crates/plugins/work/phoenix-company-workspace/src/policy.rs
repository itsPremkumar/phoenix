//! Company policy and membership.
//!
//! A company carries its own operating envelope - autonomy tier, budget,
//! approval threshold, allowed tools - and its own member roles. Policy is data
//! per company, never a global switch, so two companies on one host can run at
//! different autonomy levels.

use serde::{Deserialize, Serialize};

/// What a member is allowed to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Full control of the company.
    Owner,
    /// Everything except deletion and ownership transfer.
    Admin,
    /// Board and pods, no company settings.
    Manager,
    /// Works the board and posts in rooms.
    Member,
    /// Read-only.
    Viewer,
}

impl Role {
    /// Parse a label.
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

    /// A stable label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Manager => "manager",
            Self::Member => "member",
            Self::Viewer => "viewer",
        }
    }

    /// Whether this role may perform one capability.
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

/// One guarded operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// Read any surface.
    View,
    /// Change company settings, policy or membership.
    ManageCompany,
    /// Create, move or assign cards.
    ManageBoard,
    /// Post in a room.
    PostMessage,
    /// Open or conclude a group session.
    RunSession,
}

impl Capability {
    /// A stable label used in errors and audit entries.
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

/// A human member of one company.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Stable member id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Role.
    pub role: Role,
}

/// A company's operating envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompanyPolicy {
    /// T1_supervised, T2_collaborative or T3_autonomous.
    pub autonomy_tier: String,
    /// Daily spend ceiling in USD.
    pub daily_budget_usd: f64,
    /// Spend that needs human approval.
    pub approval_threshold_usd: f64,
    /// Tools the company may use. Empty means the inherited set.
    pub allowed_tools: Vec<String>,
    /// Whether a card must pass review before Done.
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
    /// Validate the envelope.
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
