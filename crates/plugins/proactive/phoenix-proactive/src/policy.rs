//! The policy gate: the deterministic filter that answers "should the user hear
//! about this at all?" before any model is asked anything.
//!
//! The gate exists because judgment is expensive and attention is scarcer than
//! either. More than four fifths of what happens in a busy installation is not
//! worth a card, and a rule can say so for free. The gate resolves what it can,
//! defers what the next brief should mention, and only passes the rest onward.
//!
//! Every bound is checked here, in one place, on every signal. A bound that lived
//! in the judgment prompt would be a suggestion; a bound that lives in code is a
//! bound.

use crate::feedback::SensitivityModel;
use crate::signal::{Severity, Signal, SignalKind, Strength};
use chrono::Timelike;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutonomousMode {
    Off,
    Observe,
    ReversibleOnly,
    Full,
}

impl AutonomousMode {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            AutonomousMode::Off => "off",
            AutonomousMode::Observe => "observe",
            AutonomousMode::ReversibleOnly => "reversible_only",
            AutonomousMode::Full => "full",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<AutonomousMode> {
        match value {
            "off" => Some(AutonomousMode::Off),
            "observe" => Some(AutonomousMode::Observe),
            "reversible_only" => Some(AutonomousMode::ReversibleOnly),
            "full" => Some(AutonomousMode::Full),
            _ => None,
        }
    }

    /// Whether this mode permits executing a proposal of the given tier right
    /// now, without asking. Irreversible work never auto-executes, whatever
    /// the mode says — that is a structural rule, not a configuration.
    pub fn permits(&self, tier: crate::item::ReversibilityTier) -> bool {
        match self {
            AutonomousMode::Off | AutonomousMode::Observe => false,
            AutonomousMode::ReversibleOnly => {
                matches!(
                    tier,
                    crate::item::ReversibilityTier::Safe
                        | crate::item::ReversibilityTier::Reversible
                )
            }
            AutonomousMode::Full => !matches!(tier, crate::item::ReversibilityTier::Irreversible),
        }
    }
}

/// What an admission-table cell does with a signal from a matched source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cell {
    Admit,
    Defer,
    Drop,
}

fn cell_admit() -> Cell {
    Cell::Admit
}

fn cell_defer() -> Cell {
    Cell::Defer
}

/// Per-source admission rule mapping signal [`Strength`] (`Explicit` vs
/// `Inferred`) to a gate [`Cell`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AdmissionRule {
    pub id: String,
    pub source_id: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default = "cell_admit")]
    pub explicit_cell: Cell,
    #[serde(default = "cell_defer")]
    pub inferred_cell: Cell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgmentMode {
    Heuristic,
    ModelAssisted,
}

