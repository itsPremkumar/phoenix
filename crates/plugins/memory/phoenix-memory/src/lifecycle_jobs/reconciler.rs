//! The reconciler (Wave-4 job 6): every write meets what is already believed.
//!
//! The reconciliation pillar's bulk pre-screen (plan §2.3 / Wave-4): before an
//! incoming assertion lands, find the active records sharing its subject key
//! (`about`) and route the write:
//!
//! * **Identical** (normalized text matches the newest same-subject record):
//!   skip — the belief already exists, and a duplicate would just dilute it.
//! * **Same stream** (incoming and existing carry the same trust pillar):
//!   supersede — the newer assertion replaces the older one through the
//!   substrate's tri-temporal chain writer, both values stay queryable.
//! * **Cross stream** (authoritative says one thing, experience says another):
//!   uncertainty — [`SubstrateApi::reconcile`] writes both assertions and links
//!   them through an uncertainty record. A conflict is stored, never blended.
//! * **No prior record**: plain remember.
//!
//! The calibration gate itself stays in the substrate's remember: this job
//! pre-screens and routes; the substrate decides whether an assertion is even
//! confident enough to be a belief. The decision is pure
//! ([`decide_reconciliation`], [`normalize`]); [`run_reconciliation`] applies it
//! to one write and [`run_bulk_reconciliation`] to a batch.
//!
//! When several active records share the subject, the **newest** one is the
//! stream head the incoming write is measured against — the others stay visible
//! through their supersession chains.

use serde::{Deserialize, Serialize};

use super::{
    states, storage_error, JobResult, MemoryRecord, RecordSelector, RememberRequest, Substrate,
    SubstratePillar, SubstrateReconcileOutcome,
};

/// How many same-subject actives the pre-screen considers at most (the newest
/// win).
pub const RECONCILIATION_FANOUT: usize = 32;

/// The routing decision for one incoming write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReconcileMode {
    /// No same-subject record existed: the write lands as a plain remember.
    Committed,
    /// The belief already exists verbatim: nothing was written.
    Skipped,
    /// Same stream, differing content: the new record superseded the old one.
    Superseded,
    /// Cross-stream conflict: both assertions stand, linked by an uncertainty
    /// record.
    Uncertainty,
}

impl ReconcileMode {
    /// Wire name of the reconciliation mode.
    pub fn as_str(&self) -> &'static str {
        match self {
            ReconcileMode::Committed => "committed",
            ReconcileMode::Skipped => "skipped",
            ReconcileMode::Superseded => "superseded",
            ReconcileMode::Uncertainty => "uncertainty",
        }
    }
}

/// Serde's default mode for a decoded outcome: a plain commit.
impl Default for ReconcileMode {
    fn default() -> Self {
        ReconcileMode::Committed
    }
}

/// What one reconciliation did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReconcileOutcome {
    /// The routing decision.
    #[serde(default)]
    pub mode: ReconcileMode,
    /// The same-subject record the write was measured against, when one existed.
    #[serde(default)]
    pub existing_record_id: Option<String>,
    /// The record the write produced, when it wrote.
    #[serde(default)]
    pub new_record_id: Option<String>,
    /// The uncertainty record linking the conflict, for
    /// [`ReconcileMode::Uncertainty`].
    #[serde(default)]
    pub uncertainty_record_id: Option<String>,
    /// The record the write replaced, for [`ReconcileMode::Superseded`].
    #[serde(default)]
    pub superseded_record_id: Option<String>,
}

impl ReconcileOutcome {
    /// A plain-commit outcome.
    pub fn committed(new_record_id: Option<String>) -> Self {
        ReconcileOutcome {
            mode: ReconcileMode::Committed,
            existing_record_id: None,
            new_record_id,
            uncertainty_record_id: None,
            superseded_record_id: None,
        }
    }
}

/// The pure decision, before any substrate effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconciliationPlan {
    /// Nothing shares the subject: write it.
    Commit,
    /// The newest same-subject record already says this: skip.
    Skip { existing: String },
    /// Same stream, differing content: supersede the stream head.
    Supersede { existing: String },
    /// Cross-stream conflict: reconcile through the substrate.
    Uncertainty { existing: String },
}

/// Normalize content for the identical test: lowercase, whitespace collapsed.
/// Punctuation is kept — "5432" vs "5432." is noise, but "is" vs "is not" must
/// never normalize together.
pub fn normalize(text: &str) -> String {
    text.split_whitespace()
        .map(|word| word.to_lowercase())
        .collect::<Vec<String>>()
        .join(" ")
}

