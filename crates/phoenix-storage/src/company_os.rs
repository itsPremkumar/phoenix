//! The Company OS document: one durable, owner-scoped record per company.
//!
//! The model is ported from Alpha's `alpha.company_os.models`, and its two
//! disciplines are kept intact:
//!
//! * **Index, never duplicate.** Every field that names a real subsystem entity
//!   carries that entity's own id — `project_id` is a Phoenix project row,
//!   `board_id` is a Phoenix board, `agent_handle` is a Phoenix bot profile name.
//!   The company owns the *organisation*; the subsystems own the *work*.
//! * **Measured or `null`.** A number that was not measured is `null`, never a
//!   flattering zero. Fields whose value depends on provenance carry a `basis`
//!   discriminator (`measured`, `seed`, `unmeasured`, `derived`), so a reader can
//!   tell a real reading from a declared default.
//!
//! Persistence is behind [`CompanyOsRepository`] and is implemented by
//! `phoenix-storage-surrealdb`. Legacy SQLite company rows may be read as a
//! source for materialization into the SurrealDB document store.

use async_trait::async_trait;
use phoenix_core::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bump when an on-disk shape changes incompatibly. A document written by a
/// newer version is refused by the loader, never guessed at.
pub const COMPANY_STORE_SCHEMA_VERSION: u32 = 1;

/// A short, collision-resistant, prefixed identifier.
pub fn new_id(prefix: &str) -> String {
    format!(
        "{prefix}-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..10]
    )
}

/// A timestamp in the Unix-seconds shape the frontend renders.
pub fn now_ts() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

// --------------------------------------------------------------------------- #
// Vocabulary
// --------------------------------------------------------------------------- #

/// How a value was produced, serialized beside every number that needs it.
pub mod basis {
    /// A real reading taken from a subsystem.
    pub const MEASURED: &str = "measured";
    /// An operator-declared starting value shipped with a blueprint.
    pub const SEED: &str = "seed";
    /// No measurement exists yet. The paired value must be `null`.
    pub const UNMEASURED: &str = "unmeasured";
    /// Derived by arithmetic over measured inputs.
    pub const DERIVED: &str = "derived";
}

/// The company lifecycle states.
pub mod state {
    pub const DRAFT: &str = "draft";
    pub const HIRING: &str = "hiring";
    pub const ACTIVE: &str = "active";
    pub const DEGRADED: &str = "degraded";
    pub const PAUSED: &str = "paused";
    pub const STOPPED: &str = "stopped";
    pub const ARCHIVED: &str = "archived";
}

/// The autonomy tiers the loop reads before any action. Ordered: each tier's
/// authority is a superset of the one below it.
pub mod tier {
    pub const T0_OBSERVE: &str = "T0_observe";
    pub const T1_ADVISE: &str = "T1_advise";
    pub const T2_EXECUTE_ROUTINE: &str = "T2_execute_routine";
    pub const T3_SELF_DIRECT: &str = "T3_self_direct";
    pub const T4_AUTONOMOUS: &str = "T4_autonomous";
}

/// Rank of an autonomy tier, or `None` for an unknown value.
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

/// Rank of a clearance level (`L1_WORKER` … `L5_EXECUTIVE`), or `None`.
pub fn clearance_rank(value: &str) -> Option<u8> {
    value
        .as_bytes()
        .get(1)
        .copied()
        .filter(|b| (b'1'..=b'5').contains(b))
        .map(|b| b - b'0')
}

// --------------------------------------------------------------------------- #
// Records
// --------------------------------------------------------------------------- #

/// The company's founding document: the alignment input work is scored against.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Charter {
    #[serde(default)]
    pub mission: String,
    #[serde(default)]
    pub vision: String,
    #[serde(default)]
    pub values: Vec<String>,
    /// Free-form operating constraints an operator wants enforced by humans.
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default = "default_tier")]
    pub autonomy_tier: String,
    /// Hard spend ceiling. `None` means "not yet set", and the loop then refuses
    /// to spend rather than defaulting to an invented allowance.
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

/// One measurable outcome attached to an objective.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyResult {
    #[serde(default = "kr_id")]
    pub key_result_id: String,
    pub title: String,
    #[serde(default = "default_unit")]
    pub unit: String,
    /// Declared by the operator at authoring time, so it carries `seed` basis.
    #[serde(default)]
    pub baseline: Option<f64>,
    #[serde(default)]
    pub target: Option<f64>,
    /// What the company actually measured. `None` until a real reading exists.
    #[serde(default)]
    pub current: Option<f64>,
    #[serde(default = "unmeasured")]
    pub current_basis: String,
    #[serde(default = "yes")]
    pub higher_is_better: bool,
    #[serde(default)]
    pub measured_at: Option<f64>,
    /// Which KPI or board projection feeds this key result. Empty means nobody
    /// wired it to a real signal, and a reader must treat it as untracked.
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

