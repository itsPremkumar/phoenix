//! The proactive agent's durable types and store.
//!
//! The engine's whole conversation with the user flows through these tables: the
//! cards ([`ProactiveItem`]) it writes and the user answers, the watch rules
//! ([`WatchRule`]) that turn standing questions into signals, and the small
//! key/value state ([`Store::proactive_get_state`]) that carries the dedup ledger,
//! the counters, the learned sensitivity and the engine's own cursor across a
//! restart.
//!
//! The one-time decision is decided in SQL, not in the caller: `decide_item` only
//! updates a row whose status is still decidable, so two tabs and a race produce
//! one decision, and the loser reads the winner's answer.

use crate::Store;
use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use rusqlite::{named_params, params};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// The item card
// ---------------------------------------------------------------------------

/// How hard an action is to undo, and therefore who may perform it.
///
/// `Safe` and `Reversible` are the only tiers autonomous mode may execute;
/// `EffortToReverse` and `Irreversible` always wait for a human.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReversibilityTier {
    /// Reading, drafting, writing an internal note.
    Safe,
    /// Writing inside Phoenix's own store.
    Reversible,
    /// Sends a message or changes a file on disk.
    EffortToReverse,
    /// Deletes, pays, signs. Never autonomous, whatever the configuration says.
    Irreversible,
}

impl ReversibilityTier {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ReversibilityTier::Safe => "safe",
            ReversibilityTier::Reversible => "reversible",
            ReversibilityTier::EffortToReverse => "effort_to_reverse",
            ReversibilityTier::Irreversible => "irreversible",
        }
    }

    /// Parse the wire name, refusing everything else.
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

/// The typed actions an item may propose. The set is closed so the executor can
/// check every action against the tier before anything runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalKind {
    /// Open (or point at) the thread the signal came from.
    OpenThread,
    /// Create an automation from a recurring pattern.
    CreateAutomation,
    /// Write a memory the next turn will retrieve.
    WriteMemory,
    /// Prepare a tool call and park it in the approval inbox.
    RunToolApproval,
    /// Fold the content into the next scheduled brief.
    ShowBrief,
}

impl ProposalKind {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ProposalKind::OpenThread => "open_thread",
            ProposalKind::CreateAutomation => "create_automation",
            ProposalKind::WriteMemory => "write_memory",
            ProposalKind::RunToolApproval => "run_tool_approval",
            ProposalKind::ShowBrief => "show_brief",
        }
    }

    /// Parse the wire name, refusing everything else.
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

    /// The tier the proposal can never rise above, however anything configured or
    /// prompted asks. The ceiling lives in the type, not in a row.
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

/// One proposed action, clamped to its kind's tier ceiling.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    /// The proposal's kind.
    pub kind: ProposalKind,
    /// What the user is being asked for, in one line.
    pub label: String,
    /// The tier the action sits at, never above the kind's ceiling.
    pub tier: ReversibilityTier,
    /// The arguments the executor reads, when the user accepts.
    #[serde(default)]
    pub args: serde_json::Value,
}

impl Proposal {
    /// A proposal whose requested tier is clamped to the kind's ceiling.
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

/// The set of proposals an item carries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Proposals(pub Vec<Proposal>);

impl Proposals {
    /// The highest tier any proposal sits at, or `Safe` when there are none.
    pub fn highest_tier(&self) -> ReversibilityTier {
        self.0
            .iter()
            .map(|proposal| proposal.tier)
            .max()
            .unwrap_or(ReversibilityTier::Safe)
    }
}

/// The life of an item after it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    /// Waiting for the user.
    Pending,
    /// The user took the proposal.
    Accepted,
    /// The user said no.
    Rejected,
    /// The user dismissed it without deciding.
    Ignored,
    /// The user pushed it back; it returns at its snooze time.
    Snoozed,
    /// Nobody looked in time.
    Expired,
}

impl ItemStatus {
    /// The wire name.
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

