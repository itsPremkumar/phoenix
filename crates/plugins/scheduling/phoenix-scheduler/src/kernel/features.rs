//! Canonical feature surface for the consolidated scheduler.
//!
//! Phase 1 defines the surface only: policy and context types plus a trait whose
//! defaults are deliberately inert. No existing loop, router, or plugin is wired
//! to it yet, so this module cannot change runtime behaviour.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

pub use crate::kernel::retry::BackoffPolicy;
pub use crate::kernel::schedule::Trigger;
pub use crate::kernel::terminal::TerminalPolicy;

/// Plugin ID of the canonical scheduler plugin.
pub const SCHEDULER_PLUGIN_ID: &str = "phoenix.orchestration.scheduler";
/// Plugin ID retained as a compatibility alias for the automations engine.
pub const LEGACY_PLUGIN_ID: &str = "phoenix.automation.core";
/// Route prefix reserved for the canonical scheduler plugin's HTTP surface.
pub const CANONICAL_ROUTE_PREFIX: &str = "/api/plugins/phoenix.orchestration.scheduler/v1";
/// Route prefix registered by the legacy automations plugin.
pub const LEGACY_ROUTE_PREFIX: &str = "/api/plugins/phoenix.automation.core/v1";

/// Error returned by feature hooks that can reject an operation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KernelError {
    /// The supplied input is invalid for this feature.
    #[error("{0}")]
    Invalid(String),
    /// The hook is intentionally inert in phase 1; a facade still owns it.
    #[error("{0} is not wired into the kernel during phase 1")]
    NotWired(&'static str),
}

/// Overdue-occurrence policy used at claim time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatchUpPolicy {
    /// Catch-up ON: claim occurrences up to 120 seconds overdue.
    On {
        /// Maximum overdue duration in seconds.
        grace_seconds: i64,
    },
    /// Catch-up OFF: reclaim only occurrences up to 3600 seconds overdue.
    Off {
        /// Maximum overdue duration in seconds.
        grace_seconds: i64,
    },
}

impl CatchUpPolicy {
    /// Grace window used by the canonical scheduler.
    pub const ON_GRACE_SECONDS: i64 = 120;
    /// Grace window used by the legacy/automations loops.
    pub const OFF_GRACE_SECONDS: i64 = 3600;

    /// Constructs the canonical ON variant (120 seconds).
    pub const fn on() -> Self {
        Self::On {
            grace_seconds: Self::ON_GRACE_SECONDS,
        }
    }

    /// Constructs the legacy OFF variant (3600 seconds).
    pub const fn off() -> Self {
        Self::Off {
            grace_seconds: Self::OFF_GRACE_SECONDS,
        }
    }

    /// Returns the grace window in seconds regardless of variant.
    pub const fn grace_seconds(&self) -> i64 {
        match *self {
            Self::On { grace_seconds } | Self::Off { grace_seconds } => grace_seconds,
        }
    }

    /// Whether missed occurrences are actively claimed.
    pub const fn enabled(&self) -> bool {
        matches!(*self, Self::On { .. })
    }
}

impl Default for CatchUpPolicy {
    fn default() -> Self {
        Self::on()
    }
}

/// Maximum number of occurrences claimed in a single tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimBatch {
    /// Canonical scheduler bound: 2.
    Two,
    /// Legacy automations bound: 32.
    ThirtyTwo,
    /// Control-plane bound: 100.
    Hundred,
}

impl ClaimBatch {
    /// Canonical claim bound.
    pub const CANONICAL: usize = 2;
    /// Legacy automations claim bound.
    pub const LEGACY: usize = 32;
    /// Control-plane claim bound.
    pub const CONTROL_PLANE: usize = 100;

    /// Returns the numeric claim bound.
    pub const fn limit(self) -> usize {
        match self {
            Self::Two => Self::CANONICAL,
            Self::ThirtyTwo => Self::LEGACY,
            Self::Hundred => Self::CONTROL_PLANE,
        }
    }
}

impl Default for ClaimBatch {
    fn default() -> Self {
        Self::Two
    }
}

/// How manual (`run_now`) triggers interact with the durable receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualMode {
    /// Only scheduled occurrences are dispatched.
    ScheduledOnly,
    /// Re-arm the next occurrence before the current one executes (QA-122).
    ReArmBeforeExecute,
    /// `run_now` bypasses the receipt check and records a trigger label.
    RunNowBypass {
        /// Value written to the `trigger` field, historically `"manual"`.
        trigger_label: &'static str,
    },
}

