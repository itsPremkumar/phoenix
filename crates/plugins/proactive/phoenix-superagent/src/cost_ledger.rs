//! E1 Cost Ledger — per-ticket / per-role / per-day model cost (plan §5.E E1).
//!
//! The ledger is the superagent's own view of what its model calls cost. One
//! [`CostRecord`] lands per `(ticket, role, request)`: the record id is the
//! deterministic [`crate::ids::key`] of exactly those parts, so a retried write
//! of the same logical call is an idempotent upsert onto the same row (C3
//! algebra — first writer wins).
//!
//! # The usage seam
//!
//! Today's model-call seams expose **no usage data**: the router/assessor
//! adapter ([`crate::engine::eval::ModelAssessorFn`]) returns only the reply
//! text, and the worker executor's model loop lives in the host runtime. The
//! wiring therefore records **turn-level counts** (`input_tokens` /
//! `output_tokens` / `cost_micros` all zero) at each call site and the model
//! layer fills real numbers later:
//!
//! * `role = "assessor"` — recorded by the eval engine's
//!   [`crate::engine::eval::ModelCallObserver`] seam, one row per assessment
//!   invocation (request id = the trigger id, so re-routing the same trigger
//!   never double-counts);
//! * `role = "worker"` — one row per assignment launch (request id = the
//!   assignment id);
//! * `role = "router"` — reserved for the host router adapter, which knows the
//!   provider/model identity and can report real token counts; the coordinator
//!   exposes [`CostLedger`] for it rather than guessing.
//!
//! The `provider` / `model` fields stay `None` at seams that cannot know them
//! (an unknown model must not be invented), and the canonical per-ticket usage
//! for the panel remains the host's runtime read model
//! ([`crate::engine::runtime::RuntimeReadModel::ticket_usage`]) — this ledger
//! is the superagent-local, restart-durable accounting view.

use chrono::{Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::ids;
use crate::storage::repository::SuperagentResult;
use crate::storage::SuperagentRepository;

/// The SurrealDB table the ledger persists into (schema DDL reported for the
/// centrally-declared schema file per the batch plan; until it lands the table
/// behaves as schemaless, which the additive writers and readers tolerate).
pub const COST_TABLE: &str = "superagent_cost";

/// The role whose model calls a cost row accounts for (plan §5.E E1: router
/// vs worker models configured separately).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CostRole {
    /// The routing/assessment model (plan §5.E E1 "router model").
    Router,
    /// The execution model (plan §5.E E1 "worker model").
    Worker,
    /// The two-layer eval's semantic assessor — today the router model's
    /// assessment call, named separately so per-role accounting stays
    /// attributable when the roles are split.
    Assessor,
}

impl CostRole {
    /// The stable storage/log name of the role.
    pub fn as_str(&self) -> &'static str {
        match self {
            CostRole::Router => "router",
            CostRole::Worker => "worker",
            CostRole::Assessor => "assessor",
        }
    }
}

impl Default for CostRole {
    fn default() -> Self {
        CostRole::Assessor
    }
}

/// One recorded model-cost row (plan §5.E E1). Every field is
/// `#[serde(default)]` so rows written before a field existed stay readable;
/// Option fields are skipped on write (an explicit JSON `null` is rejected on
/// SCHEMAFULL `option<...>` columns).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CostRecord {
    /// Deterministic record id
    /// (`ids::key(["cost", ticket_id, role, request_id])`), stamped by
    /// [`CostLedger::record`].
    #[serde(default)]
    pub id: String,
    /// The ticket the call served. Empty for calls that precede any ticket
    /// (observe-mode assessments).
    #[serde(default)]
    pub ticket_id: String,
    /// Which role's model produced the call.
    #[serde(default)]
    pub role: CostRole,
    /// The provider, when the call site knows it. Never guessed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The model identity, when the call site knows it. Never guessed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Prompt tokens reported by the model layer; zero at turn-level seams.
    #[serde(default)]
    pub input_tokens: u64,
    /// Completion tokens reported by the model layer; zero at turn-level seams.
    #[serde(default)]
    pub output_tokens: u64,
    /// Cost in micros of the platform spend unit; zero at turn-level seams.
    #[serde(default)]
    pub cost_micros: u64,
    /// The request the call belongs to: the trigger id for assessments, the
    /// assignment id for worker turns. The last part of the idempotency key.
    #[serde(default)]
    pub request_id: String,
    /// When the call happened, RFC 3339 (written by the ledger when blank).
    #[serde(default)]
    pub at: String,
}