    /// Parse the wire name, refusing everything else.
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

/// The durable card the user sees.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactiveItem {
    /// The item's identifier.
    pub id: String,
    /// The owner the item belongs to.
    pub owner_id: Option<String>,
    /// The signal kind that produced it, as a wire name.
    pub kind: String,
    /// The severity at the time it was written: `info`, `notable` or `urgent`.
    pub severity: String,
    /// The highest tier among the proposals.
    pub tier: String,
    /// The dedup signature of the originating signal.
    pub signature: String,
    /// The one-line headline.
    pub title: String,
    /// What the agent wants the user to know or do.
    pub body: String,
    /// Why the agent thinks this matters.
    #[serde(default)]
    pub rationale: String,
    /// Who decided to speak: `policy`, `heuristic` or `model`.
    pub judged_by: String,
    /// What the agent proposes.
    #[serde(default)]
    pub proposals: Proposals,
    /// The status wire name.
    pub status: String,
    /// When the item was written.
    pub created_at: String,
    /// When the user decided, if they did.
    pub decided_at: Option<String>,
    /// Who decided — the owner id, or `system` for an expiry.
    pub decided_by: Option<String>,
    /// The note the user left with the decision.
    pub decision_note: Option<String>,
    /// When a snoozed item returns.
    pub snooze_until: Option<String>,
    /// When an unanswered item expires.
    pub expires_at: Option<String>,
}

// ---------------------------------------------------------------------------
// Watch rules
// ---------------------------------------------------------------------------

/// The metrics a watch can stand on. All are computed from the store on each tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchMetric {
    /// Approvals waiting for a human right now.
    PendingApprovals,
    /// Runs that ended in failure in the last hour.
    FailedRuns1h,
    /// Runs that ended in failure in the last 24 hours.
    FailedRuns24h,
    /// Runs finished successfully in the last 24 hours.
    CompletedRuns24h,
    /// Proactive items still waiting for a decision.
    PendingItems,
    /// Items created today.
    ItemsToday,
}

impl WatchMetric {
    /// The wire name.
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

    /// Parse the wire name, refusing everything else.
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

/// The comparison a watch makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchOp {
    /// Greater than.
    Gt,
    /// Greater than or equal.
    Gte,
    /// Less than.
    Lt,
    /// Less than or equal.
    Lte,
}

impl WatchOp {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            WatchOp::Gt => "gt",
            WatchOp::Gte => "gte",
            WatchOp::Lt => "lt",
            WatchOp::Lte => "lte",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "gt" => Some(WatchOp::Gt),
            "gte" => Some(WatchOp::Gte),
            "lt" => Some(WatchOp::Lt),
            "lte" => Some(WatchOp::Lte),
            _ => None,
        }
    }

    /// Apply the comparison.
    pub fn holds(&self, value: f64, threshold: f64) -> bool {
        match self {
            WatchOp::Gt => value > threshold,
            WatchOp::Gte => value >= threshold,
            WatchOp::Lt => value < threshold,
            WatchOp::Lte => value <= threshold,
        }
    }
}

/// One standing condition the engine re-checks on every tick.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchRule {
    /// The watch's identifier.
    pub id: String,
    /// The owner the watch belongs to; `None` means the installation.
    #[serde(default)]
    pub owner_id: Option<String>,
    /// A short name.
    pub name: String,
    /// What the user asked for, in their words.
    #[serde(default)]
    pub description: String,
    /// The metric to read.
    pub metric: WatchMetric,
    /// The comparison to make.
    pub op: WatchOp,
    /// The threshold to compare against.
    pub threshold: f64,
    /// How long the watch stays quiet after firing, in minutes.
    pub cooldown_minutes: u32,
    /// The severity of the signal a firing produces.
    pub severity: String,
    /// Whether the watch is on.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Whether the watch was seeded by the system; system watches cannot be deleted.
    #[serde(default)]
    pub system: bool,
    /// When the watch was created.
    pub created_at: String,
    /// When the watch last fired.
    #[serde(default)]
    pub last_triggered_at: Option<String>,
}

fn default_true() -> bool {
    true
}

impl WatchRule {
    /// Whether the condition holds right now.
    pub fn condition_holds(&self, value: f64) -> bool {
        self.enabled && self.op.holds(value, self.threshold)
    }
}

/// The system-seeded watches a new installation starts with: the approval queue
/// filling up, and runs failing repeatedly. They can be muted, never removed.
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

// ---------------------------------------------------------------------------
// The store
// ---------------------------------------------------------------------------

