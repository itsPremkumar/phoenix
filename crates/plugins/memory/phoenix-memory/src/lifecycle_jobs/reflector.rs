//! The reflector (Wave-4 job 3): traces become insights, at low trust.
//!
//! Cron- or on-demand-scheduled synthesis per the memory plan: fetch the
//! records a topic's window actually touched, pull their recall traces (the
//! metamemory layer — what was queried, when, at what rank), and assemble a
//! reflection draft. The **caller's model** synthesizes the final text — this
//! job assembles the inputs and, on commit, writes the reflect-pillar record
//! with the given text at LOW trust ([`REFLECTION_TRUST`]): a synthesized
//! insight is never ground truth, and its confidence must not let it outrank
//! the observations it was built from.
//!
//! [`assemble_reflection`] is the read/assembly half (no writes);
//! [`run_reflection`] commits the draft with either the caller's insight text
//! or the mechanical extractive candidate. Both return the same
//! [`ReflectionDraft`] so the caller can log provenance either way.

use serde::{Deserialize, Serialize};

use super::{
    job_request, storage_error, truncate_chars, JobResult, RecallSpec, Substrate,
    SubstrateCategory, SubstratePillar, REFLECTION_TRUST,
};

/// The `source_kind` stamp every reflection carries.
pub const REFLECTION_SOURCE_KIND: &str = "reflect";

/// The reflect record's own calibration confidence: mid-range — the insight is
/// plausible by construction (it cites real traces) but unverified.
pub const REFLECTION_CONFIDENCE: f64 = 0.5;

/// How many candidate records the pass assembles at most.
pub const REFLECTION_INPUT_LIMIT: usize = 16;

/// How many traces per record the pass reads at most.
pub const TRACE_LIMIT: usize = 8;

/// How many distinct traced queries the draft cites at most.
pub const QUERY_CITATION_LIMIT: usize = 16;

/// The time window a reflection looks back over. `None` bounds mean "no bound
/// on that side".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectionWindow {
    /// Window start (RFC3339), inclusive.
    #[serde(default)]
    pub since: Option<String>,
    /// Window end (RFC3339), inclusive.
    #[serde(default)]
    pub until: Option<String>,
    /// How many candidate records to consider.
    #[serde(default = "default_window_limit")]
    pub limit: usize,
}

fn default_window_limit() -> usize {
    REFLECTION_INPUT_LIMIT
}

impl Default for ReflectionWindow {
    fn default() -> Self {
        Self {
            since: None,
            until: None,
            limit: default_window_limit(),
        }
    }
}

/// One input record the draft stands on (the substrate record's projection the
/// draft serializes — never the full record).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReflectionInput {
    /// The record id.
    #[serde(default)]
    pub record_id: String,
    /// The record's text.
    #[serde(default)]
    pub content: String,
    /// When the record was created (RFC3339), when known.
    #[serde(default)]
    pub at: Option<String>,
}

/// A reflection: the assembled inputs, the cited traced queries, the mechanical
/// candidate text, and — after [`run_reflection`] — the committed record id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReflectionDraft {
    /// The topic the reflection is about.
    #[serde(default)]
    pub topic: String,
    /// The window's records the insight is grounded in.
    #[serde(default)]
    pub inputs: Vec<ReflectionInput>,
    /// The real traced queries about the topic (deduplicated, order kept).
    #[serde(default)]
    pub traced_queries: Vec<String>,
    /// The mechanical extractive candidate — the text a caller WITHOUT a model
    /// can commit, and the grounding scaffold for one that has a model.
    #[serde(default)]
    pub candidate_text: String,
    /// The trust the committed record carries (always [`REFLECTION_TRUST`]).
    #[serde(default = "default_reflection_trust")]
    pub trust: f64,
    /// The reflect-pillar record's id once committed.
    #[serde(default)]
    pub reflect_record_id: Option<String>,
}

fn default_reflection_trust() -> f64 {
    REFLECTION_TRUST
}

/// Whether an RFC3339 stamp falls inside the window (inclusive both sides).
/// Unparsable stamps are kept — a missing timestamp never silently drops an
/// input from a reflection.
fn in_window(at: Option<&str>, window: &ReflectionWindow) -> bool {
    let Some(at) = at else {
        return true;
    };
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(at) else {
        return true;
    };
    let parsed = parsed.with_timezone(&chrono::Utc);
    if let Some(since) = &window.since {
        if let Ok(start) = chrono::DateTime::parse_from_rfc3339(since) {
            if parsed < start.with_timezone(&chrono::Utc) {
                return false;
            }
        }
    }
    if let Some(until) = &window.until {
        if let Ok(end) = chrono::DateTime::parse_from_rfc3339(until) {
            if parsed > end.with_timezone(&chrono::Utc) {
                return false;
            }
        }
    }
    true
}

