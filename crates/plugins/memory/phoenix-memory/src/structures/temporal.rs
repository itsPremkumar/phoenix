//! The temporal knowledge graph (plan W3.2): bi-temporal facts.
//!
//! Entity facts with two clocks, the Zep/Graphiti shape on the substrate's own
//! tri-temporal fields:
//!
//! * **asserted_at** — when someone said it (the statement clock);
//! * **valid_from / valid_until** — when it was actually true (the validity
//!   clock).
//!
//! [`TemporalGraph::assert_fact`] writes the fact with both clocks stamped and
//! automatically closes any still-open fact with the same subject+predicate
//! (the supersession chain: price changed, role changed — history stays
//! queryable). [`TemporalGraph::retract`] closes a fact without a replacement.
//! [`TemporalGraph::facts_as_of`] answers the plan's gate question — "what was
//! true when the incident happened" — with the validity window only
//! (`valid_from <= at < valid_until` or open), so a fact asserted *later* about
//! an *earlier* truth still shows up.
//!
//! Facts ride the substrate's fact writer ([`SubstrateApi::remember_fact`]),
//! which stores the predicate and object structurally alongside the record; the
//! human-readable content is always `{about} {predicate} {object}`.

use serde::{Deserialize, Serialize};

use crate::lifecycle_jobs::{
    is_valid_at, job_request, now_rfc3339, states, storage_error, FactRow, FactSelector, JobResult,
    MemoryRecord, Substrate, SubstrateCategory, SubstratePillar,
};

/// The `source_kind` stamp every temporal fact carries.
pub const TEMPORAL_FACT_SOURCE_KIND: &str = "temporal_fact";

/// The default confidence an asserted fact carries when the caller passes none.
pub const FACT_DEFAULT_CONFIDENCE: f64 = 0.75;

/// How many of a subject's facts one scan considers at most.
pub const FACT_SCAN_LIMIT: usize = 256;

/// A (predicate, object) pair — what a fact asserts about its subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Predicate {
    /// The relation (`uses`, `runs_on`, `reports_to`, `status`, ...).
    #[serde(default)]
    pub predicate: String,
    /// The value the relation points at.
    #[serde(default)]
    pub object: String,
}

/// The bi-temporal fact surface over the substrate.
#[derive(Clone)]
pub struct TemporalGraph {
    substrate: Substrate,
}

impl TemporalGraph {
    /// Build the graph over a substrate handle.
    pub fn new(substrate: Substrate) -> Self {
        TemporalGraph { substrate }
    }

    /// Assert one fact about `about`: content `{about} {predicate} {object}`,
    /// `asserted_at = valid_from = at`, and — the W3.2 supersession chain — any
    /// still-open fact with the same subject+predicate is closed with
    /// `valid_until = at` and `supersedes` pointing at the new fact. Returns
    /// the new fact's record id.
    pub async fn assert_fact(
        &self,
        owner: &str,
        workspace: &str,
        about: &str,
        predicate: &str,
        object: &str,
        at: &str,
        confidence: Option<f64>,
    ) -> JobResult<String> {
        for (value, label) in [
            (about, "about"),
            (predicate, "predicate"),
            (object, "object"),
        ] {
            if value.trim().is_empty() {
                return Err(storage_error(format!(
                    "temporal: the fact {label} must not be empty"
                )));
            }
        }
        let content = format!("{about} {predicate} {object}");
        let mut req = job_request(owner, workspace, &content);
        req.about = Some(about.to_string());
        req.asserted_at = Some(at.to_string());
        req.valid_from = Some(at.to_string());
        req.category = Some(SubstrateCategory::Knowledge);
        req.pillar = Some(SubstratePillar::Authoritative);
        req.confidence = Some(confidence.unwrap_or(FACT_DEFAULT_CONFIDENCE));
        req.source_kind = Some(TEMPORAL_FACT_SOURCE_KIND.to_string());
        req.tags = vec!["temporal_fact".to_string()];

        let fact_id = self
            .substrate
            .remember_fact(&req, predicate, object)
            .await
            .map_err(|error| storage_error(format!("temporal: assert: {error}")))?;

        // The supersession chain: close every still-open fact carrying the
        // same subject+predicate. Older facts about other predicates stay open.
        let open = self
            .substrate
            .facts(&FactSelector {
                owner: owner.to_string(),
                workspace: workspace.to_string(),
                about: about.to_string(),
                limit: FACT_SCAN_LIMIT,
            })
            .await
            .map_err(|error| storage_error(format!("temporal: open-fact scan: {error}")))?;
        for previous in &open {
            if previous.record_id == fact_id || previous.state != states::ACTIVE {
                continue;
            }
            if previous.predicate == predicate && previous.valid_until.is_none() {
                self.substrate
                    .close_record(&previous.record_id, Some(&fact_id), at)
                    .await
                    .map_err(|error| {
                        storage_error(format!("temporal: chaining supersession: {error}"))
                    })?;
            }
        }
        Ok(fact_id)
    }

