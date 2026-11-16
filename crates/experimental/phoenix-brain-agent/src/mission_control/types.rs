use chrono::{DateTime, Utc};

#[derive(Debug, Clone)]
pub enum McInboxDetail {}

#[derive(Debug, Clone)]
pub struct McInboxItem {
    pub id: String,
    pub label: String,
    pub summary: String,
    pub kind: McInboxKind,
    pub source: String,
    pub created_at: DateTime<Utc>,
    pub detail: Option<McInboxDetail>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McInboxKind {
    ProposedTool,
    ProposedCommand,
    ProposedSkill,
}

impl McInboxKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ProposedTool => "tool",
            Self::ProposedCommand => "command",
            Self::ProposedSkill => "skill",
        }
    }
}

#[derive(Debug, Clone)]
pub struct McActivity {
    pub timestamp: Option<DateTime<Utc>>,
    pub detail: String,
    pub level: McActivityLevel,
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McActivityLevel {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct McScheduleItem {
    pub id: String,
    pub label: String,
    pub schedule: String,
    pub kind: McScheduleKind,
    pub awaiting_user: bool,
    pub prompt: String,
    pub deliver_to: Option<String>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub enabled: bool,
    pub profile_name: Option<String>,
    pub last_run_status: Option<String>,
    pub last_run_cost: Option<f64>,
    pub last_run_duration_secs: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McScheduleKind {
    Cron,
    PendingApproval,
}

impl McScheduleKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Cron => "cron",
            Self::PendingApproval => "approval",
        }
    }
}

#[derive(Debug, Clone)]
pub struct McToolStat {
    pub name: String,
    pub total: i64,
    pub failures: i64,
    pub fail_rate: f64,
}

#[derive(Debug, Clone)]
pub struct McBrainFile {
    pub name: String,
    pub kb: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeWindow {
    Day,
    Week,
    Month,
    #[default]
    All,
}

impl TimeWindow {
    pub fn since_epoch(self) -> Option<i64> {
        let now = chrono::Utc::now().timestamp();
        match self {
            TimeWindow::Day => Some(now - 86_400),
            TimeWindow::Week => Some(now - 7 * 86_400),
            TimeWindow::Month => Some(now - 30 * 86_400),
            TimeWindow::All => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct McPhantomStats {
    pub total: i64,
    pub resolved: i64,
    pub resolved_pct: f64,
    pub by_model: Vec<(String, i64, i64)>,
}

#[derive(Debug, Clone, Default)]
pub struct McStreamingStats {
    pub total: i64,
    pub total_tools: i64,
    pub by_model: Vec<(String, i64)>,
}

#[derive(Debug, Clone, Default)]
pub struct McBrainVerifyStats {
    pub passes: i64,
    pub rollbacks: i64,
    pub fail_closed: i64,
}

#[derive(Debug, Clone, Default)]
pub struct McModelToolStat {
    pub model: String,
    pub total: i64,
    pub failures: i64,
    pub fail_rate: f64,
}

#[derive(Debug, Clone, Default)]
pub struct McAnalytics {
    pub tool_total_calls: i64,
    pub tool_total_fails: i64,
    pub top_tools: Vec<McToolStat>,
    pub flakiest_tools: Vec<McToolStat>,
    pub rsi_applied_total: i64,
    pub rsi_last_call_ts: Option<i64>,
    pub tool_events_since_rsi: i64,
    pub rsi_top_dimensions: Vec<(String, i64)>,
    pub brain_files: Vec<McBrainFile>,
    pub brain_total_kb: f64,
    pub phantom: McPhantomStats,
    pub streaming: McStreamingStats,
    pub brain_verify: McBrainVerifyStats,
    pub model_tools: Vec<McModelToolStat>,
    pub decisions: Vec<McDecisionStat>,
}

#[derive(Debug, Clone, Default)]
pub struct McDecisionStat {
    pub tier_id: String,
    pub calls: i64,
    pub would_hit: i64,
    pub live_hit: i64,
}