/// The incoming write's pillar as a schema string (experiential when unset,
/// the substrate's own default).
fn incoming_pillar(req: &RememberRequest) -> &str {
    req.pillar
        .map(|pillar| pillar.as_str())
        .unwrap_or_else(|| SubstratePillar::Experiential.as_str())
}

/// The pure decision: how does `incoming` meet `existing` (the same-subject
/// actives, newest last or unordered)?
///
/// The stream head is the existing record with the greatest `created_at`
/// (string order over RFC3339 is the tie-breaker the substrate's own stamps
/// obey). Identical normalized content skips; a pillar mismatch (authoritative
/// vs experiential, or any cross-stream pair) reconciles into uncertainty;
/// same-stream differing content supersedes.
pub fn decide_reconciliation(
    incoming: &RememberRequest,
    existing: &[MemoryRecord],
) -> ReconciliationPlan {
    let Some(about) = incoming
        .about
        .as_deref()
        .filter(|about| !about.trim().is_empty())
    else {
        // No subject key: the pre-screen cannot match anything; the write
        // commits and the substrate's own gates apply.
        return ReconciliationPlan::Commit;
    };
    let head = existing
        .iter()
        .filter(|record| record.state == states::ACTIVE && record.about.as_deref() == Some(about))
        .max_by(|a, b| a.created_at.cmp(&b.created_at));
    let Some(head) = head else {
        return ReconciliationPlan::Commit;
    };
    if normalize(&incoming.content) == normalize(&head.content) {
        return ReconciliationPlan::Skip {
            existing: head.id.clone(),
        };
    }
    if incoming_pillar(incoming) == head.pillar {
        ReconciliationPlan::Supersede {
            existing: head.id.clone(),
        }
    } else {
        ReconciliationPlan::Uncertainty {
            existing: head.id.clone(),
        }
    }
}

/// Pre-screen and route ONE incoming write. Requires the request to carry an
/// `about` subject key — a reconciliation without a subject cannot match, so
/// the caller either sets one or writes through plain remember.
pub async fn run_reconciliation(
    substrate: &Substrate,
    incoming: &RememberRequest,
) -> JobResult<ReconcileOutcome> {
    if incoming
        .about
        .as_deref()
        .filter(|about| !about.trim().is_empty())
        .is_none()
    {
        return Err(storage_error(
            "reconciler: the incoming request must carry an `about` subject key",
        ));
    }
    let about = incoming.about.clone().unwrap_or_default();
    let existing = substrate
        .active_records(
            &RecordSelector::active(
                &incoming.owner_id,
                incoming.workspace.as_deref().unwrap_or(""),
            )
            .with_about(&about)
            .with_limit(RECONCILIATION_FANOUT),
        )
        .await
        .map_err(|error| storage_error(format!("reconciler: subject scan: {error}")))?;

    match decide_reconciliation(incoming, &existing) {
        ReconciliationPlan::Commit => {
            let id = substrate
                .remember(incoming)
                .await
                .map_err(|error| storage_error(format!("reconciler: remember: {error}")))?;
            Ok(ReconcileOutcome::committed(Some(id)))
        }
        ReconciliationPlan::Skip { existing } => Ok(ReconcileOutcome {
            mode: ReconcileMode::Skipped,
            existing_record_id: Some(existing),
            ..ReconcileOutcome::default()
        }),
        ReconciliationPlan::Supersede { existing }
        | ReconciliationPlan::Uncertainty { existing } => {
            // Both conflict routes defer to the substrate's canonical reconcile
            // writer: it applies the calibration gate and the pillar logic, so a
            // below-floor or cross-stream write the pre-screen mispredicted is
            // still routed correctly (supersede / uncertainty / gated).
            let outcome = substrate
                .reconcile(incoming, &existing)
                .await
                .map_err(|error| storage_error(format!("reconciler: reconcile: {error}")))?;
            Ok(substrate_outcome(outcome, existing))
        }
    }
}

/// Map the substrate's reconcile result onto the job's outcome shape.
fn substrate_outcome(outcome: SubstrateReconcileOutcome, existing: String) -> ReconcileOutcome {
    use crate::storage_backend::memory_substrate::ReconcileMode as SubstrateMode;
    let mode = match outcome.mode {
        SubstrateMode::Uncertainty => ReconcileMode::Uncertainty,
        // The substrate may still supersede (e.g. its own gate routed a
        // below-floor write differently than the pre-screen assumed); honor it.
        SubstrateMode::Superseded | SubstrateMode::Gated => ReconcileMode::Superseded,
    };
    ReconcileOutcome {
        mode,
        existing_record_id: outcome.superseded_record_id.clone().or(Some(existing)),
        new_record_id: Some(outcome.new_record_id),
        uncertainty_record_id: outcome.uncertainty_record_id,
        superseded_record_id: outcome.superseded_record_id,
    }
}

