//! Signals: the closed vocabulary of things that happen to an installation.
//!
//! The vocabulary is closed and coarse on purpose, for the same reason the run event
//! log's vocabulary is: an error that distinguishes forty internal states is an error
//! whose detail leaks into the judgment prompt. The detail lives in `detail`; the
//! kind records only the category a proactive decision can be made about.
//!
//! Every signal carries a **signature** — a normalized string naming the recurring
//! thing it is about (`run-failed:state:abc123`, `approval-waiting`, and so on). The
//! policy gate deduplicates on the signature: the third reminder about the same
//! failing run in one afternoon is not urgency, it is noise.

use serde::{Deserialize, Serialize};

/// How much attention a signal asks for.
///
/// The order is the order of escalation: an `Info` is only ever brief material, a
/// `Notable` becomes a card the user sees when they next look, and an `Urgent` is the
/// only severity allowed to wake somebody during quiet hours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Brief material. Never a notification on its own.
    Info,
    /// Worth a card. Never a wake-up.
    Notable,
    /// Worth interrupting for, quiet hours notwithstanding.
    Urgent,
}

impl Severity {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Notable => "notable",
            Severity::Urgent => "urgent",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<Severity> {
        match value {
            "info" => Some(Severity::Info),
            "notable" => Some(Severity::Notable),
            "urgent" => Some(Severity::Urgent),
            _ => None,
        }
    }
}

/// The kinds of signal the engine reacts to.
///
/// The set is closed: a signal source that has something new to say gets a new kind
/// in this enum, where its handling can be reviewed, rather than a string the gate
/// has never seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    /// A run failed.
    RunFailed,
    /// A run finished successfully.
    RunCompleted,
    /// A run was cancelled.
    RunCancelled,
    /// A run has not progressed for a suspiciously long time.
    StalledRun,
    /// A run is waiting for a human approval.
    ApprovalWaiting,
    /// Tool errors are clustering — the signature names the tool.
    ToolErrorSpike,
    /// A run stopped because the budget ran out.
    BudgetExhausted,
    /// A provider capability was refused.
    CapabilityDenied,
    /// A watch rule's condition matched.
    WatchTriggered,
    /// The free disk on the database volume is running out.
    DiskPressure,
    /// A scheduled brief is due.
    BriefDue,
    /// A scheduled automation job failed.
    AutomationFailed,
    /// Anything else the installation taught the engine about through a watch.
    Custom,
}

impl SignalKind {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            SignalKind::RunFailed => "run_failed",
            SignalKind::RunCompleted => "run_completed",
            SignalKind::RunCancelled => "run_cancelled",
            SignalKind::StalledRun => "stalled_run",
            SignalKind::ApprovalWaiting => "approval_waiting",
            SignalKind::ToolErrorSpike => "tool_error_spike",
            SignalKind::BudgetExhausted => "budget_exhausted",
            SignalKind::CapabilityDenied => "capability_denied",
            SignalKind::WatchTriggered => "watch_triggered",
            SignalKind::DiskPressure => "disk_pressure",
            SignalKind::BriefDue => "brief_due",
            SignalKind::AutomationFailed => "automation_failed",
            SignalKind::Custom => "custom",
        }
    }

    /// The default severity, before an operator or a watch says otherwise.
    ///
    /// The defaults are the quiet ones. A completed run is brief material, not a
    /// notification; a failed run is worth a card; a budget exhaustion and an
    /// approval that has been waiting are the two things that genuinely block work.
    pub fn default_severity(&self) -> Severity {
        match self {
            SignalKind::RunFailed
            | SignalKind::StalledRun
            | SignalKind::ToolErrorSpike
            | SignalKind::WatchTriggered
            | SignalKind::DiskPressure
            | SignalKind::AutomationFailed => Severity::Notable,
            SignalKind::ApprovalWaiting | SignalKind::BudgetExhausted => Severity::Urgent,
            SignalKind::RunCompleted
            | SignalKind::RunCancelled
            | SignalKind::CapabilityDenied
            | SignalKind::BriefDue
            | SignalKind::Custom => Severity::Info,
        }
    }

    /// Whether the kind is eligible for autonomous action at all.
    ///
    /// Most signals are observations; only a few name work the agent could finish on
    /// its own, and even those only through the actions their judgment declares.
    pub fn autonomous_eligible(&self) -> bool {
        matches!(
            self,
            SignalKind::RunFailed
                | SignalKind::ToolErrorSpike
                | SignalKind::AutomationFailed
                | SignalKind::WatchTriggered
                | SignalKind::Custom
        )
    }
}

/// One thing that happened, offered to the policy gate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signal {
    /// The signal's kind.
    pub kind: SignalKind,
    /// How much attention it asks for.
    pub severity: Severity,
    /// The normalized identity of the recurring thing this signal is about.
    ///
    /// Two signals with one signature are the same news arriving twice, and the gate
    /// keeps the first and defers the rest.
    pub signature: String,
    /// A one-line summary, already redacted by the producer.
    pub summary: String,
    /// The longer account, when there is one.
    #[serde(default)]
    pub detail: String,
    /// The owner the signal belongs to, when it has one.
    #[serde(default)]
    pub owner_id: Option<String>,
    /// When it happened.
    pub occurred_at: String,
    /// Structured context the judgment and the actions may read.
    #[serde(default)]
    pub context: serde_json::Value,
}

impl Signal {
    /// A new signal with the kind's default severity.
    pub fn new(kind: SignalKind, signature: impl Into<String>, summary: impl Into<String>) -> Self {
        Signal {
            kind,
            severity: kind.default_severity(),
            signature: signature.into(),
            summary: summary.into(),
            detail: String::new(),
            owner_id: None,
            occurred_at: chrono::Utc::now().to_rfc3339(),
            context: serde_json::Value::Null,
        }
    }

    /// Override the severity. The gate still floors it; a caller may not quiet an
    /// urgent thing, only escalate a quiet one.
    pub fn with_severity(mut self, severity: Severity) -> Self {
        if severity > self.severity {
            self.severity = severity;
        }
        self
    }

    /// Attach the longer account.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Attach the owner.
    pub fn with_owner(mut self, owner_id: impl Into<String>) -> Self {
        self.owner_id = Some(owner_id.into());
        self
    }

    /// Attach structured context.
    pub fn with_context(mut self, context: serde_json::Value) -> Self {
        self.context = context;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_orders_and_parses() {
        assert!(Severity::Urgent > Severity::Notable);
        assert!(Severity::Notable > Severity::Info);
        assert_eq!(Severity::parse("urgent"), Some(Severity::Urgent));
        assert_eq!(Severity::parse("nope"), None);
    }

    #[test]
    fn new_signal_takes_default_severity_and_cannot_quiet_it() {
        let signal = Signal::new(SignalKind::ApprovalWaiting, "approval-waiting", "one waiting");
        assert_eq!(signal.severity, Severity::Urgent);
        let quieted = signal.with_severity(Severity::Info);
        assert_eq!(quieted.severity, Severity::Urgent);
        let raised = Signal::new(SignalKind::RunCompleted, "run-done", "done")
            .with_severity(Severity::Urgent);
        assert_eq!(raised.severity, Severity::Urgent);
    }

    #[test]
    fn autonomous_eligibility_is_narrow() {
        assert!(SignalKind::RunFailed.autonomous_eligible());
        assert!(!SignalKind::ApprovalWaiting.autonomous_eligible());
        assert!(!SignalKind::RunCompleted.autonomous_eligible());
    }
}