/// One signal that finished a run, harvested for the engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunOutcome {
    /// The run's identifier.
    pub run_id: String,
    /// The thread the run belongs to.
    pub thread_id: String,
    /// `completed`, `failed` or `cancelled`.
    pub state: String,
    /// The run's input, truncated by the query.
    pub input: String,
    /// The error, when the run failed.
    pub error: Option<String>,
    /// When the run reached this state.
    pub finished_at: Option<String>,
}

/// One pending approval, harvested for the engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaitingApproval {
    /// The approval's identifier.
    pub id: String,
    /// The run that is parked.
    pub run_id: String,
    /// The tool waiting to be approved.
    pub tool: String,
    /// When the approval was created.
    pub created_at: String,
}

/// One per-kind count of the decisions the user has made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindDecisionCounts {
    /// The signal kind's wire name.
    pub kind: String,
    /// Accepted cards.
    pub accepted: u32,
    /// Rejected cards.
    pub rejected: u32,
    /// Ignored cards.
    pub ignored: u32,
    /// Snoozed cards.
    pub snoozed: u32,
}

const ITEM_COLUMNS: &str =
    "id, owner_id, kind, severity, tier, signature, title, body, rationale, \
    judged_by, proposals_json, status, created_at, decided_at, decided_by, decision_note, \
    snooze_until, expires_at";

fn item_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProactiveItem> {
    let proposals_json: String = row.get(10)?;
    Ok(ProactiveItem {
        id: row.get(0)?,
        owner_id: row.get(1)?,
        kind: row.get(2)?,
        severity: row.get(3)?,
        tier: row.get(4)?,
        signature: row.get(5)?,
        title: row.get(6)?,
        body: row.get(7)?,
        rationale: row.get(8)?,
        judged_by: row.get(9)?,
        proposals: serde_json::from_str(&proposals_json).unwrap_or_default(),
        status: row.get(11)?,
        created_at: row.get(12)?,
        decided_at: row.get(13)?,
        decided_by: row.get(14)?,
        decision_note: row.get(15)?,
        snooze_until: row.get(16)?,
        expires_at: row.get(17)?,
    })
}

fn watch_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WatchRule> {
    let metric: String = row.get(3)?;
    let op: String = row.get(4)?;
    Ok(WatchRule {
        id: row.get(0)?,
        owner_id: row.get(1)?,
        name: row.get(2)?,
        description: row.get(9)?,
        metric: WatchMetric::parse(&metric).unwrap_or(WatchMetric::PendingItems),
        op: WatchOp::parse(&op).unwrap_or(WatchOp::Gte),
        threshold: row.get(5)?,
        cooldown_minutes: row.get(6)?,
        severity: row.get(7)?,
        enabled: row.get::<_, i64>(8)? != 0,
        system: row.get::<_, i64>(10)? != 0,
        created_at: row.get(11)?,
        last_triggered_at: row.get(12)?,
    })
}