impl JudgmentMode {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            JudgmentMode::Heuristic => "heuristic",
            JudgmentMode::ModelAssisted => "model_assisted",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<JudgmentMode> {
        match value {
            "heuristic" => Some(JudgmentMode::Heuristic),
            "model_assisted" => Some(JudgmentMode::ModelAssisted),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProactiveConfig {
    pub enabled: bool,
    pub tick_seconds: u64,
    pub min_gap_minutes: u32,
    pub max_items_per_day: u32,
    pub quiet_start: Option<String>,
    pub quiet_end: Option<String>,
    pub autonomous_mode: AutonomousMode,
    pub autonomous_daily_cap: u32,
    pub judgment: JudgmentMode,
    pub brief_enabled: bool,
    pub brief_times: Vec<String>,
    pub item_ttl_hours: u32,
    pub severity_floor: Severity,
    pub dedup_window_minutes: u32,
    pub muted_kinds: Vec<SignalKind>,
    /// The daily attention budget: how many attention-consuming cards the user
    /// lends the agent per day. The ledger spends it; arbitration respects it.
    #[serde(default = "default_attention_budget")]
    pub attention_budget: u32,
    /// Whether near-miss cards batch into one digest card instead of each
    /// interrupting alone.
    #[serde(default = "default_true")]
    pub batching_enabled: bool,
    /// The most items one digest batch carries before the rest defer to the
    /// brief.
    #[serde(default = "default_digest_max_items")]
    pub digest_max_items: u32,
    /// The most model judgments one tick may spend. When the cap is spent,
    /// judgment falls back to the heuristic table — never to silence.
    #[serde(default = "default_model_calls_per_tick_cap")]
    pub model_calls_per_tick_cap: u32,
    /// Whether the trust ladder moves kinds between autonomy rungs on the
    /// user's feedback. The operator mandate still clamps everything.
    #[serde(default = "default_true")]
    pub trust_ladder_enabled: bool,
    /// Whether the temporal predictor shapes delivery moments and predictions.
    #[serde(default = "default_true")]
    pub predictor_enabled: bool,
    /// Whether the anomaly detector watches metric streams each tick.
    #[serde(default = "default_true")]
    pub anomaly_enabled: bool,
    /// Whether routine mining offers recurring work as automations.
    #[serde(default = "default_true")]
    pub routine_mining_enabled: bool,
    /// Whether unlabeled observations fold into the insight store.
    #[serde(default = "default_true")]
    pub insights_enabled: bool,
    /// Monotonic policy version stamped onto mandates and cards.
    #[serde(default = "default_policy_version")]
    pub policy_version: u64,
    /// Per-source admission table evaluated before deduplication.
    #[serde(default)]
    pub admission: Vec<AdmissionRule>,
}

impl Default for ProactiveConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            tick_seconds: 20,
            min_gap_minutes: 45,
            max_items_per_day: 4,
            quiet_start: Some("22:00".into()),
            quiet_end: Some("08:00".into()),
            autonomous_mode: AutonomousMode::ReversibleOnly,
            autonomous_daily_cap: 8,
            judgment: JudgmentMode::Heuristic,
            brief_enabled: true,
            brief_times: vec!["09:00".into()],
            item_ttl_hours: 72,
            severity_floor: Severity::Notable,
            dedup_window_minutes: 240,
            muted_kinds: Vec::new(),
            attention_budget: 12,
            batching_enabled: true,
            digest_max_items: 5,
            model_calls_per_tick_cap: 3,
            trust_ladder_enabled: true,
            predictor_enabled: true,
            anomaly_enabled: true,
            routine_mining_enabled: true,
            insights_enabled: true,
            policy_version: 1,
            admission: Vec::new(),
        }
    }
}

fn default_policy_version() -> u64 {
    1
}

fn default_attention_budget() -> u32 {
    12
}

fn default_digest_max_items() -> u32 {
    5
}

fn default_model_calls_per_tick_cap() -> u32 {
    3
}

fn default_true() -> bool {
    true
}

/// What the gate decided about one signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOutcome {
    /// Pass to judgment. A card may come of it.
    Admit,
    /// Keep for the next brief. Not worth a card, not worth losing.
    Defer(DeferralReason),
    /// Record and forget. The same news, or a kind the operator muted.
    Drop(DropReason),
}

/// Why a signal was kept for the brief instead of a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeferralReason {
    /// Below the severity the operator asked to be interrupted for.
    BelowFloor,
    /// Another card about the same thing is already pending.
    DuplicatePending,
    /// The user has been interrupted recently enough.
    MinGap,
    /// The daily card budget is spent.
    DailyCap,
    /// Inside quiet hours, and not urgent.
    QuietHours,
    /// The learned sensitivity for this kind says speak less.
    Quieted,
    /// Deferred by the source's admission table rule.
    Admission,
}

/// Why a signal was not even kept for the brief.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropReason {
    /// The engine is paused at runtime.
    Paused,
    /// The kind is muted by the operator or by learned sensitivity.
    Muted,
    /// The same signature was delivered inside the dedup window.
    DuplicateRecent,
    /// Dropped by the source's admission table rule.
    AdmissionDenied,
}