/// Pre-screen a batch of writes, in order, isolating failures: one bad request
/// never fails the batch. Each entry reports its own outcome or error string.
pub async fn run_bulk_reconciliation(
    substrate: &Substrate,
    batch: &[RememberRequest],
) -> Vec<Result<ReconcileOutcome, String>> {
    let mut results = Vec::with_capacity(batch.len());
    for request in batch {
        results.push(
            run_reconciliation(substrate, request)
                .await
                .map_err(|error| error.to_string()),
        );
    }
    results
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;
    use crate::lifecycle_jobs::states;

    const T1: &str = "2026-01-01T09:00:00+00:00";
    const T2: &str = "2026-01-02T09:00:00+00:00";

    fn request(content: &str, pillar: SubstratePillar) -> RememberRequest {
        let mut req = crate::lifecycle_jobs::job_request("owner-a", "test", content);
        req.about = Some("postgres-port".to_string());
        req.pillar = Some(pillar);
        req
    }

    fn seeded() -> (Substrate, Arc<MockSubstrate>) {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            state.insert(
                "head",
                "Postgres runs on port 5432",
                Some("postgres-port"),
                "experiential",
                "knowledge",
                T1,
            );
        }
        let substrate: Substrate = mock.clone();
        (substrate, mock)
    }

    #[test]
    fn identical_content_skips_after_normalization() {
        let mock_state = MockSubstrate::new();
        mock_state.lock().insert(
            "head",
            "Postgres   runs on port 5432",
            Some("postgres-port"),
            "experiential",
            "knowledge",
            T1,
        );
        let existing = mock_state.lock().records.clone();
        let plan = decide_reconciliation(
            &request("postgres runs on PORT 5432", SubstratePillar::Experiential),
            &existing,
        );
        assert_eq!(
            plan,
            ReconciliationPlan::Skip {
                existing: "head".to_string()
            }
        );
    }

    #[test]
    fn same_stream_conflict_supersedes() {
        let mock_state = MockSubstrate::new();
        mock_state.lock().insert(
            "head",
            "Postgres runs on port 5432",
            Some("postgres-port"),
            "experiential",
            "knowledge",
            T1,
        );
        let existing = mock_state.lock().records.clone();
        let plan = decide_reconciliation(
            &request("Postgres runs on port 6543", SubstratePillar::Experiential),
            &existing,
        );
        assert_eq!(
            plan,
            ReconciliationPlan::Supersede {
                existing: "head".to_string()
            }
        );
    }

    #[test]
    fn authoritative_vs_experiential_reconciles_into_uncertainty() {
        let mock_state = MockSubstrate::new();
        mock_state.lock().insert(
            "doc",
            "The vendor documents port 5432",
            Some("postgres-port"),
            "authoritative",
            "knowledge",
            T1,
        );
        let existing = mock_state.lock().records.clone();
        let plan = decide_reconciliation(
            &request("Postgres runs on port 6543", SubstratePillar::Experiential),
            &existing,
        );
        assert_eq!(
            plan,
            ReconciliationPlan::Uncertainty {
                existing: "doc".to_string()
            }
        );
    }

    #[test]
    fn the_newest_same_subject_record_is_the_stream_head() {
        let mock_state = MockSubstrate::new();
        {
            let mut state = mock_state.lock();
            state.insert(
                "old",
                "Postgres runs on port 5432",
                Some("postgres-port"),
                "experiential",
                "knowledge",
                T1,
            );
            state.insert(
                "new",
                "Postgres moved to port 6543",
                Some("postgres-port"),
                "experiential",
                "knowledge",
                T2,
            );
        }
        let existing = mock_state.lock().records.clone();
        let plan = decide_reconciliation(
            &request("Postgres moved to port 6543", SubstratePillar::Experiential),
            &existing,
        );
        assert_eq!(
            plan,
            ReconciliationPlan::Skip {
                existing: "new".to_string()
            },
            "identical to the newest, not the oldest"
        );
    }

    #[tokio::test]
    async fn identical_writes_skip_without_touching_the_substrate() {
        let (substrate, mock) = seeded();
        let outcome = run_reconciliation(
            &substrate,
            &request("postgres RUNS on port 5432", SubstratePillar::Experiential),
        )
        .await
        .unwrap();

        assert_eq!(outcome.mode, ReconcileMode::Skipped);
        assert_eq!(outcome.existing_record_id.as_deref(), Some("head"));
        assert!(outcome.new_record_id.is_none());
        let state = mock.lock();
        assert!(
            !state.calls.iter().any(|call| call.starts_with("remember:")),
            "no write happened"
        );
        assert_eq!(state.records.len(), 1);
    }

    #[tokio::test]
    async fn same_stream_writes_supersede_the_head() {
        let (substrate, mock) = seeded();
        let outcome = run_reconciliation(
            &substrate,
            &request("Postgres runs on port 6543", SubstratePillar::Experiential),
        )
        .await
        .unwrap();

        assert_eq!(outcome.mode, ReconcileMode::Superseded);
        assert_eq!(outcome.superseded_record_id.as_deref(), Some("head"));
        assert!(outcome.new_record_id.is_some());

        let state = mock.lock();
        assert_eq!(state.state_of("head").as_deref(), Some(states::SUPERSEDED));
        assert!(state
            .calls
            .iter()
            .any(|call| call.starts_with("supersede:")));
    }

    #[tokio::test]
    async fn cross_stream_conflicts_go_through_the_substrate_reconcile() {
        let (substrate, mock) = seeded();
        let outcome = run_reconciliation(
            &substrate,
            &request("Postgres runs on port 6543", SubstratePillar::Authoritative),
        )
        .await
        .unwrap();

        assert_eq!(
            outcome.mode,
            ReconcileMode::Superseded,
            "the mock defaults to same-stream supersession"
        );
        let state = mock.lock();
        assert!(state
            .calls
            .iter()
            .any(|call| call.starts_with("reconcile:")));
    }

    #[tokio::test]
    async fn a_conflicting_uncertainty_outcome_maps_back() {
        let (substrate, mock) = seeded();
        {
            let mut state = mock.lock();
            state.reconcile_result = Some(SubstrateReconcileOutcome {
                mode: crate::storage_backend::memory_substrate::ReconcileMode::Uncertainty,
                new_record_id: "rec_0002".to_string(),
                uncertainty_record_id: Some("rec_0003".to_string()),
                superseded_record_id: None,
            });
        }
        let outcome = run_reconciliation(
            &substrate,
            &request("Postgres runs on port 6543", SubstratePillar::Experiential),
        )
        .await
        .unwrap();

        assert_eq!(outcome.mode, ReconcileMode::Uncertainty);
        assert_eq!(outcome.uncertainty_record_id.as_deref(), Some("rec_0003"));
    }

    #[tokio::test]
    async fn fresh_subjects_commit_and_missing_about_is_rejected() {
        let mock = Arc::new(MockSubstrate::new());
        let substrate: Substrate = mock.clone();

        let mut fresh = request("Redis runs on port 6379", SubstratePillar::Experiential);
        fresh.about = Some("redis-port".to_string());
        let outcome = run_reconciliation(&substrate, &fresh).await.unwrap();
        assert_eq!(outcome.mode, ReconcileMode::Committed);
        assert!(outcome.new_record_id.is_some());

        let mut subjectless = request("a fact with no subject", SubstratePillar::Experiential);
        subjectless.about = None;
        let error = run_reconciliation(&substrate, &subjectless)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("about"));
    }

    #[tokio::test]
    async fn the_bulk_prescreen_isolates_failures() {
        let (substrate, _mock) = seeded();
        let good = request("Postgres runs on port 6543", SubstratePillar::Experiential);
        let mut bad = request("no subject here", SubstratePillar::Experiential);
        bad.about = None;

        let results = run_bulk_reconciliation(&substrate, &[good, bad]).await;
        assert_eq!(results.len(), 2);
        assert!(results[0].is_ok());
        assert!(results[1].is_err());
    }

    #[test]
    fn requests_without_subject_keys_commit() {
        // The pure decision treats a subject-less write as unmatchable.
        let mut subjectless = request("anything", SubstratePillar::Experiential);
        subjectless.about = None;
        assert_eq!(
            decide_reconciliation(&subjectless, &[]),
            ReconciliationPlan::Commit
        );
        // And the pillar default is the substrate's, not invented.
        assert_eq!(incoming_pillar(&subjectless), "experiential");
        assert_eq!(
            incoming_pillar(&request("x", SubstratePillar::Authoritative)),
            "authoritative"
        );
    }
}