impl ManualMode {
    /// Trigger label recorded for manual runs.
    pub const TRIGGER_LABEL: &'static str = "manual";
    /// Label recorded for ordinary scheduled runs.
    pub const SCHEDULE_LABEL: &'static str = "schedule";

    /// Constructs the manual-bypass variant with the historical label.
    pub const fn run_now_bypass() -> Self {
        Self::RunNowBypass {
            trigger_label: Self::TRIGGER_LABEL,
        }
    }

    /// Whether the durable receipt check is bypassed.
    pub const fn bypasses_receipt(&self) -> bool {
        matches!(*self, Self::RunNowBypass { .. })
    }

    /// Label recorded on a run performed under this mode.
    pub const fn trigger_label(&self) -> &'static str {
        match *self {
            Self::RunNowBypass { trigger_label } => trigger_label,
            _ => Self::SCHEDULE_LABEL,
        }
    }
}

impl Default for ManualMode {
    fn default() -> Self {
        Self::ScheduledOnly
    }
}

/// Bundle of policy decisions applied just before claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimPolicy {
    /// Overdue-occurrence policy.
    pub catch_up: CatchUpPolicy,
    /// Per-tick claim bound.
    pub batch: ClaimBatch,
    /// Whether the next occurrence is persisted before execution.
    pub rearm_before_execute: bool,
    /// Manual-trigger handling.
    pub manual: ManualMode,
}

impl ClaimPolicy {
    /// Canonical policy: catch-up ON at 120s, batch 2, re-arm before execute.
    pub fn canonical() -> Self {
        Self {
            catch_up: CatchUpPolicy::on(),
            batch: ClaimBatch::Two,
            rearm_before_execute: true,
            manual: ManualMode::default(),
        }
    }

    /// Legacy automations policy: catch-up OFF at 3600s, batch 32.
    pub fn legacy_automations() -> Self {
        Self {
            catch_up: CatchUpPolicy::off(),
            batch: ClaimBatch::ThirtyTwo,
            rearm_before_execute: false,
            manual: ManualMode::default(),
        }
    }

    /// Control-plane policy: batch 100 with catch-up ON.
    pub fn control_plane() -> Self {
        Self {
            catch_up: CatchUpPolicy::on(),
            batch: ClaimBatch::Hundred,
            rearm_before_execute: false,
            manual: ManualMode::default(),
        }
    }

    /// Maximum number of claims permitted in one tick.
    pub const fn batch_limit(&self) -> usize {
        self.batch.limit()
    }
}

impl Default for ClaimPolicy {
    fn default() -> Self {
        Self::canonical()
    }
}

/// Inputs available to the `before_claim` hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimCtx {
    /// Job being considered for a claim.
    pub job_id: String,
    /// Owner scope, when the caller is scoped.
    pub owner_id: Option<String>,
    /// Tick time used for the due check.
    pub now: DateTime<Utc>,
    /// Persisted next-run time of the job, when known.
    pub next_run_at: Option<DateTime<Utc>>,
    /// Trigger label for manual runs (`"manual"`) or `None`.
    pub trigger: Option<&'static str>,
}

/// Inputs available to the `before_run` and `after_run` hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCtx {
    /// Job that owns the run.
    pub job_id: String,
    /// Unique id of the run.
    pub run_id: String,
    /// Owner scope, when the caller is scoped.
    pub owner_id: Option<String>,
    /// Time the run started.
    pub started_at: DateTime<Utc>,
    /// Trigger label (`"manual"` or `"schedule"`).
    pub trigger: String,
}

/// Result of one run, passed to `after_run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The run produced a deliverable result.
    Completed {
        /// Optional human-readable detail.
        detail: Option<String>,
    },
    /// The run finished but had nothing worth delivering.
    NothingToReport {
        /// Optional human-readable detail.
        detail: Option<String>,
    },
    /// The run failed and may be retried.
    Failed {
        /// Optional human-readable detail.
        detail: Option<String>,
    },
    /// The run was cancelled by a caller or deadline.
    Cancelled {
        /// Optional human-readable detail.
        detail: Option<String>,
    },
}

impl Outcome {
    /// Constructs a successful outcome with optional detail.
    pub fn completed(detail: Option<String>) -> Self {
        Self::Completed { detail }
    }

    /// Constructs a successful but suppressed outcome.
    pub fn nothing_to_report() -> Self {
        Self::NothingToReport { detail: None }
    }

    /// Constructs a failed outcome with optional detail.
    pub fn failed(detail: Option<String>) -> Self {
        Self::Failed { detail }
    }

    /// Constructs a cancelled outcome with optional detail.
    pub fn cancelled(detail: Option<String>) -> Self {
        Self::Cancelled { detail }
    }

