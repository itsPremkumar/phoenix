use serde::{Deserialize, Serialize};

use crate::lifecycle_jobs::{
    is_valid_at, job_request, now_rfc3339, states, storage_error, FactRow, FactSelector, JobResult,
    MemoryRecord, Substrate, SubstrateCategory, SubstratePillar,
};

pub const TEMPORAL_FACT_SOURCE_KIND: &str = "temporal_fact";

pub const FACT_DEFAULT_CONFIDENCE: f64 = 0.75;

pub const FACT_SCAN_LIMIT: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Predicate {
    #[serde(default)]
    pub predicate: String,
    #[serde(default)]
    pub object: String,
}

#[derive(Clone)]
pub struct TemporalGraph {
    substrate: Substrate,
}

impl TemporalGraph {
    pub fn new(substrate: Substrate) -> Self {
        TemporalGraph { substrate }
    }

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

    pub async fn retract(&self, fact_id: &str, at: &str) -> JobResult<bool> {
        self.substrate
            .close_record(fact_id, None, at)
            .await
            .map_err(|error| storage_error(format!("temporal: retract: {error}")))
    }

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

    pub async fn fact_record(&self, fact_id: &str) -> JobResult<Option<MemoryRecord>> {
        self.substrate
            .record(fact_id)
            .await
            .map_err(|error| storage_error(format!("temporal: fetch: {error}")))
    }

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
        self.assert_fact(
            owner, workspace, about, predicate, new_object, at, confidence,
        )
        .await
    }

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

        let at_t1 = graph
            .facts_as_of("owner-a", "ws", "postgres", T1)
            .await
            .unwrap();
        assert_eq!(at_t1.len(), 1);
        assert_eq!(at_t1[0].object, "14");
        assert_eq!(at_t1[0].record_id, old);

        let at_t3 = graph
            .facts_as_of("owner-a", "ws", "postgres", T3)
            .await
            .unwrap();
        assert_eq!(at_t3.len(), 1);
        assert_eq!(at_t3[0].object, "16");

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
