//! Insights: what the engine has come to believe about this installation.
//!
//! Unlabeled observations are worth something even when nothing needs a card.
//! Every signal, watch firing and outcome carries facts — which tools fail,
//! which hours run hot, which kinds of cards the user accepts — and the insight
//! store folds them into durable, decaying, evidence-backed beliefs that the
//! judgment layer reads before it decides.
//!
//! Two rules keep the store honest. First, every insight carries its evidence
//! trail: a belief without provenance is deleted, not stored. Second, insights
//! decay: an unconfirmed belief's confidence falls toward its floor and expires
//! rather than lingering forever. The store is the agent's self-model, and a
//! self-model that never forgets is a prejudice.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::evidence::EvidenceTrail;

/// How many insights the store keeps at most. The oldest-expiring fall out.
pub const MAX_INSIGHTS: usize = 256;

/// The kind of belief an insight records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsightKind {
    /// A pattern in what fails and why.
    FailurePattern,
    /// A pattern in when things happen (hours, weekdays).
    TemporalPattern,
    /// A preference the user's decisions revealed.
    Preference,
    /// A capacity or resource fact (budgets, disk, rate limits).
    Capacity,
    /// A recurring workflow worth offering to automate.
    Routine,
}

impl InsightKind {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            InsightKind::FailurePattern => "failure_pattern",
            InsightKind::TemporalPattern => "temporal_pattern",
            InsightKind::Preference => "preference",
            InsightKind::Capacity => "capacity",
            InsightKind::Routine => "routine",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<InsightKind> {
        match value {
            "failure_pattern" => Some(InsightKind::FailurePattern),
            "temporal_pattern" => Some(InsightKind::TemporalPattern),
            "preference" => Some(InsightKind::Preference),
            "capacity" => Some(InsightKind::Capacity),
            "routine" => Some(InsightKind::Routine),
            _ => None,
        }
    }
}

/// One durable belief about the installation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Insight {
    /// Stable id, `insight_<uuid>`.
    pub id: String,
    /// The kind of belief.
    pub kind: InsightKind,
    /// The normalized subject the belief is about: a signature, a kind, a tool
    /// name.
    pub subject: String,
    /// The one-line statement of the belief.
    pub statement: String,
    /// Confidence 0..=1. Below [`Self::FLOOR`] the belief expires.
    pub confidence: f64,
    /// How many observations support it.
    pub support: u32,
    /// The evidence trail. An insight without evidence is refused at creation.
    pub evidence: EvidenceTrail,
    /// When the belief was formed.
    pub created_at: String,
    /// When the belief was last reinforced.
    pub updated_at: String,
    /// When the belief expires if never reinforced again.
    pub expires_at: String,
}

impl Insight {
    /// The confidence floor: at or below this an insight is expired, not kept.
    pub const FLOOR: f64 = 0.15;

    /// The confidence ceiling for a single reinforcement step.
    pub const CEILING: f64 = 0.95;

    /// The default lifetime of an unrefreshed belief.
    pub const DEFAULT_TTL_DAYS: i64 = 14;

