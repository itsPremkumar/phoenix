//! Proactive proposals, reversible decisions, watches, and outcome record types.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReversibilityTier {
    Safe,
    Reversible,
    EffortToReverse,
    Irreversible,
}

impl ReversibilityTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReversibilityTier::Safe => "safe",
            ReversibilityTier::Reversible => "reversible",
            ReversibilityTier::EffortToReverse => "effort_to_reverse",
            ReversibilityTier::Irreversible => "irreversible",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "safe" => Some(ReversibilityTier::Safe),
            "reversible" => Some(ReversibilityTier::Reversible),
            "effort_to_reverse" => Some(ReversibilityTier::EffortToReverse),
            "irreversible" => Some(ReversibilityTier::Irreversible),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalKind {
    OpenThread,
    CreateAutomation,
    WriteMemory,
    RunToolApproval,
    ShowBrief,
}

impl ProposalKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProposalKind::OpenThread => "open_thread",
            ProposalKind::CreateAutomation => "create_automation",
            ProposalKind::WriteMemory => "write_memory",
            ProposalKind::RunToolApproval => "run_tool_approval",
            ProposalKind::ShowBrief => "show_brief",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "open_thread" => Some(ProposalKind::OpenThread),
            "create_automation" => Some(ProposalKind::CreateAutomation),
            "write_memory" => Some(ProposalKind::WriteMemory),
            "run_tool_approval" => Some(ProposalKind::RunToolApproval),
            "show_brief" => Some(ProposalKind::ShowBrief),
            _ => None,
        }
    }
    pub fn tier_ceiling(&self) -> ReversibilityTier {
        match self {
            ProposalKind::OpenThread | ProposalKind::ShowBrief => ReversibilityTier::Safe,
            ProposalKind::WriteMemory | ProposalKind::CreateAutomation => {
                ReversibilityTier::Reversible
            }
            ProposalKind::RunToolApproval => ReversibilityTier::EffortToReverse,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub kind: ProposalKind,
    pub label: String,
    pub tier: ReversibilityTier,
    #[serde(default)]
    pub args: serde_json::Value,
}

impl Proposal {
    pub fn new(
        kind: ProposalKind,
        label: impl Into<String>,
        requested: ReversibilityTier,
        args: serde_json::Value,
    ) -> Self {
        let ceiling = kind.tier_ceiling();
        Proposal {
            kind,
            label: label.into(),
            tier: if requested > ceiling {
                ceiling
            } else {
                requested
            },
            args,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Proposals(pub Vec<Proposal>);

impl Proposals {
    pub fn highest_tier(&self) -> ReversibilityTier {
        self.0
            .iter()
            .map(|proposal| proposal.tier)
            .max()
            .unwrap_or(ReversibilityTier::Safe)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Pending,
    Accepted,
    Rejected,
    Ignored,
    Snoozed,
    Expired,
}

impl ItemStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ItemStatus::Pending => "pending",
            ItemStatus::Accepted => "accepted",
            ItemStatus::Rejected => "rejected",
            ItemStatus::Ignored => "ignored",
            ItemStatus::Snoozed => "snoozed",
            ItemStatus::Expired => "expired",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(ItemStatus::Pending),
            "accepted" => Some(ItemStatus::Accepted),
            "rejected" => Some(ItemStatus::Rejected),
            "ignored" => Some(ItemStatus::Ignored),
            "snoozed" => Some(ItemStatus::Snoozed),
            "expired" => Some(ItemStatus::Expired),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactiveItem {
    pub id: String,
    pub owner_id: Option<String>,
    pub kind: String,
    pub severity: String,
    pub tier: String,
    pub signature: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub rationale: String,
    pub judged_by: String,
    #[serde(default)]
    pub proposals: Proposals,
    pub status: String,
    pub created_at: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    pub decision_note: Option<String>,
    pub snooze_until: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchMetric {
    PendingApprovals,
    FailedRuns1h,
    FailedRuns24h,
    CompletedRuns24h,
    PendingItems,
    ItemsToday,
}

impl WatchMetric {
    pub fn as_str(&self) -> &'static str {
        match self {
            WatchMetric::PendingApprovals => "pending_approvals",
            WatchMetric::FailedRuns1h => "failed_runs_1h",
            WatchMetric::FailedRuns24h => "failed_runs_24h",
            WatchMetric::CompletedRuns24h => "completed_runs_24h",
            WatchMetric::PendingItems => "pending_items",
            WatchMetric::ItemsToday => "items_today",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending_approvals" => Some(WatchMetric::PendingApprovals),
            "failed_runs_1h" => Some(WatchMetric::FailedRuns1h),
            "failed_runs_24h" => Some(WatchMetric::FailedRuns24h),
            "completed_runs_24h" => Some(WatchMetric::CompletedRuns24h),
            "pending_items" => Some(WatchMetric::PendingItems),
            "items_today" => Some(WatchMetric::ItemsToday),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchOp {
    Gt,
    Gte,
    Lt,
    Lte,
}

impl WatchOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            WatchOp::Gt => "gt",
            WatchOp::Gte => "gte",
            WatchOp::Lt => "lt",
            WatchOp::Lte => "lte",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "gt" => Some(WatchOp::Gt),
            "gte" => Some(WatchOp::Gte),
            "lt" => Some(WatchOp::Lt),
            "lte" => Some(WatchOp::Lte),
            _ => None,
        }
    }
    pub fn holds(&self, value: f64, threshold: f64) -> bool {
        match self {
            WatchOp::Gt => value > threshold,
            WatchOp::Gte => value >= threshold,
            WatchOp::Lt => value < threshold,
            WatchOp::Lte => value <= threshold,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchRule {
    pub id: String,
    #[serde(default)]
    pub owner_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub metric: WatchMetric,
    pub op: WatchOp,
    pub threshold: f64,
    pub cooldown_minutes: u32,
    pub severity: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub system: bool,
    pub created_at: String,
    #[serde(default)]
    pub last_triggered_at: Option<String>,
}

fn default_true() -> bool {
    true
}

impl WatchRule {
    pub fn condition_holds(&self, value: f64) -> bool {
        self.enabled && self.op.holds(value, self.threshold)
    }
}

pub fn system_watches(now: chrono::DateTime<chrono::Utc>) -> Vec<WatchRule> {
    let created_at = now.to_rfc3339();
    let watch = |name: &str,
                 description: &str,
                 metric: WatchMetric,
                 op: WatchOp,
                 threshold: f64,
                 severity: &str| {
        WatchRule {
            id: format!("system-{}", name),
            owner_id: None,
            name: name.to_string(),
            description: description.to_string(),
            metric,
            op,
            threshold,
            cooldown_minutes: 120,
            severity: severity.to_string(),
            enabled: true,
            system: true,
            created_at: created_at.clone(),
            last_triggered_at: None,
        }
    };
    vec![
        watch(
            "approval-queue",
            "Tell me when approvals start piling up unread",
            WatchMetric::PendingApprovals,
            WatchOp::Gte,
            3.0,
            "urgent",
        ),
        watch(
            "runs-failing",
            "Tell me when runs start failing repeatedly",
            WatchMetric::FailedRuns1h,
            WatchOp::Gte,
            3.0,
            "notable",
        ),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunOutcome {
    pub run_id: String,
    pub thread_id: String,
    pub state: String,
    pub input: String,
    pub error: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaitingApproval {
    pub id: String,
    pub run_id: String,
    pub tool: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindDecisionCounts {
    pub kind: String,
    pub accepted: u32,
    pub rejected: u32,
    pub ignored: u32,
    pub snoozed: u32,
}
