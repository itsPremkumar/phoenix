use serde::{Deserialize, Serialize};

use crate::evidence::EvidenceItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Notable,
    Urgent,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Notable => "notable",
            Severity::Urgent => "urgent",
        }
    }

    pub fn parse(value: &str) -> Option<Severity> {
        match value {
            "info" => Some(Severity::Info),
            "notable" => Some(Severity::Notable),
            "urgent" => Some(Severity::Urgent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    #[default]
    Explicit,
    Inferred,
}

impl Strength {
    pub fn as_str(&self) -> &'static str {
        match self {
            Strength::Explicit => "explicit",
            Strength::Inferred => "inferred",
        }
    }

    pub fn parse(value: &str) -> Option<Strength> {
        match value {
            "explicit" => Some(Strength::Explicit),
            "inferred" => Some(Strength::Inferred),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    RunFailed,
    RunCompleted,
    RunCancelled,
    StalledRun,
    ApprovalWaiting,
    ToolErrorSpike,
    BudgetExhausted,
    CapabilityDenied,
    WatchTriggered,
    DiskPressure,
    BriefDue,
    AutomationFailed,
    Custom,
    DeadlineApproaching,
    ResourceThreshold,
    AnomalyDetected,
    GoalDiscrepancy,
    PredictionReady,
    SecurityAlert,
    DataStale,
    HeartbeatMissed,
    ExternalWebhook,
    HumanResponseArrived,
    CardStale,
    ReviewAging,
    BlockedSla,
    WipBreach,
    TriageNeeded,
}

impl SignalKind {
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
            SignalKind::DeadlineApproaching => "deadline_approaching",
            SignalKind::ResourceThreshold => "resource_threshold",
            SignalKind::AnomalyDetected => "anomaly_detected",
            SignalKind::GoalDiscrepancy => "goal_discrepancy",
            SignalKind::PredictionReady => "prediction_ready",
            SignalKind::SecurityAlert => "security_alert",
            SignalKind::DataStale => "data_stale",
            SignalKind::HeartbeatMissed => "heartbeat_missed",
            SignalKind::ExternalWebhook => "external_webhook",
            SignalKind::HumanResponseArrived => "human_response_arrived",
            SignalKind::CardStale => "card_stale",
            SignalKind::ReviewAging => "review_aging",
            SignalKind::BlockedSla => "blocked_sla",
            SignalKind::WipBreach => "wip_breach",
            SignalKind::TriageNeeded => "triage_needed",
        }
    }

    pub fn parse(value: &str) -> Option<SignalKind> {
        match value {
            "run_failed" => Some(SignalKind::RunFailed),
            "run_completed" => Some(SignalKind::RunCompleted),
            "run_cancelled" => Some(SignalKind::RunCancelled),
            "stalled_run" => Some(SignalKind::StalledRun),
            "approval_waiting" => Some(SignalKind::ApprovalWaiting),
            "tool_error_spike" => Some(SignalKind::ToolErrorSpike),
            "budget_exhausted" => Some(SignalKind::BudgetExhausted),
            "capability_denied" => Some(SignalKind::CapabilityDenied),
            "watch_triggered" => Some(SignalKind::WatchTriggered),
            "disk_pressure" => Some(SignalKind::DiskPressure),
            "brief_due" => Some(SignalKind::BriefDue),
            "automation_failed" => Some(SignalKind::AutomationFailed),
            "custom" => Some(SignalKind::Custom),
            "deadline_approaching" => Some(SignalKind::DeadlineApproaching),
            "resource_threshold" => Some(SignalKind::ResourceThreshold),
            "anomaly_detected" => Some(SignalKind::AnomalyDetected),
            "goal_discrepancy" => Some(SignalKind::GoalDiscrepancy),
            "prediction_ready" => Some(SignalKind::PredictionReady),
            "security_alert" => Some(SignalKind::SecurityAlert),
            "data_stale" => Some(SignalKind::DataStale),
            "heartbeat_missed" => Some(SignalKind::HeartbeatMissed),
            "external_webhook" => Some(SignalKind::ExternalWebhook),
            "human_response_arrived" => Some(SignalKind::HumanResponseArrived),
            "card_stale" => Some(SignalKind::CardStale),
            "review_aging" => Some(SignalKind::ReviewAging),
            "blocked_sla" => Some(SignalKind::BlockedSla),
            "wip_breach" => Some(SignalKind::WipBreach),
            "triage_needed" => Some(SignalKind::TriageNeeded),
            _ => None,
        }
    }

    pub fn default_severity(&self) -> Severity {
        match self {
            SignalKind::RunFailed
            | SignalKind::StalledRun
            | SignalKind::ToolErrorSpike
            | SignalKind::WatchTriggered
            | SignalKind::DiskPressure
            | SignalKind::AutomationFailed
            | SignalKind::DeadlineApproaching
            | SignalKind::ResourceThreshold
            | SignalKind::AnomalyDetected
            | SignalKind::GoalDiscrepancy
            | SignalKind::HeartbeatMissed
            | SignalKind::CardStale
            | SignalKind::ReviewAging
            | SignalKind::BlockedSla => Severity::Notable,
            SignalKind::ApprovalWaiting
            | SignalKind::BudgetExhausted
            | SignalKind::SecurityAlert => Severity::Urgent,
            SignalKind::RunCompleted
            | SignalKind::RunCancelled
            | SignalKind::CapabilityDenied
            | SignalKind::BriefDue
            | SignalKind::Custom
            | SignalKind::PredictionReady
            | SignalKind::DataStale
            | SignalKind::ExternalWebhook
            | SignalKind::HumanResponseArrived
            | SignalKind::WipBreach
            | SignalKind::TriageNeeded => Severity::Info,
        }
    }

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signal {
    pub kind: SignalKind,
    pub severity: Severity,
    pub signature: String,
    pub summary: String,
    #[serde(default)]
    pub detail: String,
    /// Explicit owner label. `ProactiveEngine::set_owner` uses this to reject
    /// signals belonging to another tenant before they become cards.
    #[serde(default)]
    pub owner_id: Option<String>,
    pub occurred_at: String,
    #[serde(default)]
    pub context: serde_json::Value,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub strength: Strength,
    /// Evidence the producer attached to the signal itself, such as a board
    /// detector's observation of one card. Judgments fold it into the card's
    /// evidence trail; an empty list means the producer carried none.
    #[serde(default)]
    pub evidence: Vec<EvidenceItem>,
}

impl Signal {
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
            source_id: None,
            strength: Strength::Explicit,
            evidence: Vec::new(),
        }
    }

    pub fn with_severity(mut self, severity: Severity) -> Self {
        if severity > self.severity {
            self.severity = severity;
        }
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn with_owner(mut self, owner_id: impl Into<String>) -> Self {
        self.owner_id = Some(owner_id.into());
        self
    }

    pub fn with_context(mut self, context: serde_json::Value) -> Self {
        self.context = context;
        self
    }

    pub fn with_source_id(mut self, source_id: impl Into<String>) -> Self {
        self.source_id = Some(source_id.into());
        self
    }

    pub fn with_evidence(mut self, evidence: EvidenceItem) -> Self {
        self.evidence.push(evidence);
        self
    }

    pub fn with_strength(mut self, strength: Strength) -> Self {
        if self.strength == Strength::Inferred {
            return self;
        }
        self.strength = strength;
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
        let signal = Signal::new(
            SignalKind::ApprovalWaiting,
            "approval-waiting",
            "one waiting",
        );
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

    #[test]
    fn new_trigger_kinds_round_trip_and_keep_the_quiet_defaults() {
        assert_eq!(
            SignalKind::parse("anomaly_detected"),
            Some(SignalKind::AnomalyDetected)
        );
        assert_eq!(
            SignalKind::parse("goal_discrepancy"),
            Some(SignalKind::GoalDiscrepancy)
        );
        assert_eq!(
            SignalKind::parse("human_response_arrived"),
            Some(SignalKind::HumanResponseArrived)
        );
        assert_eq!(SignalKind::parse("made_up"), None);
        assert_eq!(
            SignalKind::SecurityAlert.default_severity(),
            Severity::Urgent
        );
        assert_eq!(
            SignalKind::PredictionReady.default_severity(),
            Severity::Info
        );
        assert_eq!(
            SignalKind::GoalDiscrepancy.default_severity(),
            Severity::Notable
        );
    }

    #[test]
    fn board_signal_kinds_round_trip_and_are_never_autonomous() {
        for (kind, name) in [
            (SignalKind::CardStale, "card_stale"),
            (SignalKind::ReviewAging, "review_aging"),
            (SignalKind::BlockedSla, "blocked_sla"),
            (SignalKind::WipBreach, "wip_breach"),
            (SignalKind::TriageNeeded, "triage_needed"),
        ] {
            assert_eq!(kind.as_str(), name);
            assert_eq!(SignalKind::parse(name), Some(kind));
            assert!(!kind.autonomous_eligible());
        }
    }

    #[test]
    fn security_alerts_are_never_autonomous() {
        assert!(!SignalKind::SecurityAlert.autonomous_eligible());
        assert!(!SignalKind::GoalDiscrepancy.autonomous_eligible());
        assert!(!SignalKind::AnomalyDetected.autonomous_eligible());
    }

    #[test]
    fn owner_is_optional_and_can_be_attached_explicitly() {
        let ownerless = Signal::new(SignalKind::RunFailed, "sig-ownerless", "failed");
        assert_eq!(ownerless.owner_id, None);
        let owned = ownerless.with_owner("owner-a");
        assert_eq!(owned.owner_id.as_deref(), Some("owner-a"));
    }

    #[test]
    fn strength_defaults_explicit_and_can_only_be_lowered() {
        let s = Signal::new(SignalKind::RunFailed, "sig-1", "failed");
        assert_eq!(s.strength, Strength::Explicit);
        assert_eq!(s.source_id, None);

        let lowered = s
            .with_source_id("github")
            .with_strength(Strength::Inferred)
            .with_strength(Strength::Explicit);
        assert_eq!(lowered.source_id.as_deref(), Some("github"));
        assert_eq!(lowered.strength, Strength::Inferred);
        assert_eq!(Strength::parse("explicit"), Some(Strength::Explicit));
        assert_eq!(Strength::parse("inferred"), Some(Strength::Inferred));
        assert_eq!(Strength::parse("other"), None);
    }
}