/// An OKR objective: a qualitative goal with measurable key results.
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
    /// The org unit accountable for moving this objective.
    #[serde(default)]
    pub owner_unit_id: Option<String>,
    /// Real project ids that serve this objective.
    #[serde(default)]
    pub project_ids: Vec<String>,
    #[serde(default = "now_ts")]
    pub created_at: f64,
}

fn obj_id() -> String {
    new_id("obj")
}
fn active_objective() -> String {
    "active".into()
}

impl Objective {
    /// Measured completion, or `None` when nothing is measurable yet.
    ///
    /// A progress figure over a partially-measured objective would be arithmetic
    /// over nothing, so unmeasured key results are simply excluded.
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

/// A role: clearance plus explicit decision authority (the RACI "Accountable"
/// set). The company checks it before approving an action, so authority is data
/// rather than prose in a prompt.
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
    /// A hard cap on simultaneous assignments, so a "team of one" cannot be
    /// handed ten cards and silently do none of them.
    #[serde(default = "default_max_assignments")]
    pub max_concurrent_assignments: u32,
    /// Optional real bot template slug to hire against.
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

/// A structural node: division → department → team → squad.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrgUnit {
    #[serde(default = "unit_id")]
    pub unit_id: String,
    pub name: String,
    #[serde(default = "department_kind")]
    pub kind: String,
    #[serde(default)]
    pub parent_unit_id: Option<String>,
    /// The agent handle accountable for this unit. Must name a real bot.
    #[serde(default)]
    pub lead_agent_handle: Option<String>,
    #[serde(default)]
    pub purpose: String,
    /// The real group room this unit coordinates in, when one exists.
    #[serde(default)]
    pub room_id: Option<String>,
    /// The real Kanban board backing this unit's work, when one exists.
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

/// The join record that makes a bot an employee of this specific company.
///
/// The bot itself lives in the workforce registry; this record says where it
/// sits in *this* org, who it reports to, and what it is accountable for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Employment {
    #[serde(default = "emp_id")]
    pub employment_id: String,
    /// The real bot profile name. Not a display string.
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
    #[serde(default = "now_ts")]
    pub hired_at: f64,
    /// Backfill cover for this person.
    #[serde(default)]
    pub backup_agent_handle: Option<String>,
    #[serde(default = "review_cadence")]
    pub review_cadence_days: i64,
    #[serde(default)]
    pub last_review_at: Option<f64>,
    /// Measured, copied from the bot registry. `None` until read.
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

/// A duty that outlives any individual holder — the Company OS runbook. The
/// chain is exercised by the loop's health phase.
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
    /// `active` | `failed_over` | `degraded` | `critical` | `vacant`.
    #[serde(default = "active_status")]
    pub status: String,
    #[serde(default)]
    pub active_agent_handle: Option<String>,
    #[serde(default)]
    pub scope: Vec<String>,
    #[serde(default)]
    pub last_reviewed_at: Option<f64>,
    /// Why the duty last moved, with a real timestamp. Empty until it has.
    #[serde(default)]
    pub failover_reason: String,
    #[serde(default)]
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

/// A proposal the loop may not apply on its own. Nothing in this record is
/// applied; approving it is a separate, explicit mutation, and rejecting it is
/// recorded rather than deleted so a later reviewer can see what was proposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    #[serde(default = "appr_id")]
    pub approval_id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub rationale: String,
    /// What would change if approved, as a structured payload.
    #[serde(default)]
    pub payload: Value,
    #[serde(default = "pending_status")]
    pub status: String,
    #[serde(default = "company_actor")]
    pub requested_by: String,
    #[serde(default = "now_ts")]
    pub requested_at: f64,
    #[serde(default)]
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

/// A real project that belongs to this company.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectLink {
    pub project_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub lead_agent_handle: Option<String>,
    #[serde(default)]
    pub objective_ids: Vec<String>,
    /// `todo` | `active` | `blocked` | `done` | `paused` | `unknown`. `unknown`
    /// is a real state: the project row was not readable, and it is deliberately
    /// not coerced to `todo`.
    #[serde(default = "unknown_status")]
    pub status: String,
    #[serde(default = "unmeasured")]
    pub status_basis: String,
    #[serde(default)]
    pub last_synced_at: Option<f64>,
}

fn unknown_status() -> String {
    "unknown".into()
}