    /// Form a new belief. Refused (returns `None`) when the evidence trail is
    /// empty or the confidence is out of range — a belief without provenance
    /// is exactly what this store refuses to be.
    pub fn new(
        kind: InsightKind,
        subject: impl Into<String>,
        statement: impl Into<String>,
        confidence: f64,
        evidence: EvidenceTrail,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<Self> {
        if evidence.is_empty() {
            return None;
        }
        let confidence = confidence.clamp(0.0, 1.0);
        if confidence <= 0.0 {
            return None;
        }
        let created = now.to_rfc3339();
        Some(Insight {
            id: format!("insight_{}", uuid::Uuid::new_v4()),
            kind,
            subject: subject.into(),
            statement: statement.into(),
            confidence,
            support: 1,
            evidence,
            created_at: created.clone(),
            updated_at: created.clone(),
            expires_at: (now + chrono::Duration::days(Self::DEFAULT_TTL_DAYS)).to_rfc3339(),
        })
    }

    /// Reinforce the belief with another observation.
    pub fn reinforce(&mut self, weight: f64, now: chrono::DateTime<chrono::Utc>) {
        self.support = self.support.saturating_add(1);
        // Each reinforcement moves confidence a shrinking step toward the
        // ceiling: the 50th confirmation should barely move the number.
        let step = (Self::CEILING - self.confidence) * 0.25 * weight.clamp(0.0, 1.0);
        self.confidence = (self.confidence + step).clamp(0.0, Self::CEILING);
        self.updated_at = now.to_rfc3339();
        self.expires_at = (now + chrono::Duration::days(Self::DEFAULT_TTL_DAYS)).to_rfc3339();
    }

    /// Age the belief: confidence decays 10% per day of staleness toward zero.
    pub fn decay(&mut self, now: chrono::DateTime<chrono::Utc>) {
        let updated = chrono::DateTime::parse_from_rfc3339(&self.updated_at)
            .map(|time| time.with_timezone(&chrono::Utc))
            .unwrap_or(now);
        let days = (now - updated).num_days().max(0) as f64;
        if days > 0.0 {
            self.confidence *= 0.9_f64.powf(days);
        }
    }

    /// Whether the belief has decayed below the floor and should be expired.
    pub fn is_expired(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        if self.confidence <= Self::FLOOR {
            return true;
        }
        chrono::DateTime::parse_from_rfc3339(&self.expires_at)
            .map(|expires| now > expires)
            .unwrap_or(false)
    }
}

/// The store: the agent's evolving self-model.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InsightStore {
    insights: HashMap<String, Insight>,
}