impl Store {
    /// Write an item, replacing any earlier row with the same id.
    pub async fn proactive_upsert_item(&self, item: &ProactiveItem) -> Result<()> {
        let pool = self.pool.clone();
        let item = item.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let proposals = serde_json::to_string(&item.proposals)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .execute(
                        "INSERT INTO proactive_items (id, owner_id, kind, severity, tier, signature, \
                         title, body, rationale, judged_by, proposals_json, status, created_at, \
                         decided_at, decided_by, decision_note, snooze_until, expires_at) \
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18) \
                         ON CONFLICT(id) DO UPDATE SET owner_id=?2, kind=?3, severity=?4, tier=?5, \
                         signature=?6, title=?7, body=?8, rationale=?9, judged_by=?10, \
                         proposals_json=?11, status=?12, decided_at=?14, decided_by=?15, \
                         decision_note=?16, snooze_until=?17, expires_at=?18",
                        params![
                            item.id,
                            item.owner_id,
                            item.kind,
                            item.severity,
                            item.tier,
                            item.signature,
                            item.title,
                            item.body,
                            item.rationale,
                            item.judged_by,
                            proposals,
                            item.status,
                            item.created_at,
                            item.decided_at,
                            item.decided_by,
                            item.decision_note,
                            item.snooze_until,
                            item.expires_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Read one item.
    pub async fn proactive_get_item(&self, id: &str) -> Result<Option<ProactiveItem>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ITEM_COLUMNS} FROM proactive_items WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![id], item_from_row)
                    .map(Some)
                    .or_else(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => Ok(None),
                        other => Err(PhoenixError::Storage(other.to_string())),
                    })
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// List items, newest first, optionally filtered by status and owner.
    pub async fn proactive_list_items(
        &self,
        status: Option<&str>,
        owner_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProactiveItem>> {
        let pool = self.pool.clone();
        let status = status.map(str::to_string);
        let owner_id = owner_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, owner_id, kind, severity, tier, signature, title, body, \
                         rationale, judged_by, proposals_json, status, created_at, decided_at, \
                         decided_by, decision_note, snooze_until, expires_at \
                         FROM proactive_items \
                         WHERE (:status IS NULL OR status = :status) \
                         AND (:owner IS NULL OR owner_id IS NULL OR owner_id = :owner) \
                         ORDER BY created_at DESC LIMIT :limit",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_and_then(
                        named_params! {
                            ":status": status,
                            ":owner": owner_id,
                            ":limit": limit.clamp(1, 500) as i64,
                        },
                        item_from_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Record the user's decision on an item, one time.
    ///
    /// The update only matches a row that is still decidable — `pending`, `snoozed`
    /// past its return time, or `expired` being re-opened by an explicit decision —
    /// so a double click cannot rewrite history. The item as it now stands is
    /// returned; `None` means there was nothing decidable by that id.
    pub async fn proactive_decide_item(
        &self,
        id: &str,
        decision: &str,
        decided_by: &str,
        note: Option<&str>,
        snooze_until: Option<&str>,
    ) -> Result<Option<ProactiveItem>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let decision = decision.to_string();
        let decided_by = decided_by.to_string();
        let note = note.map(str::to_string);
        let snooze_until = snooze_until.map(str::to_string);
        let now = Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let status = ItemStatus::parse(&decision).ok_or_else(|| {
                    PhoenixError::Invalid(format!("`{decision}` is not a decision"))
                })?;
                if status == ItemStatus::Pending {
                    return Err(PhoenixError::Invalid(
                        "a decision cannot put an item back into pending; snooze it instead".into(),
                    ));
                }
                let updated = connection
                    .execute(
                        "UPDATE proactive_items SET status = ?2, decided_at = ?3, decided_by = ?4, \
                         decision_note = ?5, snooze_until = ?6 \
                         WHERE id = ?1 AND status IN ('pending', 'snoozed', 'expired')",
                        params![id, status.as_str(), now, decided_by, note, snooze_until],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if updated == 0 {
                    return Ok(None);
                }
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ITEM_COLUMNS} FROM proactive_items WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![id], item_from_row)
                    .map(Some)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Snoozed items whose time has come go back to pending. Returns how many woke.
    pub async fn proactive_wake_snoozed(&self, now: &str) -> Result<u64> {
        let pool = self.pool.clone();
        let now = now.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let updated = connection
                    .execute(
                        "UPDATE proactive_items SET status = 'pending', snooze_until = NULL \
                         WHERE status = 'snoozed' AND snooze_until IS NOT NULL \
                         AND datetime(snooze_until) <= datetime(?1)",
                        params![now],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(updated as u64)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Unanswered items past their expiry become expired. Returns how many.
    pub async fn proactive_expire_items(&self, now: &str) -> Result<u64> {
        let pool = self.pool.clone();
        let now = now.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let updated = connection
                    .execute(
                        "UPDATE proactive_items SET status = 'expired', decided_at = ?1, \
                         decided_by = 'system' \
                         WHERE status IN ('pending', 'snoozed') AND expires_at IS NOT NULL \
                         AND datetime(expires_at) < datetime(?1)",
                        params![now],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(updated as u64)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Record one feedback row. The per-kind counts are derived by query.
    pub async fn proactive_insert_feedback(
        &self,
        id: &str,
        item_id: &str,
        owner_id: Option<&str>,
        decision: &str,
        note: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let (id, item_id, owner_id, decision, note) = (
            id.to_string(),
            item_id.to_string(),
            owner_id.map(str::to_string),
            decision.to_string(),
            note.map(str::to_string),
        );
        let now = Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO proactive_feedback (id, item_id, owner_id, decision, note, created_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![id, item_id, owner_id, decision, note, now],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// The per-kind decision counts, over the whole history.
    pub async fn proactive_feedback_stats(&self) -> Result<Vec<KindDecisionCounts>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT i.kind, \
                         SUM(CASE WHEN f.decision = 'accept' THEN 1 ELSE 0 END), \
                         SUM(CASE WHEN f.decision = 'reject' THEN 1 ELSE 0 END), \
                         SUM(CASE WHEN f.decision = 'ignore' THEN 1 ELSE 0 END), \
                         SUM(CASE WHEN f.decision = 'snooze' THEN 1 ELSE 0 END) \
                         FROM proactive_feedback f JOIN proactive_items i ON i.id = f.item_id \
                         GROUP BY i.kind ORDER BY i.kind",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| {
                        Ok(KindDecisionCounts {
                            kind: row.get(0)?,
                            accepted: row.get::<_, Option<i64>>(1)?.unwrap_or(0) as u32,
                            rejected: row.get::<_, Option<i64>>(2)?.unwrap_or(0) as u32,
                            ignored: row.get::<_, Option<i64>>(3)?.unwrap_or(0) as u32,
                            snoozed: row.get::<_, Option<i64>>(4)?.unwrap_or(0) as u32,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Write a watch rule, replacing any earlier row with the same id.
    pub async fn proactive_upsert_watch(&self, rule: &WatchRule) -> Result<()> {
        let pool = self.pool.clone();
        let rule = rule.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO proactive_watches (id, owner_id, name, metric, op, threshold, \
                         cooldown_minutes, severity, enabled, description, system, created_at, \
                         last_triggered_at) \
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) \
                         ON CONFLICT(id) DO UPDATE SET owner_id=?2, name=?3, metric=?4, op=?5, \
                         threshold=?6, cooldown_minutes=?7, severity=?8, enabled=?9, \
                         description=?10, last_triggered_at=?13",
                        params![
                            rule.id,
                            rule.owner_id,
                            rule.name,
                            rule.metric.as_str(),
                            rule.op.as_str(),
                            rule.threshold,
                            rule.cooldown_minutes,
                            rule.severity,
                            rule.enabled as i64,
                            rule.description,
                            rule.system as i64,
                            rule.created_at,
                            rule.last_triggered_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// List watch rules, optionally for one owner. Installation watches (owner
    /// `NULL`) are always included.
    pub async fn proactive_list_watches(&self, owner_id: Option<&str>) -> Result<Vec<WatchRule>> {
        let pool = self.pool.clone();
        let owner_id = owner_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = "SELECT id, owner_id, name, metric, op, threshold, cooldown_minutes, \
                           severity, enabled, description, system, created_at, last_triggered_at \
                           FROM proactive_watches \
                           WHERE (?1 IS NULL OR owner_id IS NULL OR owner_id = ?1) \
                           ORDER BY created_at";
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![owner_id], watch_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Delete a watch rule. System watches are refused, not silently kept.
    pub async fn proactive_delete_watch(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let is_system: i64 = connection
                    .query_row(
                        "SELECT system FROM proactive_watches WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .map_err(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => {
                            PhoenixError::Invalid("no such watch".into())
                        }
                        other => PhoenixError::Storage(other.to_string()),
                    })?;
                if is_system != 0 {
                    return Err(PhoenixError::Invalid(
                        "a system watch cannot be deleted; disable it instead".into(),
                    ));
                }
                let deleted = connection
                    .execute("DELETE FROM proactive_watches WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(deleted > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Enable or disable a watch. Returns the rule as it now stands.
    pub async fn proactive_set_watch_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<Option<WatchRule>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let updated = connection
                    .execute(
                        "UPDATE proactive_watches SET enabled = ?2 WHERE id = ?1",
                        params![id, enabled as i64],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if updated == 0 {
                    return Ok(None);
                }
                let mut statement = connection
                    .prepare(
                        "SELECT id, owner_id, name, metric, op, threshold, cooldown_minutes, \
                         severity, enabled, description, system, created_at, last_triggered_at \
                         FROM proactive_watches WHERE id = ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![id], watch_from_row)
                    .map(Some)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Record that a watch fired.
    pub async fn proactive_mark_watch_triggered(&self, id: &str, at: &str) -> Result<()> {
        let pool = self.pool.clone();
        let (id, at) = (id.to_string(), at.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE proactive_watches SET last_triggered_at = ?2 WHERE id = ?1",
                        params![id, at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Seed the system watches. Existing rows (a muted one included) are kept.
    pub async fn proactive_ensure_system_watches(&self) -> Result<usize> {
        let rules = system_watches(Utc::now());
        let mut seeded = 0;
        for rule in &rules {
            let pool = self.pool.clone();
            let rule = rule.clone();
            let inserted = tokio::task::spawn_blocking(move || {
                pool.with_conn(|connection| {
                    let inserted = connection
                        .execute(
                            "INSERT OR IGNORE INTO proactive_watches (id, owner_id, name, metric, op, \
                             threshold, cooldown_minutes, severity, enabled, description, system, \
                             created_at, last_triggered_at) \
                             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                            params![
                                rule.id,
                                rule.owner_id,
                                rule.name,
                                rule.metric.as_str(),
                                rule.op.as_str(),
                                rule.threshold,
                                rule.cooldown_minutes,
                                rule.severity,
                                rule.enabled as i64,
                                rule.description,
                                rule.system as i64,
                                rule.created_at,
                                rule.last_triggered_at,
                            ],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    Ok(inserted)
                })
            })
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))??;
            seeded += inserted;
        }
        Ok(seeded)
    }

    /// Read one state value.
    pub async fn proactive_get_state(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let pool = self.pool.clone();
        let key = key.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let value: Option<String> = connection
                    .query_row(
                        "SELECT value_json FROM proactive_state WHERE key = ?1",
                        params![key],
                        |row| row.get(0),
                    )
                    .map(Some)
                    .or_else(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => Ok(None),
                        other => Err(PhoenixError::Storage(other.to_string())),
                    })?;
                Ok(value.and_then(|value| serde_json::from_str(&value).ok()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Write one state value.
    pub async fn proactive_set_state(&self, key: &str, value: serde_json::Value) -> Result<()> {
        let pool = self.pool.clone();
        let (key, value) = (key.to_string(), value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO proactive_state (key, value_json, updated_at) VALUES (?1, ?2, ?3) \
                         ON CONFLICT(key) DO UPDATE SET value_json = ?2, updated_at = ?3",
                        params![key, value, Utc::now().to_rfc3339()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Items created since a cutoff — the day counter and the recent-signature
    /// dedup ledger both read from this.
    pub async fn proactive_count_items_since(&self, cutoff: &str) -> Result<u64> {
        let pool = self.pool.clone();
        let cutoff = cutoff.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let count: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM proactive_items WHERE datetime(created_at) > datetime(?1)",
                        params![cutoff],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count as u64)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// The signatures of items still waiting, so a second card about the same
    /// thing defers instead of stacking.
    pub async fn proactive_pending_signatures(&self) -> Result<Vec<String>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT DISTINCT signature FROM proactive_items \
                         WHERE status IN ('pending', 'snoozed')",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// The signatures delivered inside the dedup window, with their times.
    pub async fn proactive_recent_signatures(
        &self,
        window_minutes: u32,
    ) -> Result<Vec<(String, String)>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT signature, created_at FROM proactive_items \
                         WHERE datetime(created_at) > datetime('now', ?1) \
                         ORDER BY created_at DESC LIMIT 200",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let modifier = format!("-{} minutes", window_minutes.max(1));
                let rows = statement
                    .query_map(params![modifier], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// When the last item was written, if any.
    pub async fn proactive_last_item_created_at(&self) -> Result<Option<String>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let value: Option<String> = connection
                    .query_row("SELECT MAX(created_at) FROM proactive_items", [], |row| {
                        row.get(0)
                    })
                    .map(Some)
                    .or_else(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => Ok(None),
                        other => Err(PhoenixError::Storage(other.to_string())),
                    })?;
                Ok(value)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Count runs in one state since a SQLite interval modifier (`'-24 hours'`).
    pub async fn proactive_count_runs_state_since(
        &self,
        state: &str,
        modifier: &str,
    ) -> Result<u64> {
        let pool = self.pool.clone();
        let (state, modifier) = (state.to_string(), modifier.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let count: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM runs \
                         WHERE state = ?1 AND datetime(COALESCE(ended_at, updated_at, created_at)) \
                         > datetime('now', ?2)",
                        params![state, modifier],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count as u64)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Runs that reached a terminal state after the cutoff, for the engine's
    /// signal harvesting.
    pub async fn proactive_runs_finished_since(
        &self,
        cutoff: &str,
        limit: usize,
    ) -> Result<Vec<RunOutcome>> {
        let pool = self.pool.clone();
        let cutoff = cutoff.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, thread_id, state, substr(input, 1, 200), error, \
                         COALESCE(ended_at, updated_at, created_at) \
                         FROM runs \
                         WHERE state IN ('completed', 'failed', 'cancelled') \
                         AND datetime(COALESCE(ended_at, updated_at, created_at)) > datetime(?1) \
                         ORDER BY COALESCE(ended_at, updated_at, created_at) LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![cutoff, limit.clamp(1, 200) as i64], |row| {
                        Ok(RunOutcome {
                            run_id: row.get(0)?,
                            thread_id: row.get(1)?,
                            state: row.get(2)?,
                            input: row.get(3)?,
                            error: row.get(4)?,
                            finished_at: row.get(5)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Approvals that started waiting after the cutoff, for the engine's signal
    /// harvesting.
    pub async fn proactive_approvals_waiting_since(
        &self,
        cutoff: &str,
        limit: usize,
    ) -> Result<Vec<WaitingApproval>> {
        let pool = self.pool.clone();
        let cutoff = cutoff.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, run_id, tool, created_at FROM approvals \
                         WHERE state = 'pending' AND datetime(created_at) > datetime(?1) \
                         ORDER BY created_at LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![cutoff, limit.clamp(1, 200) as i64], |row| {
                        Ok(WaitingApproval {
                            id: row.get(0)?,
                            run_id: row.get(1)?,
                            tool: row.get(2)?,
                            created_at: row.get(3)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }

    /// Approvals waiting right now — the count the approval-queue watch reads.
    pub async fn proactive_pending_approval_count(&self) -> Result<u64> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let count: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM approvals WHERE state = 'pending'",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count as u64)
            })
        })
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        let path = std::env::temp_dir().join(format!(
            "phoenix-proactive-test-{}-{}.db",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        Store::new(&path).expect("a store opens")
    }

    fn item(signature: &str) -> ProactiveItem {
        ProactiveItem {
            id: format!("item-{signature}"),
            owner_id: None,
            kind: "run_failed".into(),
            severity: "notable".into(),
            tier: "safe".into(),
            signature: signature.into(),
            title: "a run failed".into(),
            body: "the longer account".into(),
            rationale: "worth a card".into(),
            judged_by: "heuristic".into(),
            proposals: Proposals(vec![Proposal::new(
                ProposalKind::OpenThread,
                "open it",
                ReversibilityTier::Irreversible,
                serde_json::json!({"thread_id": "t1"}),
            )]),
            status: ItemStatus::Pending.as_str().into(),
            created_at: Utc::now().to_rfc3339(),
            decided_at: None,
            decided_by: None,
            decision_note: None,
            snooze_until: None,
            expires_at: Some((Utc::now() + chrono::Duration::hours(1)).to_rfc3339()),
        }
    }

    #[tokio::test]
    async fn item_round_trips_with_proposals_clamped() {
        let store = store();
        let written = item("run-failed:abc");
        // The proposal asked for irreversible; the open_thread ceiling clamps it.
        assert_eq!(written.proposals.highest_tier(), ReversibilityTier::Safe);
        store.proactive_upsert_item(&written).await.unwrap();
        let read = store
            .proactive_get_item(&written.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read.title, "a run failed");
        assert_eq!(read.proposals.0.len(), 1);
        assert_eq!(read.proposals.0[0].tier, ReversibilityTier::Safe);
    }

    #[tokio::test]
    async fn decision_is_one_time() {
        let store = store();
        let written = item("sig-1");
        store.proactive_upsert_item(&written).await.unwrap();
        let decided = store
            .proactive_decide_item(&written.id, "accept", "owner-1", Some("good"), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(decided.status, "accepted");
        assert_eq!(decided.decided_by.as_deref(), Some("owner-1"));
        // The second decision finds nothing decidable.
        let second = store
            .proactive_decide_item(&written.id, "reject", "owner-1", None, None)
            .await
            .unwrap();
        assert!(second.is_none());
        // A decision that would reopen pending is refused outright.
        let store2 = store();
        let other = item("sig-2");
        store2.proactive_upsert_item(&other).await.unwrap();
        let reopened = store2
            .proactive_decide_item(&other.id, "pending", "owner-1", None, None)
            .await;
        assert!(reopened.is_err());
    }

    #[tokio::test]
    async fn snooze_wakes_and_expiry_expires() {
        let store = store();
        let mut snoozed = item("sig-3");
        snoozed.status = ItemStatus::Snoozed.as_str().into();
        snoozed.snooze_until = Some((Utc::now() - chrono::Duration::minutes(5)).to_rfc3339());
        store.proactive_upsert_item(&snoozed).await.unwrap();
        let woke = store
            .proactive_wake_snoozed(&Utc::now().to_rfc3339())
            .await
            .unwrap();
        assert_eq!(woke, 1);
        let read = store
            .proactive_get_item(&snoozed.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read.status, ItemStatus::Pending.as_str());

        let mut stale = item("sig-4");
        stale.expires_at = Some((Utc::now() - chrono::Duration::minutes(5)).to_rfc3339());
        store.proactive_upsert_item(&stale).await.unwrap();
        let expired = store
            .proactive_expire_items(&Utc::now().to_rfc3339())
            .await
            .unwrap();
        assert_eq!(expired, 1);
        let read = store.proactive_get_item(&stale.id).await.unwrap().unwrap();
        assert_eq!(read.status, ItemStatus::Expired.as_str());
        assert_eq!(read.decided_by.as_deref(), Some("system"));
    }

    #[tokio::test]
    async fn watches_cannot_be_deleted_when_system() {
        let store = store();
        store.proactive_ensure_system_watches().await.unwrap();
        let second = store.proactive_ensure_system_watches().await.unwrap();
        assert_eq!(second, 0, "seeding twice must not duplicate");
        let rules = store.proactive_list_watches(None).await.unwrap();
        assert!(rules.iter().any(|rule| rule.system));
        let error = store
            .proactive_delete_watch("system-approval-queue")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("cannot be deleted"));
        let mut muted = store
            .proactive_set_watch_enabled("system-approval-queue", false)
            .await
            .unwrap()
            .unwrap();
        assert!(!muted.enabled);
        muted = store
            .proactive_set_watch_enabled("system-approval-queue", true)
            .await
            .unwrap()
            .unwrap();
        assert!(muted.enabled);
    }

    #[tokio::test]
    async fn state_round_trips() {
        let store = store();
        assert!(store.proactive_get_state("cursor").await.unwrap().is_none());
        store
            .proactive_set_state("cursor", serde_json::json!({"sequence": 41}))
            .await
            .unwrap();
        let value = store.proactive_get_state("cursor").await.unwrap().unwrap();
        assert_eq!(value["sequence"], 41);
    }

    #[tokio::test]
    async fn feedback_stats_group_by_kind() {
        let store = store();
        let one = item("sig-5");
        let two = item("sig-6");
        store.proactive_upsert_item(&one).await.unwrap();
        store.proactive_upsert_item(&two).await.unwrap();
        store
            .proactive_decide_item(&one.id, "accept", "o", None, None)
            .await
            .unwrap()
            .unwrap();
        store
            .proactive_decide_item(&two.id, "ignore", "o", None, None)
            .await
            .unwrap()
            .unwrap();
        store
            .proactive_insert_feedback("f1", &one.id, None, "accept", None)
            .await
            .unwrap();
        store
            .proactive_insert_feedback("f2", &two.id, None, "ignore", None)
            .await
            .unwrap();
        let stats = store.proactive_feedback_stats().await.unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].kind, "run_failed");
        assert_eq!(stats[0].accepted, 1);
        assert_eq!(stats[0].ignored, 1);
    }

    #[tokio::test]
    async fn signatures_lists_pending_only() {
        let store = store();
        store.proactive_upsert_item(&item("sig-a")).await.unwrap();
        let mut done = item("sig-b");
        done.status = ItemStatus::Rejected.as_str().into();
        store.proactive_upsert_item(&done).await.unwrap();
        let pending = store.proactive_pending_signatures().await.unwrap();
        assert_eq!(pending, vec!["sig-a".to_string()]);
    }
}