/// A real Kanban card, plus the company's own acceptance terms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkItemLink {
    pub task_id: String,
    pub board_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub assignee_agent_handle: Option<String>,
    /// The Kanban column verbatim. Never remapped to a company vocabulary.
    #[serde(default = "todo_column")]
    pub column: String,
    #[serde(default = "medium_priority")]
    pub priority: String,
    #[serde(default)]
    pub objective_id: Option<String>,
    /// Definition of Done. The loop refuses to dispatch this card without it.
    #[serde(default)]
    pub definition_of_done: Vec<String>,
    /// What this work was measured to have cost. `None` until a real reading.
    #[serde(default)]
    pub cost_usd: Option<f64>,
    #[serde(default = "unmeasured")]
    pub cost_basis: String,
    /// Real run ids that produced evidence for this card.
    #[serde(default)]
    pub evidence_run_ids: Vec<String>,
}

fn todo_column() -> String {
    "todo".into()
}
fn medium_priority() -> String {
    "medium".into()
}

/// A real group room used by this company.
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

/// A real schedule. The scheduler decides *when*; the company decides *what*.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScheduleLink {
    pub schedule_id: String,
    /// `scheduler` task id or `automations` automation id.
    #[serde(default = "scheduler_backend")]
    pub backend: String,
    #[serde(default)]
    pub backend_task_id: String,
    #[serde(default)]
    pub title: String,
    /// RRULE-ish description carried verbatim from the backend.
    #[serde(default)]
    pub recurrence: String,
    #[serde(default)]
    pub owner_agent_handle: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// When the company believes the next occurrence is due. `None` when the
    /// backend has not computed one.
    #[serde(default)]
    pub next_run_at: Option<f64>,
}

fn scheduler_backend() -> String {
    "scheduler".into()
}

/// The company's operating rules for its perpetual loop. Every field here is a
/// *bound*, not a suggestion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoopPolicy {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "interval_seconds")]
    pub interval_seconds: i64,
    /// Hard cap on actions in a single tick. Exceeding it defers, never truncates.
    #[serde(default = "max_actions")]
    pub max_actions_per_tick: i64,
    /// Hard USD ceiling per day. `None` = refuse to spend.
    #[serde(default)]
    pub daily_cost_ceiling_usd: Option<f64>,
    /// Consecutive ticks with zero verified outcomes before the loop parks.
    #[serde(default = "no_progress_tolerance")]
    pub no_progress_tolerance: i64,
    /// Fraction of recent failed actions above which autonomy is frozen.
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

/// Real spend attributed to the company. `spent_today_usd` is only ever
/// advanced by a measured reading; it is not estimated from task counts,
/// because an estimate fed into a ceiling is a ceiling that trips on fiction.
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
    /// Real run ids that produced the measurement.
    #[serde(default)]
    pub measured_run_ids: Vec<String>,
    #[serde(default)]
    pub last_measured_at: Option<f64>,
    #[serde(default)]
    pub measured_run_count: i64,
}

/// One loop tick, appended to the ledger and never rewritten. This is the audit
/// trail that answers "what did the company actually do while nobody was
/// watching", and it distinguishes a tick that did nothing from one never run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickRecord {
    #[serde(default = "tick_id")]
    pub tick_id: String,
    pub company_id: String,
    #[serde(default = "now_ts")]
    pub started_at: f64,
    #[serde(default)]
    pub finished_at: Option<f64>,
    #[serde(default)]
    pub duration_ms: Option<f64>,
    /// Why the tick stopped: `dispatched` | `idle` | `budget_exhausted` |
    /// `no_progress` | `paused` | `deferred` | `partial` | `error`.
    #[serde(default = "idle_outcome")]
    pub outcome: String,
    /// The single-sentence reason, including for a healthy no-op.
    #[serde(default)]
    pub reason: String,
    /// What was actually dispatched, with the real ids it will produce.
    #[serde(default)]
    pub dispatched: Vec<Value>,
    /// What was proposed but not applied, because policy or the tier forbade it.
    #[serde(default)]
    pub deferred: Vec<Value>,
    /// Actions that failed. A failure is recorded as a failure.
    #[serde(default)]
    pub failures: Vec<Value>,
    /// Real USD this tick cost. `None` means nothing was measured.
    #[serde(default)]
    pub cost_usd: Option<f64>,
    #[serde(default = "unmeasured")]
    pub cost_basis: String,
    /// Counters this tick observed, for trend lines.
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
        serde_json::from_value(serde_json::json!({ "company_id": "" }))
            .expect("tick fields have defaults")
    }
}

/// A measured snapshot for the dashboard. `health_percent` is only ever a
/// derivation over measured inputs.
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
    /// Derived only from measured inputs. `None` until then.
    pub health_percent: Option<f64>,
    #[serde(default = "unmeasured")]
    pub health_basis: String,
    pub measured_at: Option<f64>,
}