    /// Retract one fact at `at`: `valid_until = at`, `state = 'superseded'` —
    /// the fact stops being true at that instant and stays queryable in
    /// history. Returns whether a record was closed.
    pub async fn retract(&self, fact_id: &str, at: &str) -> JobResult<bool> {
        self.substrate
            .close_record(fact_id, None, at)
            .await
            .map_err(|error| storage_error(format!("temporal: retract: {error}")))
    }

    /// The facts about `about` that were TRUE at `at` (the validity window
    /// only — the plan's "what was true when the incident happened"), oldest
    /// assertion first. Retracted and superseded facts appear exactly when
    /// their window covers `at`; the currently-true set is `facts_as_of(now)`.
    pub async fn facts_as_of(
        &self,
        owner: &str,
        workspace: &str,
        about: &str,
        at: &str,
    ) -> JobResult<Vec<FactRow>> {
        let all = self
            .substrate
            .facts(&FactSelector {
                owner: owner.to_string(),
                workspace: workspace.to_string(),
                about: about.to_string(),
                limit: FACT_SCAN_LIMIT,
            })
            .await
            .map_err(|error| storage_error(format!("temporal: as-of scan: {error}")))?;
        Ok(all
            .into_iter()
            .filter(|fact| fact.state == states::ACTIVE || fact.state == states::SUPERSEDED)
            .filter(|fact| is_valid_at(fact.valid_from.as_deref(), fact.valid_until.as_deref(), at))
            .collect())
    }

    /// The currently-open facts about `about` (the graph's live view), with
    /// their full tri-temporal stamps.
    pub async fn open_facts(
        &self,
        owner: &str,
        workspace: &str,
        about: &str,
    ) -> JobResult<Vec<FactRow>> {
        let all = self
            .substrate
            .facts(&FactSelector {
                owner: owner.to_string(),
                workspace: workspace.to_string(),
                about: about.to_string(),
                limit: FACT_SCAN_LIMIT,
            })
            .await
            .map_err(|error| storage_error(format!("temporal: open scan: {error}")))?;
        Ok(all
            .into_iter()
            .filter(|fact| fact.state == states::ACTIVE && fact.valid_until.is_none())
            .collect())
    }

    /// Convenience read: one fact's record, for provenance inspection.
    pub async fn fact_record(&self, fact_id: &str) -> JobResult<Option<MemoryRecord>> {
        self.substrate
            .record(fact_id)
            .await
            .map_err(|error| storage_error(format!("temporal: fetch: {error}")))
    }

    /// Retract-with-replacement sugar: close the old fact and assert the new
    /// one in one call, returning the new fact's id.
    pub async fn replace_fact(
        &self,
        owner: &str,
        workspace: &str,
        about: &str,
        predicate: &str,
        new_object: &str,
        at: &str,
        confidence: Option<f64>,
    ) -> JobResult<String> {
        // assert_fact's supersession chain IS the replacement path.
        self.assert_fact(
            owner, workspace, about, predicate, new_object, at, confidence,
        )
        .await
    }