/// One admission attempt's full result, for the engine's accounting.
#[derive(Debug, Clone)]
pub struct GateDecision {
    /// The outcome.
    pub outcome: GateOutcome,
    /// The human-readable account, recorded with the signal.
    pub note: String,
}

impl GateDecision {
    fn admit() -> Self {
        GateDecision {
            outcome: GateOutcome::Admit,
            note: "admitted by policy".into(),
        }
    }

    fn defer(reason: DeferralReason) -> Self {
        let note = match &reason {
            DeferralReason::BelowFloor => "below the severity floor; kept for the brief".into(),
            DeferralReason::DuplicatePending => {
                "a card about this is already pending; kept for the brief".into()
            }
            DeferralReason::MinGap => "interrupted recently; kept for the brief".into(),
            DeferralReason::DailyCap => "the daily card budget is spent; kept for the brief".into(),
            DeferralReason::QuietHours => "quiet hours; kept for the brief".into(),
            DeferralReason::Quieted => {
                "learned sensitivity says speak less; kept for the brief".into()
            }
            DeferralReason::Admission => {
                "admission table defers this source/strength; kept for the brief".into()
            }
        };
        GateDecision {
            outcome: GateOutcome::Defer(reason),
            note,
        }
    }

    fn drop(reason: DropReason) -> Self {
        let note = match &reason {
            DropReason::Paused => "the proactive engine is paused".into(),
            DropReason::Muted => "the kind is muted".into(),
            DropReason::DuplicateRecent => {
                "the same thing was delivered inside the dedup window".into()
            }
            DropReason::AdmissionDenied => {
                "admission table denies this source/strength; recorded".into()
            }
        };
        GateDecision {
            outcome: GateOutcome::Drop(reason),
            note,
        }
    }
}

/// The gate, built from the configuration and the learned sensitivity.
///
/// The gate is stateless between calls: everything it needs to know about history —
/// the day's count, the last delivery, the pending signatures, the recent signatures —
/// is passed in. That is what makes it testable and what makes a crash cheap.
pub struct GatePolicy<'a> {
    config: &'a ProactiveConfig,
    sensitivity: &'a SensitivityModel,
    paused: bool,
}

impl<'a> GatePolicy<'a> {
    /// A gate for one tick.
    pub fn new(
        config: &'a ProactiveConfig,
        sensitivity: &'a SensitivityModel,
        paused: bool,
    ) -> Self {
        GatePolicy {
            config,
            sensitivity,
            paused,
        }
    }