/// The aggregate root: a durable, owner-scoped autonomous organization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompanyDoc {
    #[serde(default = "co_id")]
    pub company_id: String,
    /// Server-assigned tenant boundary. Nothing in a request body may assert it.
    #[serde(default = "default_owner")]
    pub owner_id: String,
    pub name: String,
    /// Free-form classification; the bundled archetypes are a starting set, not
    /// a closed enum.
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
    /// The join records. This is not the bot.
    #[serde(default)]
    pub employments: Vec<Employment>,
    #[serde(default)]
    pub accountabilities: Vec<Accountability>,
    #[serde(default)]
    pub objectives: Vec<Objective>,
    // Portfolio links into real subsystems.
    #[serde(default)]
    pub projects: Vec<ProjectLink>,
    /// Real Kanban cards on this company's own board.
    #[serde(default)]
    pub work_items: Vec<WorkItemLink>,
    #[serde(default)]
    pub groups: Vec<GroupLink>,
    #[serde(default)]
    pub schedules: Vec<ScheduleLink>,
    /// The Phoenix goal row that owns this company's Kanban cards. Cards are real
    /// task rows, and a task row always belongs to a goal.
    #[serde(default)]
    pub board_goal_id: Option<String>,
    #[serde(default)]
    pub loop_policy: LoopPolicy,
    #[serde(default)]
    pub cost: CostLedger,
    #[serde(default)]
    pub approvals: Vec<ApprovalRequest>,
    /// Consecutive ticks with zero verified outcomes. Reset by any real outcome.
    #[serde(default)]
    pub consecutive_no_progress_ticks: i64,
    /// Rolling window of recent action outcomes, newest last: `ok` / `failed`.
    #[serde(default)]
    pub recent_outcomes: Vec<String>,
    /// When each ritual last actually ran, as a Unix timestamp.
    #[serde(default)]
    pub last_ritual_at: Value,
    /// Completion stamp for the one-time import of legacy SQLite figures.
    #[serde(default)]
    pub legacy_figures_imported_at: Option<f64>,
    #[serde(default = "now_ts")]
    pub created_at: f64,
    #[serde(default = "now_ts")]
    pub updated_at: f64,
    #[serde(default)]
    pub archived_at: Option<f64>,
    /// Schema version of the record itself, so a per-company migration is
    /// possible without bumping the whole store.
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
    /// Build a document from a pre-existing legacy `companies` row, so companies
    /// created before the Company OS existed stay readable through its routes.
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
        // The legacy `state` column is `active`/`archived`; map it onto the
        // Company OS vocabulary rather than inventing a translation.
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

    /// A named draft company with no organisation yet.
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

    /// Structural self-check: reports rather than raises, so a partially
    /// repaired company can still be read and fixed through the API. Empty means
    /// the record is sound.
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

// --------------------------------------------------------------------------- #
// Repository contract
// --------------------------------------------------------------------------- #

/// Owner-scoped persistence for company documents and append-only company ledgers.
/// SurrealDB is the active repository; SQLite remains only a legacy import source.
#[async_trait]
pub trait CompanyOsRepository: Send + Sync {
    /// One company document, or `None` when this owner has no such company.
    /// An unreadable document is an error, never an empty roster: an empty
    /// roster reads exactly like "this owner has no companies" and would be
    /// indistinguishable from data loss.
    async fn get_company_doc(&self, owner_id: &str, company_id: &str)
        -> Result<Option<CompanyDoc>>;

    /// Every company id this owner has, oldest first.
    async fn list_company_ids(&self, owner_id: &str) -> Result<Vec<String>>;

    /// Upsert one company document under its own owner.
    async fn save_company_doc(&self, doc: &CompanyDoc) -> Result<()>;

    /// Append one tick record. Ticks are append-only: a later repair of the
    /// summary document must never rewrite the audit trail.
    async fn append_company_tick(&self, owner_id: &str, tick: &TickRecord) -> Result<()>;

    /// The recent tick ledger, newest first.
    async fn list_company_ticks(
        &self,
        owner_id: &str,
        company_id: &str,
        limit: usize,
    ) -> Result<Vec<TickRecord>>;

    /// Append a company figure, idempotently accepting an identical retry.
    async fn append_company_figure(
        &self,
        owner_id: &str,
        figure: &crate::companies::CompanyFigureRow,
    ) -> Result<()>;

    /// Read owner-scoped figures newest first, optionally filtered by basis.
    async fn list_company_figures(
        &self,
        owner_id: &str,
        company_id: &str,
        basis: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::companies::CompanyFigureRow>>;
}
