use async_trait::async_trait;
use phoenix_core::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const COMPANY_STORE_SCHEMA_VERSION: u32 = 1;

pub fn new_id(prefix: &str) -> String {
    phoenix_core::ids::short_id(prefix, 10)
}

pub fn now_ts() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

/// Timestamp fields in a company document are epoch seconds (`now_ts`), but
/// legacy documents written before that convention may still hold RFC3339
/// strings. Accept both shapes and reject anything else with a clear error.
mod timestamp {
    use std::fmt;

    use serde::de::{self, Deserializer, Visitor};

    pub fn deserialize<'de, D>(deserializer: D) -> Result<f64, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(Timestamp)
    }

    pub fn deserialize_option<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_option(OptionalTimestamp)
    }

    struct Timestamp;

    impl<'de> Visitor<'de> for Timestamp {
        type Value = f64;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("epoch seconds as a number or an RFC3339 timestamp string")
        }

        fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
            Ok(value)
        }

        fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
            Ok(value as f64)
        }

        fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
            Ok(value as f64)
        }

        fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
            chrono::DateTime::parse_from_rfc3339(value.trim())
                .map(|parsed| parsed.timestamp_millis() as f64 / 1000.0)
                .map_err(|error| {
                    E::custom(format!(
                        "invalid timestamp '{value}': expected epoch seconds as a number or an RFC3339 timestamp ({error})"
                    ))
                })
        }
    }

    struct OptionalTimestamp;

    impl<'de> Visitor<'de> for OptionalTimestamp {
        type Value = Option<f64>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("null, epoch seconds as a number, or an RFC3339 timestamp string")
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_any(Timestamp).map(Some)
        }
    }
}

pub mod basis {
    pub const MEASURED: &str = "measured";
    pub const SEED: &str = "seed";
    pub const UNMEASURED: &str = "unmeasured";
    pub const DERIVED: &str = "derived";
}

pub mod state {
    pub const DRAFT: &str = "draft";
    pub const HIRING: &str = "hiring";
    pub const ACTIVE: &str = "active";
    pub const DEGRADED: &str = "degraded";
    pub const PAUSED: &str = "paused";
    pub const STOPPED: &str = "stopped";
    pub const ARCHIVED: &str = "archived";
}

pub mod tier {
    pub const T0_OBSERVE: &str = "T0_observe";
    pub const T1_ADVISE: &str = "T1_advise";
    pub const T2_EXECUTE_ROUTINE: &str = "T2_execute_routine";
    pub const T3_SELF_DIRECT: &str = "T3_self_direct";
    pub const T4_AUTONOMOUS: &str = "T4_autonomous";
}

pub fn tier_rank(value: &str) -> Option<u8> {
    Some(match value.trim() {
        tier::T0_OBSERVE => 0,
        tier::T1_ADVISE => 1,
        tier::T2_EXECUTE_ROUTINE => 2,
        tier::T3_SELF_DIRECT => 3,
        tier::T4_AUTONOMOUS => 4,
        _ => return None,
    })
}

pub fn clearance_rank(value: &str) -> Option<u8> {
    value
        .as_bytes()
        .get(1)
        .copied()
        .filter(|b| (b'1'..=b'5').contains(b))
        .map(|b| b - b'0')
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Charter {
    #[serde(default)]
    pub mission: String,
    #[serde(default)]
    pub vision: String,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default = "default_tier")]
    pub autonomy_tier: String,
    #[serde(default)]
    pub budget_total_usd: Option<f64>,
    #[serde(default)]
    pub budget_daily_usd: Option<f64>,
    #[serde(default = "default_currency")]
    pub currency: String,
}

fn default_tier() -> String {
    tier::T1_ADVISE.to_string()
}