    /// The instant "now" as the graph's callers usually need it.
    pub fn now(&self) -> String {
        now_rfc3339()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;

    fn setup() -> (Substrate, Arc<MockSubstrate>) {
        let mock = Arc::new(MockSubstrate::new());
        let substrate: Substrate = mock.clone();
        (substrate, mock)
    }

    const T1: &str = "2026-01-01T00:00:00+00:00";
    const T2: &str = "2026-02-01T00:00:00+00:00";
    const T3: &str = "2026-03-01T00:00:00+00:00";

    #[tokio::test]
    async fn a_changed_fact_returns_old_then_new_as_of_each_instant() {
        let (substrate, mock) = setup();
        let graph = TemporalGraph::new(substrate);

        let old = graph
            .assert_fact("owner-a", "ws", "postgres", "version", "14", T1, None)
            .await
            .unwrap();
        let new = graph
            .assert_fact("owner-a", "ws", "postgres", "version", "16", T2, None)
            .await
            .unwrap();

        // As of the first instant: version 14.
        let at_t1 = graph
            .facts_as_of("owner-a", "ws", "postgres", T1)
            .await
            .unwrap();
        assert_eq!(at_t1.len(), 1);
        assert_eq!(at_t1[0].object, "14");
        assert_eq!(at_t1[0].record_id, old);

        // As of after the change: version 16 only.
        let at_t3 = graph
            .facts_as_of("owner-a", "ws", "postgres", T3)
            .await
            .unwrap();
        assert_eq!(at_t3.len(), 1);
        assert_eq!(at_t3[0].object, "16");

        // The chain: the old fact closed at T2 pointing at the new one.
        let state = mock.lock();
        let old_fact = state
            .fact_rows
            .iter()
            .find(|fact| fact.record_id == old)
            .unwrap();
        assert_eq!(old_fact.state, "superseded");
        assert_eq!(old_fact.valid_until.as_deref(), Some(T2));
        let old_record = state.find(&old).unwrap();
        assert_eq!(old_record.supersedes.as_deref(), Some(new.as_str()));
        let new_fact = state
            .fact_rows
            .iter()
            .find(|fact| fact.record_id == new)
            .unwrap();
        assert_eq!(new_fact.state, "active");
        assert!(new_fact.valid_until.is_none());
    }

    #[tokio::test]
    async fn retraction_closes_the_window_without_deleting() {
        let (substrate, mock) = setup();
        let graph = TemporalGraph::new(substrate);

        let fact = graph
            .assert_fact("owner-a", "ws", "atlas", "status", "migrating", T1, None)
            .await
            .unwrap();
        let retracted = graph.retract(&fact, T2).await.unwrap();
        assert!(retracted);

        // Before the retraction instant the fact was true; after it, not.
        let at_t1 = graph
            .facts_as_of("owner-a", "ws", "atlas", T1)
            .await
            .unwrap();
        assert_eq!(at_t1.len(), 1);
        let at_t2 = graph
            .facts_as_of("owner-a", "ws", "atlas", T2)
            .await
            .unwrap();
        assert!(at_t2.is_empty());

        // But the row survives for audit.
        let state = mock.lock();
        assert_eq!(state.state_of(&fact).as_deref(), Some("superseded"));
        assert!(state.find(&fact).is_some());
    }

    #[tokio::test]
    async fn different_predicates_do_not_supersede_each_other() {
        let (substrate, _mock) = setup();
        let graph = TemporalGraph::new(substrate);

        graph
            .assert_fact("owner-a", "ws", "alice", "role", "engineer", T1, None)
            .await
            .unwrap();
        graph
            .assert_fact("owner-a", "ws", "alice", "office", "lisbon", T1, None)
            .await
            .unwrap();

        let open = graph.open_facts("owner-a", "ws", "alice").await.unwrap();
        assert_eq!(open.len(), 2, "role and office are independent chains");
        let mut predicates: Vec<&str> = open.iter().map(|fact| fact.predicate.as_str()).collect();
        predicates.sort_unstable();
        assert_eq!(predicates, vec!["office", "role"]);
    }

    #[tokio::test]
    async fn as_of_before_the_validity_start_is_empty() {
        // assert_fact stamps asserted_at AND valid_from together at `at`, so a
        // fact is not true before its assertion instant: the as-of query
        // answers on the validity window, and the window starts at T2.
        let (substrate, _mock) = setup();
        let graph = TemporalGraph::new(substrate);
        graph
            .assert_fact("owner-a", "ws", "incident-7", "severity", "sev2", T2, None)
            .await
            .unwrap();
        let at_t1 = graph
            .facts_as_of("owner-a", "ws", "incident-7", T1)
            .await
            .unwrap();
        assert!(at_t1.is_empty(), "not true before its validity start");
        let at_t2 = graph
            .facts_as_of("owner-a", "ws", "incident-7", T2)
            .await
            .unwrap();
        assert_eq!(at_t2.len(), 1);
    }

    #[tokio::test]
    async fn blank_parts_are_rejected_and_content_is_readable() {
        let (substrate, _mock) = setup();
        let graph = TemporalGraph::new(substrate);
        let error = graph
            .assert_fact("owner-a", "ws", "postgres", "  ", "14", T1, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("predicate"));

        let id = graph
            .assert_fact("owner-a", "ws", "postgres", "version", "16", T1, None)
            .await
            .unwrap();
        let record = graph.fact_record(&id).await.unwrap().unwrap();
        assert_eq!(record.content, "postgres version 16");
        assert_eq!(record.asserted_at, T1);
        assert_eq!(record.valid_from, T1);
    }

    #[test]
    fn predicates_serialize() {
        let predicate = Predicate {
            predicate: "runs_on".to_string(),
            object: "postgres-16".to_string(),
        };
        let text = serde_json::to_string(&predicate).unwrap();
        let back: Predicate = serde_json::from_str(&text).unwrap();
        assert_eq!(back, predicate);
    }
}