    /// Whether this outcome represents a non-failing run.
    pub fn is_success(&self) -> bool {
        matches!(
            self,
            Self::Completed { .. } | Self::NothingToReport { .. }
        )
    }
}

/// Counters collected for one scheduler tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickReport {
    /// Time the tick started.
    pub tick_at: DateTime<Utc>,
    /// Jobs found due.
    pub due: usize,
    /// Occurrences successfully claimed.
    pub claimed: usize,
    /// Occurrences dispatched for execution.
    pub dispatched: usize,
    /// Runs that completed successfully.
    pub completed: usize,
    /// Runs that failed.
    pub failed: usize,
    /// Runs scheduled for a retry.
    pub retried: usize,
    /// Runs moved to a terminal dead-letter state.
    pub dead_lettered: usize,
    /// Overdue occurrences skipped by the catch-up grace window.
    pub skipped_overdue: usize,
}

impl TickReport {
    /// Creates an empty report for the given tick time.
    pub fn new(tick_at: DateTime<Utc>) -> Self {
        Self {
            tick_at,
            due: 0,
            claimed: 0,
            dispatched: 0,
            completed: 0,
            failed: 0,
            retried: 0,
            dead_lettered: 0,
            skipped_overdue: 0,
        }
    }
}

/// Health reported by a feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    /// Everything required by the feature is available.
    Healthy,
    /// The feature is usable but degraded.
    Degraded(String),
    /// The feature cannot serve requests.
    Unhealthy(String),
}

impl Health {
    /// Whether the feature reports full health.
    pub fn is_healthy(&self) -> bool {
        matches!(self, Self::Healthy)
    }
}

impl Default for Health {
    fn default() -> Self {
        Self::Healthy
    }
}

/// One HTTP route contributed by a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    /// Uppercase HTTP method, for example `"GET"`.
    pub method: &'static str,
    /// Mount-relative path, for example `"/health"`.
    pub path: &'static str,
}

/// A pluggable scheduling behaviour.
///
/// Every hook has an inert default so an implementation can opt in one hook at
/// a time. The canonical parsers and loops remain the owners of behaviour until
/// a later consolidation phase wires these hooks into facades.
#[async_trait]
pub trait SchedulerFeature: Send + Sync {
    /// Stable identifier; use [`SCHEDULER_PLUGIN_ID`] for the canonical feature.
    fn id(&self) -> &'static str;

    /// Parses free text into a [`Trigger`].
    ///
    /// Phase 1 stays unimplemented on purpose: the canonical parsers remain
    /// `crate::schedule::parse`, `crate::automations::schedule::Schedule` and
    /// `phoenix_scheduler_cron::cron`.
    fn parse(&self, text: &str) -> Result<Trigger, KernelError> {
        let _ = text;
        Err(KernelError::NotWired("SchedulerFeature::parse"))
    }

    /// Rejects triggers this feature cannot execute.
    fn validate(&self, trigger: &Trigger) -> Result<(), KernelError> {
        let _ = trigger;
        Ok(())
    }

    /// Returns the first occurrence strictly after `from`.
    fn next_after(&self, trigger: &Trigger, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let _ = (trigger, from);
        None
    }

    /// Returns the last occurrence at or before `at`.
    fn previous_at_or_before(&self, trigger: &Trigger, at: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let _ = (trigger, at);
        None
    }

    /// Returns the deterministic stagger window requested by the trigger.
    fn stagger_window(&self, trigger: &Trigger) -> Option<chrono::Duration> {
        let _ = trigger;
        None
    }

    /// Policy applied just before occurrences are claimed.
    async fn before_claim(&self, ctx: &ClaimCtx) -> ClaimPolicy {
        let _ = ctx;
        ClaimPolicy::default()
    }

    /// Hook run just before execution; an error aborts the run.
    async fn before_run(&self, ctx: &RunCtx) -> Result<(), KernelError> {
        let _ = ctx;
        Ok(())
    }

    /// Hook run after execution with the observed [`Outcome`].
    async fn after_run(&self, ctx: &RunCtx, outcome: &Outcome) -> Result<(), KernelError> {
        let _ = (ctx, outcome);
        Ok(())
    }

    /// Backoff curve used when a run fails.
    fn retry_policy(&self) -> BackoffPolicy {
        BackoffPolicy::default()
    }

    /// Terminal/dead-letter policy used when retries are exhausted.
    fn terminal_policy(&self) -> TerminalPolicy {
        TerminalPolicy::default()
    }

    /// Current health of the feature.
    async fn health(&self) -> Health {
        Health::Healthy
    }

    /// HTTP routes contributed by the feature.
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }
}