impl InsightStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record or reinforce a belief about `subject`.
    ///
    /// When a live belief of the same kind and subject exists it is reinforced
    /// (its statement stays the first one; stability beats novelty in a
    /// self-model) and `evidence` is folded into its trail. Otherwise a new
    /// insight is formed, provided the evidence is real.
    pub fn observe(
        &mut self,
        kind: InsightKind,
        subject: &str,
        statement: &str,
        confidence: f64,
        evidence: EvidenceTrail,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<String> {
        if let Some(existing) = self
            .insights
            .values_mut()
            .find(|insight| insight.kind == kind && insight.subject == subject)
        {
            existing.reinforce(confidence, now);
            for item in evidence.items() {
                existing.evidence.push(item.clone());
            }
            return Some(existing.id.clone());
        }
        let insight = Insight::new(kind, subject, statement, confidence, evidence, now)?;
        let id = insight.id.clone();
        self.insights.insert(id.clone(), insight);
        self.enforce_cap();
        Some(id)
    }

    /// Expire decayed beliefs and age the rest. Returns how many expired.
    pub fn maintain(&mut self, now: chrono::DateTime<chrono::Utc>) -> usize {
        for insight in self.insights.values_mut() {
            insight.decay(now);
        }
        let before = self.insights.len();
        self.insights.retain(|_, insight| !insight.is_expired(now));
        before - self.insights.len()
    }

    /// The live insights, strongest first.
    pub fn live(&self, now: chrono::DateTime<chrono::Utc>) -> Vec<&Insight> {
        let mut insights: Vec<&Insight> = self
            .insights
            .values()
            .filter(|insight| !insight.is_expired(now))
            .collect();
        insights.sort_by(|a, b| {
            b.confidence
                .partial_cmp(&a.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        insights
    }

    /// The insights about one subject, strongest first.
    pub fn about(&self, subject: &str, now: chrono::DateTime<chrono::Utc>) -> Vec<&Insight> {
        self.live(now)
            .into_iter()
            .filter(|insight| insight.subject == subject)
            .collect()
    }

    /// How many beliefs the store holds.
    pub fn len(&self) -> usize {
        self.insights.len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.insights.is_empty()
    }

    /// The prompt-side summary judgment reads: at most ten lines, strongest
    /// beliefs first, each with its confidence. This is the account of what the
    /// agent believes about the installation that travels with every model
    /// judgment.
    pub fn summary_for_prompt(&self, now: chrono::DateTime<chrono::Utc>) -> String {
        let live = self.live(now);
        if live.is_empty() {
            return "(no insights yet)".to_string();
        }
        live.iter()
            .take(10)
            .map(|insight| {
                format!(
                    "- [{}] {} (confidence {:.2}, support {})",
                    insight.kind.as_str(),
                    insight.statement,
                    insight.confidence,
                    insight.support
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The store as JSON for persistence.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Restore from JSON; junk is an empty store, never a failure to start.
    pub fn from_json(value: serde_json::Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }

    fn enforce_cap(&mut self) {
        if self.insights.len() <= MAX_INSIGHTS {
            return;
        }
        let mut ids: Vec<(String, f64)> = self
            .insights
            .values()
            .map(|insight| (insight.id.clone(), insight.confidence))
            .collect();
        ids.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let excess = self.insights.len() - MAX_INSIGHTS;
        for (id, _) in ids.into_iter().take(excess) {
            self.insights.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::EvidenceItem;

    fn trail() -> EvidenceTrail {
        let mut trail = EvidenceTrail::new();
        trail.push(EvidenceItem::new(
            "signal",
            "run-failed:db",
            "run failed on db",
            0.6,
        ));
        trail
    }

    #[test]
    fn insight_without_evidence_is_refused() {
        let insight = Insight::new(
            InsightKind::FailurePattern,
            "run-failed:db",
            "the db run fails",
            0.5,
            EvidenceTrail::new(),
            chrono::Utc::now(),
        );
        assert!(insight.is_none());
    }

    #[test]
    fn observe_creates_then_reinforces_one_belief() {
        let now = chrono::Utc::now();
        let mut store = InsightStore::new();
        let first = store
            .observe(
                InsightKind::FailurePattern,
                "run-failed:db",
                "db run fails",
                0.4,
                trail(),
                now,
            )
            .unwrap();
        let second = store
            .observe(
                InsightKind::FailurePattern,
                "run-failed:db",
                "db run fails",
                0.6,
                trail(),
                now,
            )
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(store.len(), 1);
        let insight = store.about("run-failed:db", now)[0];
        assert_eq!(insight.support, 2);
        assert!(insight.confidence > 0.4);
    }

    #[test]
    fn reinforcement_has_diminishing_steps() {
        let now = chrono::Utc::now();
        let mut store = InsightStore::new();
        store.observe(
            InsightKind::Preference,
            "kind:run_failed",
            "user accepts failure cards",
            0.3,
            trail(),
            now,
        );
        let mut previous = store.about("kind:run_failed", now)[0].confidence;
        for _ in 0..5 {
            store.observe(
                InsightKind::Preference,
                "kind:run_failed",
                "user accepts failure cards",
                0.9,
                trail(),
                now,
            );
            let current = store.about("kind:run_failed", now)[0].confidence;
            assert!(current > previous);
            previous = current;
        }
        assert!(previous < Insight::CEILING);
    }

    #[test]
    fn decay_expires_stale_beliefs() {
        let now = chrono::Utc::now();
        let mut store = InsightStore::new();
        store.observe(
            InsightKind::Capacity,
            "disk",
            "disk is tight",
            0.4,
            trail(),
            now,
        );
        let later = now + chrono::Duration::days(40);
        assert_eq!(store.maintain(later), 1);
        assert!(store.is_empty());
    }

    #[test]
    fn reinforce_resets_the_expiry_clock() {
        let now = chrono::Utc::now();
        let mut store = InsightStore::new();
        store.observe(InsightKind::Preference, "kind", "pref", 0.5, trail(), now);
        let later = now + chrono::Duration::days(10);
        store.observe(InsightKind::Preference, "kind", "pref", 0.5, trail(), later);
        let much_later = now + chrono::Duration::days(20);
        assert_eq!(store.maintain(much_later), 0);
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn prompt_summary_lists_beliefs_with_confidence() {
        let now = chrono::Utc::now();
        let mut store = InsightStore::new();
        store.observe(
            InsightKind::FailurePattern,
            "db",
            "db run fails at night",
            0.7,
            trail(),
            now,
        );
        assert!(store.summary_for_prompt(now).contains("[failure_pattern]"));
        assert!(store.summary_for_prompt(now).contains("0.70"));
        assert_eq!(
            InsightStore::new().summary_for_prompt(now),
            "(no insights yet)"
        );
    }

    #[test]
    fn json_round_trip_and_junk_is_empty() {
        let now = chrono::Utc::now();
        let mut store = InsightStore::new();
        store.observe(
            InsightKind::Routine,
            "deploy",
            "deploys cluster on fridays",
            0.5,
            trail(),
            now,
        );
        let restored = InsightStore::from_json(store.to_json());
        assert_eq!(restored.len(), 1);
        assert!(InsightStore::from_json(serde_json::json!("junk")).is_empty());
    }
}