/// Aggregated one-day totals (plan §5.E E1 "per-ticket/per-role/per-day cost").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyCostTotals {
    /// The UTC day the totals cover, `YYYY-MM-DD`.
    #[serde(default)]
    pub day: String,
    /// Rows aggregated.
    #[serde(default)]
    pub records: usize,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cost_micros: u64,
}

/// The durable cost ledger over the superagent repository (E1).
#[derive(Clone)]
pub struct CostLedger {
    repo: SuperagentRepository,
}

impl CostLedger {
    /// A ledger over the given repository (its scope qualifies every record).
    pub fn new(repo: SuperagentRepository) -> Self {
        Self { repo }
    }

    /// The deterministic record id for `(ticket, role, request)` — the C3
    /// idempotency key: a retried write of the same logical call lands on the
    /// same row.
    pub fn record_id(ticket_id: &str, role: CostRole, request_id: &str) -> String {
        let ticket_slot = if ticket_id.trim().is_empty() {
            "none"
        } else {
            ticket_id
        };
        ids::key(&["cost", ticket_slot, role.as_str(), request_id])
    }

    /// Record one model-cost row idempotently. The id and (when blank) the
    /// timestamp are stamped here; an existing row for the same
    /// `(ticket, role, request)` is never duplicated.
    pub async fn record(&self, mut record: CostRecord) -> Result<CostRecord, String> {
        record.id = Self::record_id(&record.ticket_id, record.role, &record.request_id);
        if record.at.is_empty() {
            record.at = Utc::now().to_rfc3339();
        }
        self.repo.save_cost_record(&record).await?;
        Ok(record)
    }

    /// Every cost row of one ticket, oldest first.
    pub async fn costs_for_ticket(&self, ticket_id: &str) -> SuperagentResult<Vec<CostRecord>> {
        self.repo.cost_records_for_ticket(ticket_id, 10_000).await
    }

    /// Per-day totals for a UTC `YYYY-MM-DD` day. Writers send RFC 3339
    /// strings in a uniform UTC offset (`Utc::now().to_rfc3339()`), so the
    /// string range comparison is a timestamp comparison (the documented
    /// `superagent_shadow_audit` pagination convention).
    pub async fn daily_totals(&self, day: &str) -> Result<DailyCostTotals, String> {
        let (start, end) = Self::day_bounds(day)?;
        let records = self.repo.cost_records_between(&start, &end, 10_000).await?;
        let mut totals = DailyCostTotals {
            day: day.to_string(),
            records: records.len(),
            ..DailyCostTotals::default()
        };
        for record in &records {
            totals.input_tokens += record.input_tokens;
            totals.output_tokens += record.output_tokens;
            totals.cost_micros += record.cost_micros;
        }
        Ok(totals)
    }

    /// The `[start, end)` string bounds of a `YYYY-MM-DD` UTC day.
    fn day_bounds(day: &str) -> Result<(String, String), String> {
        let date = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d")
            .map_err(|_| format!("day must be YYYY-MM-DD, got `{day}`"))?;
        let start = format!("{date}");
        let end = format!("{}", date + Duration::days(1));
        Ok((start, end))
    }

    /// The day after `day` (the exclusive upper bound of a day query).
    pub fn next_day(day: &str) -> Result<String, String> {
        Self::day_bounds(day).map(|(_, end)| end)
    }
}