    /// Decide about one signal.
    ///
    /// The checks run cheapest-first and every one of them is the restrictive
    /// default: muted before duplicated, duplicated before capped, capped before
    /// quiet. An urgent signal bypasses quiet hours and the severity floor but
    /// nothing else — quiet hours make the agent considerate, not absent.
    pub fn decide(
        &self,
        signal: &Signal,
        now: chrono::DateTime<chrono::Local>,
        items_today: u32,
        last_delivered_at: Option<chrono::DateTime<chrono::Utc>>,
        pending_signatures: &[String],
        recent_signatures: &[(String, chrono::DateTime<chrono::Utc>)],
    ) -> GateDecision {
        if self.paused {
            return GateDecision::drop(DropReason::Paused);
        }
        if self.sensitivity.is_muted(signal.kind) || self.config.muted_kinds.contains(&signal.kind)
        {
            return GateDecision::drop(DropReason::Muted);
        }
        if let Some(source_id) = signal.source_id.as_deref() {
            if let Some(rule) = self
                .config
                .admission
                .iter()
                .find(|rule| rule.source_id == source_id)
            {
                let cell = match signal.strength {
                    Strength::Explicit => rule.explicit_cell,
                    Strength::Inferred => rule.inferred_cell,
                };
                match cell {
                    Cell::Drop => return GateDecision::drop(DropReason::AdmissionDenied),
                    Cell::Defer => return GateDecision::defer(DeferralReason::Admission),
                    Cell::Admit => {}
                }
            }
        }
        let dedup_cutoff =
            now.naive_local() - chrono::Duration::minutes(self.config.dedup_window_minutes as i64);
        if recent_signatures.iter().any(|(signature, delivered_at)| {
            signature == &signal.signature
                && delivered_at.with_timezone(&chrono::Local).naive_local() > dedup_cutoff
        }) {
            return GateDecision::drop(DropReason::DuplicateRecent);
        }
        if items_today >= self.config.max_items_per_day {
            return GateDecision::defer(DeferralReason::DailyCap);
        }
        if let Some(last) = last_delivered_at {
            let elapsed = now.to_utc() - last;
            if elapsed < chrono::Duration::minutes(self.config.min_gap_minutes as i64) {
                return GateDecision::defer(DeferralReason::MinGap);
            }
        }
        if pending_signatures
            .iter()
            .any(|signature| signature == &signal.signature)
        {
            return GateDecision::defer(DeferralReason::DuplicatePending);
        }
        if self.in_quiet_hours(now) && signal.severity < Severity::Urgent {
            return GateDecision::defer(DeferralReason::QuietHours);
        }
        if signal.severity < self.config.severity_floor {
            return GateDecision::defer(DeferralReason::BelowFloor);
        }
        if self.sensitivity.wants_less(signal.kind) {
            return GateDecision::defer(DeferralReason::Quieted);
        }
        GateDecision::admit()
    }

    /// Whether `now` sits inside the configured quiet window.
    ///
    /// The window may cross midnight (`22:00`–`08:00`), which is the common case
    /// and the one a naive comparison gets wrong.
    pub fn in_quiet_hours(&self, now: chrono::DateTime<chrono::Local>) -> bool {
        let (Some(start), Some(end)) = (
            self.config.quiet_start.as_deref(),
            self.config.quiet_end.as_deref(),
        ) else {
            return false;
        };
        let (Some(start), Some(end)) = (parse_hhmm(start), parse_hhmm(end)) else {
            return false;
        };
        let minute_of_day = now.time().num_seconds_from_midnight() / 60;
        if start <= end {
            minute_of_day >= start && minute_of_day < end
        } else {
            minute_of_day >= start || minute_of_day < end
        }
    }
}