/// The mechanical extractive draft: topic, the observed records (bounded,
/// trimmed), and the recurring traced queries. Deterministic — same inputs,
/// same text — so the caller's model has a stable scaffold to rewrite and the
/// committed record always cites real material.
pub fn assemble_draft(
    topic: &str,
    inputs: &[ReflectionInput],
    traced_queries: &[String],
) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("Reflection on {}", topic));
    if !inputs.is_empty() {
        lines.push(format!("Grounded in {} record(s):", inputs.len()));
        for input in inputs.iter().take(REFLECTION_INPUT_LIMIT) {
            lines.push(format!("- {}", truncate_chars(input.content.trim(), 160)));
        }
    } else {
        lines.push("No records touched this topic in the window.".to_string());
    }
    if !traced_queries.is_empty() {
        lines.push("Recurring queries:".to_string());
        let citations: Vec<String> = traced_queries
            .iter()
            .take(QUERY_CITATION_LIMIT)
            .map(|query| truncate_chars(query, 120))
            .collect();
        lines.push(citations.join("; "));
    }
    lines.join(&super::newline())
}

/// Read/assembly half: fetch the topic's windowed records and their traces and
/// return the draft WITHOUT writing anything. The inputs are the recall hits
/// for the topic whose creation time falls inside the window; the traced
/// queries are the hits' recall traces, deduplicated in trace order.
pub async fn assemble_reflection(
    substrate: &Substrate,
    owner: &str,
    topic: &str,
    window: &ReflectionWindow,
) -> JobResult<ReflectionDraft> {
    let spec = RecallSpec {
        owner: owner.to_string(),
        workspace: String::new(),
        project: None,
        query_text: topic.to_string(),
        query_vector: None,
        limit: window.limit.max(1),
        weights: None,
    };
    let hits = substrate
        .recall(&spec)
        .await
        .map_err(|error| storage_error(format!("reflector: recall: {error}")))?;

    let mut inputs: Vec<ReflectionInput> = Vec::new();
    let mut traced_queries: Vec<String> = Vec::new();
    for hit in hits.iter().take(window.limit.max(1)) {
        let Some(record) = substrate
            .record(&hit.record_id)
            .await
            .map_err(|error| storage_error(format!("reflector: hydrating hit: {error}")))?
        else {
            continue;
        };
        if !in_window(Some(record.created_at.as_str()), window) {
            continue;
        }
        for trace in substrate
            .recent_traces(&record.id, TRACE_LIMIT)
            .await
            .map_err(|error| storage_error(format!("reflector: traces: {error}")))?
        {
            if !trace.query.is_empty() && !traced_queries.contains(&trace.query) {
                traced_queries.push(trace.query);
            }
        }
        inputs.push(ReflectionInput {
            record_id: record.id,
            content: record.content,
            at: Some(record.created_at),
        });
    }

    let candidate_text = assemble_draft(topic, &inputs, &traced_queries);
    Ok(ReflectionDraft {
        topic: topic.to_string(),
        inputs,
        traced_queries,
        candidate_text,
        trust: REFLECTION_TRUST,
        reflect_record_id: None,
    })
}