// ---------------------------------------------------------------------------
// The eval-engine wiring seam (E1)
// ---------------------------------------------------------------------------

/// Persist every observed model call into the ledger. This is the observer the
/// hosts wire into the eval engine
/// (`EvalEngine::with_model_call_observer`); a persistence failure is logged
/// and never fails the assessment (the decision path outranks its accounting).
pub struct CostLedgerObserver {
    ledger: CostLedger,
}

impl CostLedgerObserver {
    /// An observer persisting through the given repository.
    pub fn new(repo: SuperagentRepository) -> Self {
        Self {
            ledger: CostLedger::new(repo),
        }
    }
}

#[async_trait::async_trait]
impl crate::engine::eval::ModelCallObserver for CostLedgerObserver {
    async fn observe_model_call(&self, call: &crate::engine::eval::ModelCallObservation) {
        let record = CostRecord {
            ticket_id: call.ticket_id.clone().unwrap_or_default(),
            role: CostRole::Assessor,
            provider: call.provider.clone(),
            model: call.model.clone(),
            input_tokens: call.input_tokens,
            output_tokens: call.output_tokens,
            cost_micros: 0,
            request_id: call.request_id.clone(),
            at: Utc::now().to_rfc3339(),
            ..CostRecord::default()
        };
        if let Err(error) = self.ledger.record(record).await {
            warn!(
                request_id = %call.request_id,
                %error,
                "assessor cost row not recorded (accounting only; the decision stands)"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::Trigger;
    use crate::domain::policy::{AcceptMode, Policy};
    use crate::engine::eval::{EvalEngine, LlmAssessor, ModelAssessorFn};
    use crate::gate::{Admission, AdmissionRow, Basis};
    use phoenix_storage_surrealdb::SurrealEngine;
    use std::collections::BTreeSet;
    use std::sync::Arc;

    async fn repo() -> SuperagentRepository {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("superagent schema");
        repo
    }

    fn sample(ticket: &str, role: CostRole, request: &str, cost_micros: u64) -> CostRecord {
        CostRecord {
            ticket_id: ticket.into(),
            role,
            request_id: request.into(),
            cost_micros,
            input_tokens: 10,
            output_tokens: 20,
            ..CostRecord::default()
        }
    }

    #[tokio::test]
    async fn record_is_idempotent_per_ticket_role_request() {
        let repo = repo().await;
        let ledger = CostLedger::new(repo);

        let first = ledger
            .record(sample("t1", CostRole::Worker, "assignment-1", 500))
            .await
            .expect("record");
        assert_eq!(
            first.id,
            CostLedger::record_id("t1", CostRole::Worker, "assignment-1")
        );
        assert!(!first.at.is_empty(), "the ledger stamps a timestamp");

        // The same logical call again: the deterministic id collides, the
        // first writer wins, and no duplicate row appears.
        ledger
            .record(sample("t1", CostRole::Worker, "assignment-1", 500))
            .await
            .expect("re-record is a no-op");
        let rows = ledger.costs_for_ticket("t1").await.expect("rows");
        assert_eq!(
            rows.len(),
            1,
            "re-recording the same call must not duplicate"
        );
        assert_eq!(rows[0].cost_micros, 500);

        // A different role or request is a different row.
        ledger
            .record(sample("t1", CostRole::Router, "assignment-1", 100))
            .await
            .expect("record router");
        ledger
            .record(sample("t1", CostRole::Worker, "assignment-2", 200))
            .await
            .expect("record second assignment");
        let rows = ledger.costs_for_ticket("t1").await.expect("rows");
        assert_eq!(rows.len(), 3, "one row per (ticket, role, request)");
        assert_eq!(rows[0].role, CostRole::Worker, "ordered oldest first");
    }

    #[tokio::test]
    async fn daily_totals_aggregate_one_utc_day() {
        let repo = repo().await;
        let ledger = CostLedger::new(repo);

        let mut today = sample("t1", CostRole::Worker, "a1", 1_000);
        today.at = "2026-03-04T10:00:00+00:00".into();
        let mut today2 = sample("t1", CostRole::Assessor, "trig", 250);
        today2.at = "2026-03-04T23:59:59+00:00".into();
        let mut yesterday = sample("t2", CostRole::Router, "a0", 9_999);
        yesterday.at = "2026-03-03T08:00:00+00:00".into();
        for record in [today, today2, yesterday] {
            ledger.record(record).await.expect("record");
        }

        let totals = ledger.daily_totals("2026-03-04").await.expect("totals");
        assert_eq!(totals.day, "2026-03-04");
        assert_eq!(totals.records, 2, "only today's rows");
        assert_eq!(totals.input_tokens, 20);
        assert_eq!(totals.output_tokens, 40);
        assert_eq!(totals.cost_micros, 1_250);

        let totals = ledger.daily_totals("2026-03-03").await.expect("totals");
        assert_eq!(totals.records, 1);
        assert_eq!(totals.cost_micros, 9_999);

        assert!(ledger.daily_totals("not-a-day").await.is_err());
    }

    #[tokio::test]
    async fn the_observer_persists_assessor_rows_through_the_eval_engine() {
        let repo = repo().await;
        let ledger = CostLedger::new(repo.clone());

        // A model-backed assessor: the engine observes one call per assessment.
        let call: ModelAssessorFn =
            Arc::new(|_prompt| Box::pin(async { Ok("ci-fix".to_string()) }));
        let engine = EvalEngine::new(Arc::new(LlmAssessor::new(call)))
            .with_model_call_observer(Arc::new(CostLedgerObserver::new(repo.clone())));

        let trigger = Trigger {
            id: crate::ids::key(&["trigger", "github", "evt:cost"]),
            thread_id: "thread-1".into(),
            external_event_id: "evt:cost".into(),
            sender_id: "bob".into(),
            sender_name: "bob".into(),
            is_bot: false,
            addresses_agent: true,
            payload: serde_json::json!({ "comment": "please fix this" }),
            payload_hash: "hash".into(),
            received_at: Utc::now(),
        };
        let mut policy = Policy::default();
        policy.accept_mode = AcceptMode::Auto;
        policy.allowed_members.insert(
            "github".into(),
            ["bob".to_string()]
                .iter()
                .cloned()
                .collect::<BTreeSet<String>>(),
        );
        let admission = Admission::Inferred {
            basis: Basis::Admission {
                row: AdmissionRow::UnlistedAddressed,
            },
            rules: Vec::new(),
        };

        let outcome = engine
            .evaluate_admitted_trigger(
                &trigger,
                "github",
                &policy,
                &admission,
                &crate::mandate::Capabilities::default(),
            )
            .await
            .expect("evaluates");
        assert!(matches!(
            outcome,
            crate::engine::eval::EvalOutcome::Accept(_)
        ));

        // One turn-level cost row for the assessor call (usage seam: tokens
        // are zero until the model layer reports them).
        let rows = ledger.costs_for_ticket("").await.expect("rows");
        assert_eq!(rows.len(), 1, "one row for the assessment call");
        assert_eq!(rows[0].role, CostRole::Assessor);
        assert_eq!(rows[0].request_id, trigger.id);
        assert_eq!(rows[0].input_tokens, 0, "turn-level seam: no usage yet");
        assert_eq!(rows[0].output_tokens, 0);

        // Re-evaluating the SAME trigger is the same logical call: the
        // deterministic id dedupes instead of double-counting.
        let _ = engine
            .evaluate_admitted_trigger(
                &trigger,
                "github",
                &policy,
                &admission,
                &crate::mandate::Capabilities::default(),
            )
            .await
            .expect("re-evaluates");
        let rows = ledger.costs_for_ticket("").await.expect("rows");
        assert_eq!(rows.len(), 1, "idempotent per (ticket, role, request)");
    }
}