fn default_currency() -> String {
    "USD".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyResult {
    #[serde(default = "kr_id")]
    pub key_result_id: String,
    pub title: String,
    #[serde(default = "default_unit")]
    pub unit: String,
    #[serde(default)]
    pub baseline: Option<f64>,
    #[serde(default)]
    pub target: Option<f64>,
    #[serde(default)]
    pub current: Option<f64>,
    #[serde(default = "unmeasured")]
    pub current_basis: String,
    #[serde(default = "yes")]
    pub higher_is_better: bool,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub measured_at: Option<f64>,
    #[serde(default)]
    pub source_kpi_id: Option<String>,
    #[serde(default)]
    pub source_board_id: Option<String>,
    #[serde(default)]
    pub source_column: Option<String>,
}

fn kr_id() -> String {
    new_id("kr")
}

fn default_unit() -> String {
    "%".into()
}

fn unmeasured() -> String {
    basis::UNMEASURED.to_string()
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Objective {
    #[serde(default = "obj_id")]
    pub objective_id: String,
    pub title: String,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub key_results: Vec<KeyResult>,
    #[serde(default = "active_objective")]
    pub status: String,
    #[serde(default)]
    pub owner_unit_id: Option<String>,
    #[serde(default)]
    pub project_ids: Vec<String>,
    #[serde(default = "now_ts", deserialize_with = "timestamp::deserialize")]
    pub created_at: f64,
}

fn obj_id() -> String {
    new_id("obj")
}

fn active_objective() -> String {
    "active".into()
}

impl Objective {
    pub fn progress_percent(&self) -> Option<f64> {
        let measurable: Vec<&KeyResult> = self
            .key_results
            .iter()
            .filter(|kr| kr.current.is_some() && kr.target.is_some())
            .collect();
        if measurable.is_empty() {
            return None;
        }
        let mut total = 0.0_f64;
        for kr in &measurable {
            let start = kr.baseline.unwrap_or(kr.target.unwrap_or(0.0));
            let target = kr.target.unwrap_or(0.0);
            if target == start {
                continue;
            }
            let frac = (kr.current.unwrap_or(0.0) - start) / (target - start);
            total += if kr.higher_is_better { frac } else { -frac };
        }
        let score = (total / measurable.len() as f64).clamp(0.0, 1.0) * 100.0;
        Some((score * 10.0).round() / 10.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Role {
    #[serde(default = "role_id")]
    pub role_id: String,
    pub title: String,
    #[serde(default = "l1")]
    pub clearance: String,
    #[serde(default)]
    pub responsibilities: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub decision_authority: Vec<String>,
    #[serde(default = "default_max_assignments")]
    pub max_concurrent_assignments: u32,
    #[serde(default)]
    pub bot_template: Option<String>,
}

fn role_id() -> String {
    new_id("role")
}

fn l1() -> String {
    "L1_WORKER".into()
}

fn default_max_assignments() -> u32 {
    3
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrgUnit {
    #[serde(default = "unit_id")]
    pub unit_id: String,
    pub name: String,
    #[serde(default = "department_kind")]
    pub kind: String,
    #[serde(default)]
    pub parent_unit_id: Option<String>,
    #[serde(default)]
    pub lead_agent_handle: Option<String>,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default)]
    pub board_id: Option<String>,
    #[serde(default)]
    pub role_id: Option<String>,
}

fn unit_id() -> String {
    new_id("unit")
}

fn department_kind() -> String {
    "department".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Employment {
    #[serde(default = "emp_id")]
    pub employment_id: String,
    #[serde(alias = "bot_name")]
    pub agent_handle: String,
    #[serde(default = "employee_type")]
    pub employment_type: String,
    #[serde(default = "active_status")]
    pub status: String,
    #[serde(default)]
    pub role_id: Option<String>,
    #[serde(default)]
    pub unit_id: Option<String>,
    #[serde(default)]
    pub reports_to_handle: Option<String>,
    #[serde(default = "now_ts", deserialize_with = "timestamp::deserialize")]
    pub hired_at: f64,
    #[serde(default)]
    pub backup_agent_handle: Option<String>,
    #[serde(default = "review_cadence")]
    pub review_cadence_days: i64,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub last_review_at: Option<f64>,
    #[serde(default)]
    pub performance_score: Option<f64>,
    #[serde(default = "unmeasured")]
    pub performance_basis: String,
    #[serde(default)]
    pub notes: String,
}

fn emp_id() -> String {
    new_id("emp")
}

fn employee_type() -> String {
    "employee".into()
}

fn active_status() -> String {
    "active".into()
}

fn review_cadence() -> i64 {
    30
}

impl Employment {
    pub fn is_active(&self) -> bool {
        matches!(self.status.as_str(), "active" | "probation")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Accountability {
    #[serde(default = "acct_id")]
    pub accountability_id: String,
    pub title: String,
    #[serde(default)]
    pub unit_id: Option<String>,
    pub primary_agent_handle: String,
    #[serde(default)]
    pub backup_agent_handle: Option<String>,
    #[serde(default)]
    pub escalation_agent_handle: Option<String>,
    #[serde(default = "active_status")]
    pub status: String,
    #[serde(default)]
    pub active_agent_handle: Option<String>,
    #[serde(default)]
    pub scope: Vec<String>,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub last_reviewed_at: Option<f64>,
    #[serde(default)]
    pub failover_reason: String,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub failover_at: Option<f64>,
}

fn acct_id() -> String {
    new_id("acct")
}

impl Accountability {
    pub fn active_or_primary(&self) -> &str {
        self.active_agent_handle
            .as_deref()
            .unwrap_or(&self.primary_agent_handle)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    #[serde(default = "appr_id")]
    pub approval_id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default = "pending_status")]
    pub status: String,
    #[serde(default = "company_actor")]
    pub requested_by: String,
    #[serde(default = "now_ts", deserialize_with = "timestamp::deserialize")]
    pub requested_at: f64,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub decided_at: Option<f64>,
    #[serde(default)]
    pub decided_by: Option<String>,
    #[serde(default)]
    pub decision_note: String,
}

fn appr_id() -> String {
    new_id("appr")
}

fn pending_status() -> String {
    "pending".into()
}

fn company_actor() -> String {
    "company_loop".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectLink {
    pub project_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub lead_agent_handle: Option<String>,
    #[serde(default)]
    pub objective_ids: Vec<String>,
    #[serde(default = "unknown_status")]
    pub status: String,
    #[serde(default = "unmeasured")]
    pub status_basis: String,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub last_synced_at: Option<f64>,
}

fn unknown_status() -> String {
    "unknown".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkItemLink {
    pub task_id: String,
    pub board_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub assignee_agent_handle: Option<String>,
    #[serde(default = "todo_column")]
    pub column: String,
    #[serde(default = "medium_priority")]
    pub priority: String,
    #[serde(default)]
    pub objective_id: Option<String>,
    #[serde(default)]
    pub definition_of_done: Vec<String>,
    #[serde(default)]
    pub cost_usd: Option<f64>,
    #[serde(default = "unmeasured")]
    pub cost_basis: String,
    #[serde(default)]
    pub evidence_run_ids: Vec<String>,
}

fn todo_column() -> String {
    "todo".into()
}

fn medium_priority() -> String {
    "medium".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupLink {
    pub room_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub unit_id: Option<String>,
    #[serde(default)]
    pub member_agent_handles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScheduleLink {
    pub schedule_id: String,
    #[serde(default = "scheduler_backend")]
    pub backend: String,
    #[serde(default)]
    pub backend_task_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub recurrence: String,
    #[serde(default)]
    pub owner_agent_handle: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub next_run_at: Option<f64>,
}

fn scheduler_backend() -> String {
    "scheduler".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoopPolicy {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "interval_seconds")]
    pub interval_seconds: i64,
    #[serde(default = "max_actions")]
    pub max_actions_per_tick: i64,
    #[serde(default)]
    pub daily_cost_ceiling_usd: Option<f64>,
    #[serde(default = "no_progress_tolerance")]
    pub no_progress_tolerance: i64,
    #[serde(default = "storm_threshold")]
    pub failure_storm_threshold: f64,
    #[serde(default = "storm_window")]
    pub failure_storm_window: usize,
    #[serde(default = "daily_cadence")]
    pub standup_cadence: String,
    #[serde(default = "weekly_cadence")]
    pub review_cadence: String,
    #[serde(default = "monthly_cadence")]
    pub okr_cadence: String,
    #[serde(default = "quarterly_cadence")]
    pub board_cadence: String,
}

fn interval_seconds() -> i64 {
    60
}

fn max_actions() -> i64 {
    8
}

fn no_progress_tolerance() -> i64 {
    3
}

fn storm_threshold() -> f64 {
    0.4
}

fn storm_window() -> usize {
    20
}

fn daily_cadence() -> String {
    "daily".into()
}

fn weekly_cadence() -> String {
    "weekly".into()
}

fn monthly_cadence() -> String {
    "monthly".into()
}

fn quarterly_cadence() -> String {
    "quarterly".into()
}

impl Default for LoopPolicy {
    fn default() -> Self {
        serde_json::from_value(Value::Object(Default::default()))
            .expect("every loop-policy field has a default")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CostLedger {
    #[serde(default)]
    pub spent_today_usd: Option<f64>,
    #[serde(default)]
    pub spent_total_usd: Option<f64>,
    #[serde(default)]
    pub budget_daily_usd: Option<f64>,
    #[serde(default)]
    pub budget_total_usd: Option<f64>,
    #[serde(default)]
    pub measured_run_ids: Vec<String>,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub last_measured_at: Option<f64>,
    #[serde(default)]
    pub measured_run_count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickRecord {
    #[serde(default = "tick_id")]
    pub tick_id: String,
    pub company_id: String,
    #[serde(default = "now_ts", deserialize_with = "timestamp::deserialize")]
    pub started_at: f64,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub finished_at: Option<f64>,
    #[serde(default)]
    pub duration_ms: Option<f64>,
    #[serde(default = "idle_outcome")]
    pub outcome: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub dispatched: Vec<Value>,
    #[serde(default)]
    pub deferred: Vec<Value>,
    #[serde(default)]
    pub failures: Vec<Value>,
    #[serde(default)]
    pub cost_usd: Option<f64>,
    #[serde(default = "unmeasured")]
    pub cost_basis: String,
    #[serde(default)]
    pub observed: Value,
}

fn tick_id() -> String {
    new_id("tick")
}

fn idle_outcome() -> String {
    "idle".into()
}

impl Default for TickRecord {
    fn default() -> Self {
        serde_json::from_value(serde_json :: json ! ({ "company_id" : "" }))
            .expect("tick fields have defaults")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CompanyMetrics {
    pub headcount: i64,
    pub active_headcount: i64,
    pub project_count: i64,
    pub active_project_count: i64,
    pub open_work_items: i64,
    pub blocked_work_items: i64,
    pub in_review_work_items: i64,
    pub completed_work_items: i64,
    pub room_count: i64,
    pub schedule_count: i64,
    pub objective_count: i64,
    pub pending_approvals: i64,
    pub health_percent: Option<f64>,
    #[serde(default = "unmeasured")]
    pub health_basis: String,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub measured_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompanyDoc {
    #[serde(default = "co_id")]
    pub company_id: String,
    #[serde(default = "default_owner")]
    pub owner_id: String,
    pub name: String,
    #[serde(default = "company_archetype")]
    pub archetype: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "draft_state")]
    pub state: String,
    #[serde(default)]
    pub charter: Charter,
    #[serde(default)]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub units: Vec<OrgUnit>,
    #[serde(default)]
    pub employments: Vec<Employment>,
    #[serde(default)]
    pub accountabilities: Vec<Accountability>,
    #[serde(default)]
    pub objectives: Vec<Objective>,
    #[serde(default)]
    pub projects: Vec<ProjectLink>,
    #[serde(default)]
    pub work_items: Vec<WorkItemLink>,
    #[serde(default)]
    pub groups: Vec<GroupLink>,
    #[serde(default)]
    pub schedules: Vec<ScheduleLink>,
    #[serde(default)]
    pub board_goal_id: Option<String>,
    #[serde(default)]
    pub loop_policy: LoopPolicy,
    #[serde(default)]
    pub cost: CostLedger,
    #[serde(default)]
    pub approvals: Vec<ApprovalRequest>,
    #[serde(default)]
    pub consecutive_no_progress_ticks: i64,
    #[serde(default)]
    pub recent_outcomes: Vec<String>,
    #[serde(default)]
    pub last_ritual_at: Value,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub legacy_figures_imported_at: Option<f64>,
    #[serde(default = "now_ts", deserialize_with = "timestamp::deserialize")]
    pub created_at: f64,
    #[serde(default = "now_ts", deserialize_with = "timestamp::deserialize")]
    pub updated_at: f64,
    #[serde(default, deserialize_with = "timestamp::deserialize_option")]
    pub archived_at: Option<f64>,
    #[serde(default = "schema_version")]
    pub revision: u32,
}

fn co_id() -> String {
    new_id("co")
}

fn default_owner() -> String {
    "default".into()
}

fn company_archetype() -> String {
    "company".into()
}

fn draft_state() -> String {
    state::DRAFT.into()
}

fn schema_version() -> u32 {
    COMPANY_STORE_SCHEMA_VERSION
}

impl CompanyDoc {
    pub fn from_legacy_row(
        company_id: &str,
        owner_id: &str,
        name: &str,
        charter_text: &str,
        row_state: &str,
        created_at: &str,
    ) -> Self {
        let created = chrono::DateTime::parse_from_rfc3339(created_at)
            .map(|parsed| parsed.timestamp_millis() as f64 / 1000.0)
            .unwrap_or_else(|_| now_ts());
        let state_value = if row_state == "archived" {
            state::ARCHIVED
        } else {
            state::ACTIVE
        };
        Self {
            company_id: company_id.to_string(),
            owner_id: owner_id.to_string(),
            name: name.to_string(),
            archetype: "unknown".into(),
            description: String::new(),
            state: state_value.to_string(),
            charter: Charter {
                mission: charter_text.to_string(),
                ..Charter::default()
            },
            created_at: created,
            updated_at: created,
            ..Self::default_company()
        }
    }
    pub fn default_company() -> Self {
        Self {
            company_id: co_id(),
            owner_id: default_owner(),
            name: String::new(),
            archetype: company_archetype(),
            description: String::new(),
            state: draft_state(),
            charter: Charter::default(),
            roles: Vec::new(),
            units: Vec::new(),
            employments: Vec::new(),
            accountabilities: Vec::new(),
            objectives: Vec::new(),
            projects: Vec::new(),
            work_items: Vec::new(),
            groups: Vec::new(),
            schedules: Vec::new(),
            board_goal_id: None,
            loop_policy: LoopPolicy::default(),
            cost: CostLedger::default(),
            approvals: Vec::new(),
            consecutive_no_progress_ticks: 0,
            recent_outcomes: Vec::new(),
            last_ritual_at: Value::Object(Default::default()),
            legacy_figures_imported_at: None,
            created_at: now_ts(),
            updated_at: now_ts(),
            archived_at: None,
            revision: COMPANY_STORE_SCHEMA_VERSION,
        }
    }
    pub fn touch(&mut self) {
        self.updated_at = now_ts();
    }
    pub fn unit(&self, unit_id: Option<&str>) -> Option<&OrgUnit> {
        let id = unit_id?;
        self.units.iter().find(|unit| unit.unit_id == id)
    }
    pub fn role(&self, role_id: Option<&str>) -> Option<&Role> {
        let id = role_id?;
        self.roles.iter().find(|role| role.role_id == id)
    }
    pub fn employment(&self, agent_handle: &str) -> Option<&Employment> {
        let key = agent_handle.trim().to_lowercase();
        self.employments
            .iter()
            .find(|emp| emp.agent_handle.trim().to_lowercase() == key)
    }
    pub fn employment_mut(&mut self, agent_handle: &str) -> Option<&mut Employment> {
        let key = agent_handle.trim().to_lowercase();
        self.employments
            .iter_mut()
            .find(|emp| emp.agent_handle.trim().to_lowercase() == key)
    }
    pub fn active_employments(&self) -> Vec<&Employment> {
        self.employments
            .iter()
            .filter(|emp| emp.is_active())
            .collect()
    }
    pub fn pending_approvals(&self) -> Vec<&ApprovalRequest> {
        self.approvals
            .iter()
            .filter(|a| a.status == "pending")
            .collect()
    }
    pub fn check_invariants(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen_units: Vec<&str> = Vec::new();
        for unit in &self.units {
            if seen_units.contains(&unit.unit_id.as_str()) {
                problems.push(format!("Duplicate unit id: {}", unit.unit_id));
            }
            seen_units.push(&unit.unit_id);
            if let Some(parent) = unit.parent_unit_id.as_deref() {
                if !seen_units.contains(&parent) {
                    problems.push(format!(
                        "Unit '{}' has unknown parent '{}'",
                        unit.unit_id, parent
                    ));
                }
            }
        }
        let seen_roles: Vec<&str> = self.roles.iter().map(|r| r.role_id.as_str()).collect();
        for emp in &self.employments {
            if let Some(role_id) = emp.role_id.as_deref() {
                if !seen_roles.contains(&role_id) {
                    problems.push(format!(
                        "Employment '{}' references unknown role '{}'",
                        emp.employment_id, role_id
                    ));
                }
            }
            if let Some(unit_id) = emp.unit_id.as_deref() {
                if !seen_units.contains(&unit_id) {
                    problems.push(format!(
                        "Employment '{}' references unknown unit '{}'",
                        emp.employment_id, unit_id
                    ));
                }
            }
            if let Some(manager) = emp.reports_to_handle.as_deref() {
                if self.employment(manager).is_none() {
                    problems.push(format!(
                        "Employment '{}' reports to unknown agent '{}'",
                        emp.employment_id, manager
                    ));
                }
            }
        }
        let seen_objectives: Vec<&str> = self
            .objectives
            .iter()
            .map(|o| o.objective_id.as_str())
            .collect();
        for project in &self.projects {
            for objective_id in &project.objective_ids {
                if !seen_objectives.contains(&objective_id.as_str()) {
                    problems.push(format!(
                        "Project '{}' references unknown objective '{}'",
                        project.project_id, objective_id
                    ));
                }
            }
        }
        for duty in &self.accountabilities {
            if let Some(unit_id) = duty.unit_id.as_deref() {
                if !seen_units.contains(&unit_id) {
                    problems.push(format!(
                        "Accountability '{}' references unknown unit '{}'",
                        duty.accountability_id, unit_id
                    ));
                }
            }
        }
        problems
    }
}

#[async_trait]
pub trait CompanyOsRepository: Send + Sync {
    async fn get_company_doc(&self, owner_id: &str, company_id: &str)
        -> Result<Option<CompanyDoc>>;
    async fn list_company_ids(&self, owner_id: &str) -> Result<Vec<String>>;
    async fn save_company_doc(&self, doc: &CompanyDoc) -> Result<()>;
    async fn delete_company_doc(&self, owner_id: &str, company_id: &str) -> Result<bool>;
    async fn append_company_tick(&self, owner_id: &str, tick: &TickRecord) -> Result<()>;
    async fn list_company_ticks(
        &self,
        owner_id: &str,
        company_id: &str,
        limit: usize,
    ) -> Result<Vec<TickRecord>>;
    async fn append_company_figure(
        &self,
        owner_id: &str,
        figure: &crate::companies::CompanyFigureRow,
    ) -> Result<()>;
    async fn list_company_figures(
        &self,
        owner_id: &str,
        company_id: &str,
        basis: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::companies::CompanyFigureRow>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact payload seeded by `seed/007_company.surql`. It predates the
    /// epoch-seconds convention and stores `hired_at` as RFC3339 strings,
    /// which used to fail `GET /api/companies` with
    /// `invalid type: string "2026-01-01T00:00:00Z", expected f64`.
    const SEEDED_LEGACY_PAYLOAD: &str = r#"{"company_id":"co-phoenix-labs","name":"Phoenix Autonomous Systems","slug":"phoenix-autonomous-systems","archetype":"software_agency","description":"Autonomous multi-agent enterprise software engineering organization.","state":"active","charter":{"mission":"","vision":"","values":[],"constraints":[],"autonomy_tier":"T1_advise","budget_total_usd":null,"budget_daily_usd":null,"currency":"USD"},"departments":[{"id":"dept-eng","name":"Engineering & R&D","description":"Full-stack runtime, plugins, and backend services.","lead_agent":"coder"},{"id":"dept-qa","name":"Verification & Safety","description":"Security reviews, code contracts, and runtime tests.","lead_agent":"reviewer"}],"roles":[{"role_id":"role-lead-dev","title":"Principal Engineer","department":"Engineering & R&D","responsibilities":["Plugin architecture","API routers"],"required_capabilities":["code.write","git.commit"]},{"role_id":"role-qa-lead","title":"Lead Verification Specialist","department":"Verification & Safety","responsibilities":["Zero-deletion checks","Compiler diagnostics"],"required_capabilities":["code.review","test.execute"]}],"employments":[{"employment_id":"emp-coder","bot_name":"coder","role_id":"role-lead-dev","department_id":"dept-eng","employment_type":"agent","status":"active","performance_score":98.5,"hired_at":"2026-01-01T00:00:00Z"},{"employment_id":"emp-reviewer","bot_name":"reviewer","role_id":"role-qa-lead","department_id":"dept-qa","employment_type":"agent","status":"active","performance_score":99.0,"hired_at":"2026-01-01T00:00:00Z"}]}"#;

    #[test]
    fn company_doc_accepts_rfc3339_timestamps_from_seeded_payload() {
        let doc: CompanyDoc =
            serde_json::from_str(SEEDED_LEGACY_PAYLOAD).expect("legacy company payload parses");
        assert_eq!(doc.company_id, "co-phoenix-labs");
        assert_eq!(doc.employments.len(), 2);
        assert_eq!(doc.employments[0].agent_handle, "coder");
        assert_eq!(doc.employments[0].hired_at, 1_767_225_600.0);
        assert_eq!(doc.employments[1].agent_handle, "reviewer");
        assert_eq!(doc.employments[1].hired_at, 1_767_225_600.0);
    }

    #[test]
    fn company_doc_accepts_rfc3339_optional_timestamps() {
        let doc: CompanyDoc = serde_json::from_str(
            r#"{"name":"optional","archived_at":"2026-01-01T00:00:00Z","employments":[{"agent_handle":"coder","last_review_at":"2026-01-01T00:00:00Z"}]}"#,
        )
        .expect("optional RFC3339 timestamps parse");
        assert_eq!(doc.archived_at, Some(1_767_225_600.0));
        assert_eq!(doc.employments[0].last_review_at, Some(1_767_225_600.0));
    }

    #[test]
    fn company_doc_accepts_numeric_epoch_timestamps() {
        let doc: CompanyDoc = serde_json::from_str(
            r#"{"name":"numeric","created_at":1767225600,"updated_at":1767225600.5,"archived_at":1767225600,"employments":[{"agent_handle":"coder","hired_at":1767225600,"last_review_at":1767225600}]}"#,
        )
        .expect("numeric timestamps parse");
        assert_eq!(doc.created_at, 1_767_225_600.0);
        assert_eq!(doc.updated_at, 1_767_225_600.5);
        assert_eq!(doc.archived_at, Some(1_767_225_600.0));
        assert_eq!(doc.employments[0].hired_at, 1_767_225_600.0);
        assert_eq!(doc.employments[0].last_review_at, Some(1_767_225_600.0));
    }

    #[test]
    fn company_doc_rejects_unknown_timestamp_shapes() {
        let error = serde_json::from_str::<CompanyDoc>(r#"{"name":"bad","created_at":true}"#)
            .expect_err("a boolean is not a timestamp");
        assert!(
            error
                .to_string()
                .contains("expected epoch seconds as a number or an RFC3339 timestamp string"),
            "{error}"
        );
    }

    #[test]
    fn company_doc_rejects_malformed_timestamp_strings() {
        let error =
            serde_json::from_str::<CompanyDoc>(r#"{"name":"bad","created_at":"yesterday"}"#)
                .expect_err("a non-RFC3339 string is not a timestamp");
        assert!(
            error.to_string().contains("invalid timestamp 'yesterday'"),
            "{error}"
        );
    }
}