/// Parse `HH:MM` into minutes from midnight, refusing everything else.
pub fn parse_hhmm(value: &str) -> Option<u32> {
    let (hours, minutes) = value.split_once(':')?;
    let hours: u32 = hours.trim().parse().ok()?;
    let minutes: u32 = minutes.trim().parse().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(hours * 60 + minutes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedback::SensitivityModel;
    use chrono::TimeZone;

    fn config() -> ProactiveConfig {
        ProactiveConfig::default()
    }

    fn signal(severity: Severity) -> Signal {
        let mut signal = Signal::new(SignalKind::RunFailed, "run-failed:abc", "a run failed");
        signal.severity = severity;
        signal
    }

    fn at(hour: u32, minute: u32) -> chrono::DateTime<chrono::Local> {
        chrono::Local
            .with_ymd_and_hms(2026, 10, 25, hour, minute, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn quiet_hours_cross_midnight() {
        let cfg = config();
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);
        assert!(gate.in_quiet_hours(at(23, 30)));
        assert!(gate.in_quiet_hours(at(3, 0)));
        assert!(gate.in_quiet_hours(at(7, 59)));
        assert!(!gate.in_quiet_hours(at(8, 0)));
        assert!(!gate.in_quiet_hours(at(21, 59)));
    }

    #[test]
    fn quiet_hours_empty_means_never() {
        let mut cfg = config();
        cfg.quiet_start = None;
        cfg.quiet_end = None;
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);
        assert!(!gate.in_quiet_hours(at(2, 0)));
    }

    #[test]
    fn notable_signal_admits_during_the_day() {
        let cfg = config();
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);
        let decision = gate.decide(&signal(Severity::Notable), at(14, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Admit);
    }

    #[test]
    fn info_signal_defers_to_the_floor() {
        let cfg = config();
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);
        let decision = gate.decide(&signal(Severity::Info), at(14, 0), 0, None, &[], &[]);
        assert_eq!(
            decision.outcome,
            GateOutcome::Defer(DeferralReason::BelowFloor)
        );
    }

    #[test]
    fn urgent_signal_bypasses_quiet_hours_but_nothing_else() {
        let cfg = config();
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);
        let decision = gate.decide(&signal(Severity::Urgent), at(3, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Admit);

        let capped = gate.decide(&signal(Severity::Urgent), at(3, 0), 4, None, &[], &[]);
        assert_eq!(capped.outcome, GateOutcome::Defer(DeferralReason::DailyCap));
    }

    #[test]
    fn min_gap_defers() {
        let cfg = config();
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);
        let last = at(13, 30).to_utc();
        let decision = gate.decide(
            &signal(Severity::Notable),
            at(14, 0),
            1,
            Some(last),
            &[],
            &[],
        );
        assert_eq!(decision.outcome, GateOutcome::Defer(DeferralReason::MinGap));
    }

    #[test]
    fn duplicate_pending_defers_and_duplicate_recent_drops() {
        let cfg = config();
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);
        let pending = gate.decide(
            &signal(Severity::Notable),
            at(14, 0),
            1,
            None,
            &["run-failed:abc".to_string()],
            &[],
        );
        assert_eq!(
            pending.outcome,
            GateOutcome::Defer(DeferralReason::DuplicatePending)
        );

        let recent = gate.decide(
            &signal(Severity::Notable),
            at(14, 0),
            1,
            None,
            &[],
            &[("run-failed:abc".to_string(), at(13, 0).to_utc())],
        );
        assert_eq!(
            recent.outcome,
            GateOutcome::Drop(DropReason::DuplicateRecent)
        );
    }

    #[test]
    fn paused_drops_everything() {
        let cfg = config();
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, true);
        let decision = gate.decide(&signal(Severity::Urgent), at(14, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Drop(DropReason::Paused));
    }

    #[test]
    fn muted_kind_drops_even_urgent() {
        let mut sensitivity = SensitivityModel::default();
        sensitivity.set_muted(SignalKind::RunCompleted, true);
        let cfg = config();
        let gate = GatePolicy::new(&cfg, &sensitivity, false);
        let mut loud = Signal::new(SignalKind::RunCompleted, "run-done", "done");
        loud.severity = Severity::Urgent;
        let decision = gate.decide(&loud, at(14, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Drop(DropReason::Muted));
    }

    #[test]
    fn hhmm_parse_refuses_junk() {
        assert_eq!(parse_hhmm("22:00"), Some(22 * 60));
        assert_eq!(parse_hhmm("0:00"), Some(0));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("ab:cd"), None);
        assert_eq!(parse_hhmm("9"), None);
    }

    #[test]
    fn advanced_config_fields_have_serde_defaults() {
        // A config written before the advanced fields existed still parses.
        let legacy = serde_json::json!({
            "enabled": true,
            "tick_seconds": 20,
            "min_gap_minutes": 45,
            "max_items_per_day": 4,
            "quiet_start": "22:00",
            "quiet_end": "08:00",
            "autonomous_mode": "reversible_only",
            "autonomous_daily_cap": 8,
            "judgment": "heuristic",
            "brief_enabled": true,
            "brief_times": ["09:00"],
            "item_ttl_hours": 72,
            "severity_floor": "notable",
            "dedup_window_minutes": 240,
            "muted_kinds": [],
        });
        let config: ProactiveConfig = serde_json::from_value(legacy).expect("legacy config parses");
        assert_eq!(config.attention_budget, 12);
        assert!(config.batching_enabled);
        assert_eq!(config.digest_max_items, 5);
        assert_eq!(config.model_calls_per_tick_cap, 3);
        assert!(config.trust_ladder_enabled && config.predictor_enabled && config.anomaly_enabled);
        assert!(config.routine_mining_enabled && config.insights_enabled);
        assert_eq!(config.policy_version, 1);
        assert!(config.admission.is_empty());
    }

    #[test]
    fn autonomous_mode_parses_round_trip() {
        assert_eq!(AutonomousMode::parse("off"), Some(AutonomousMode::Off));
        assert_eq!(
            AutonomousMode::parse("observe"),
            Some(AutonomousMode::Observe)
        );
        assert_eq!(
            AutonomousMode::parse("reversible_only"),
            Some(AutonomousMode::ReversibleOnly)
        );
        assert_eq!(AutonomousMode::parse("full"), Some(AutonomousMode::Full));
        assert_eq!(AutonomousMode::parse("all_of_it"), None);
        assert!(!AutonomousMode::Observe.permits(crate::item::ReversibilityTier::Safe));
    }

    #[test]
    fn admission_table_evaluates_source_and_strength() {
        let mut cfg = config();
        cfg.admission.push(AdmissionRule {
            id: "gh-1".to_string(),
            source_id: "github".to_string(),
            scope: None,
            explicit_cell: Cell::Admit,
            inferred_cell: Cell::Drop,
        });
        cfg.admission.push(AdmissionRule {
            id: "ci-1".to_string(),
            source_id: "ci".to_string(),
            scope: None,
            explicit_cell: Cell::Admit,
            inferred_cell: Cell::Defer,
        });
        let sens = SensitivityModel::default();
        let gate = GatePolicy::new(&cfg, &sens, false);

        // No source_id -> unchanged
        let plain = gate.decide(&signal(Severity::Notable), at(14, 0), 0, None, &[], &[]);
        assert_eq!(plain.outcome, GateOutcome::Admit);

        // Explicit github -> Admit
        let gh_explicit = signal(Severity::Notable)
            .with_source_id("github")
            .with_strength(Strength::Explicit);
        assert_eq!(
            gate.decide(&gh_explicit, at(14, 0), 0, None, &[], &[])
                .outcome,
            GateOutcome::Admit
        );

        // Inferred github -> Drop(AdmissionDenied)
        let gh_inferred = signal(Severity::Notable)
            .with_source_id("github")
            .with_strength(Strength::Inferred);
        assert_eq!(
            gate.decide(&gh_inferred, at(14, 0), 0, None, &[], &[])
                .outcome,
            GateOutcome::Drop(DropReason::AdmissionDenied)
        );

        // Inferred ci -> Defer(Admission)
        let ci_inferred = signal(Severity::Notable)
            .with_source_id("ci")
            .with_strength(Strength::Inferred);
        assert_eq!(
            gate.decide(&ci_inferred, at(14, 0), 0, None, &[], &[])
                .outcome,
            GateOutcome::Defer(DeferralReason::Admission)
        );

        // Serde defaults for AdmissionRule
        let parsed: AdmissionRule =
            serde_json::from_value(serde_json::json!({"id": "a", "source_id": "github"}))
                .expect("parses minimal admission rule");
        assert_eq!(parsed.explicit_cell, Cell::Admit);
        assert_eq!(parsed.inferred_cell, Cell::Defer);
    }

    #[test]
    fn judgment_mode_parses_round_trip() {
        assert_eq!(
            JudgmentMode::parse("heuristic"),
            Some(JudgmentMode::Heuristic)
        );
        assert_eq!(
            JudgmentMode::parse("model_assisted"),
            Some(JudgmentMode::ModelAssisted)
        );
        assert_eq!(JudgmentMode::parse("oracle"), None);
    }
}