/// The full job: assemble the draft, then commit a reflect-pillar record with
/// the given text — the caller's model's synthesis when `insight` is `Some`,
/// the mechanical candidate otherwise. The record carries LOW trust
/// ([`REFLECTION_TRUST`]) per the plan: reflections cite experience, they do
/// not outrank it.
pub async fn run_reflection(
    substrate: &Substrate,
    owner: &str,
    workspace: &str,
    topic: &str,
    window: &ReflectionWindow,
    insight: Option<String>,
) -> JobResult<ReflectionDraft> {
    let mut draft = assemble_reflection(substrate, owner, topic, window).await?;
    let text = match insight {
        Some(text) if !text.trim().is_empty() => text,
        _ => draft.candidate_text.clone(),
    };
    let mut req = job_request(owner, workspace, &text);
    req.pillar = Some(SubstratePillar::Reflection);
    req.category = Some(SubstrateCategory::Knowledge);
    req.about = Some(topic.to_string());
    req.confidence = Some(REFLECTION_CONFIDENCE);
    req.trust = Some(REFLECTION_TRUST);
    req.source_kind = Some(REFLECTION_SOURCE_KIND.to_string());
    req.tags = vec!["reflection".to_string()];

    let record_id = substrate
        .remember(&req)
        .await
        .map_err(|error| storage_error(format!("reflector: committing reflection: {error}")))?;
    draft.reflect_record_id = Some(record_id);
    draft.trust = REFLECTION_TRUST;
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;
    use crate::lifecycle_jobs::{RecallHit, RecallTrace};

    fn hit(record_id: &str, text: &str) -> RecallHit {
        RecallHit {
            record_id: record_id.to_string(),
            text: text.to_string(),
            score: 0.9,
            source: "test".to_string(),
            at: String::new(),
            graph_context: Vec::new(),
        }
    }

    fn seeded() -> (Substrate, Arc<MockSubstrate>) {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            state.insert(
                "rec_1",
                "deploys failed twice this week at the integration stage",
                Some("deploy-failures"),
                "experiential",
                "episodic",
                "2026-01-05T09:00:00+00:00",
            );
            state.insert(
                "rec_2",
                "the retry script fixed one of the deploy failures",
                Some("deploy-failures"),
                "experiential",
                "episodic",
                "2026-01-06T09:00:00+00:00",
            );
            state.insert(
                "rec_old",
                "an older deploy note outside the window",
                Some("deploy-failures"),
                "experiential",
                "episodic",
                "2025-06-01T09:00:00+00:00",
            );
            state.traces = vec![
                RecallTrace {
                    record_id: "rec_1".to_string(),
                    query: "why did the deploy fail".to_string(),
                    rank: 0,
                    at: None,
                    session: None,
                },
                RecallTrace {
                    record_id: "rec_1".to_string(),
                    query: "why did the deploy fail".to_string(),
                    rank: 1,
                    at: None,
                    session: None,
                },
                RecallTrace {
                    record_id: "rec_2".to_string(),
                    query: "deploy retry script".to_string(),
                    rank: 0,
                    at: None,
                    session: None,
                },
            ];
        }
        let substrate: Substrate = mock.clone();
        (substrate, mock)
    }

    #[tokio::test]
    async fn draft_cites_real_traced_queries_and_windowed_records() {
        let (substrate, mock) = seeded();
        {
            let mut state = mock.lock();
            state.recall_hits = vec![
                hit("rec_1", "deploys failed twice this week"),
                hit("rec_2", "the retry script fixed one failure"),
                hit("rec_old", "an older deploy note"),
            ];
        }
        let window = ReflectionWindow {
            since: Some("2026-01-01T00:00:00+00:00".to_string()),
            until: None,
            limit: 8,
        };
        let draft = assemble_reflection(&substrate, "owner-a", "deploy failures", &window)
            .await
            .unwrap();

        let ids: Vec<&str> = draft
            .inputs
            .iter()
            .map(|input| input.record_id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["rec_1", "rec_2"],
            "the out-of-window record is excluded"
        );
        assert_eq!(
            draft.traced_queries,
            vec![
                "why did the deploy fail".to_string(),
                "deploy retry script".to_string()
            ],
            "deduplicated, trace order"
        );
        assert!(draft.candidate_text.contains("why did the deploy fail"));
        assert!(draft.candidate_text.contains("Grounded in 2 record(s)"));
        assert!(draft.reflect_record_id.is_none(), "assembly writes nothing");
    }

    #[tokio::test]
    async fn committed_reflection_carries_low_trust() {
        let (substrate, mock) = seeded();
        {
            let mut state = mock.lock();
            state.recall_hits = vec![hit("rec_1", "deploys failed twice this week")];
        }
        let draft = run_reflection(
            &substrate,
            "owner-a",
            "test",
            "deploy failures",
            &ReflectionWindow::default(),
            None,
        )
        .await
        .unwrap();

        let id = draft.reflect_record_id.clone().expect("committed");
        assert!((draft.trust - REFLECTION_TRUST).abs() < 1e-9);
        let state = mock.lock();
        let record = state.find(&id).expect("record written");
        assert_eq!(record.pillar, "reflection");
        assert!((record.trust - REFLECTION_TRUST).abs() < 1e-9);
        assert_eq!(record.about.as_deref(), Some("deploy failures"));
        assert_eq!(record.category, "knowledge");
    }

    #[tokio::test]
    async fn the_callers_insight_text_wins() {
        let (substrate, mock) = seeded();
        {
            let mut state = mock.lock();
            state.recall_hits = vec![hit("rec_1", "deploys failed twice this week")];
        }
        let insight = "Integration, not code quality, is the deploy bottleneck.".to_string();
        let draft = run_reflection(
            &substrate,
            "owner-a",
            "test",
            "deploy failures",
            &ReflectionWindow::default(),
            Some(insight.clone()),
        )
        .await
        .unwrap();

        let id = draft.reflect_record_id.expect("committed");
        let state = mock.lock();
        let record = state.find(&id).expect("record written");
        assert_eq!(record.content, insight);
    }

    #[test]
    fn assemble_draft_handles_the_empty_window() {
        let text = assemble_draft("quiet topic", &[], &[]);
        assert!(text.contains("No records touched this topic"));
        assert!(!text.contains("Recurring queries"));
    }
}
