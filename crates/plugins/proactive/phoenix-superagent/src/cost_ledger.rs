use chrono::{Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::ids;
use crate::storage::repository::SuperagentResult;
use crate::storage::SuperagentRepository;

pub const COST_TABLE: &str = "superagent_cost";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CostRole {
    Router,
    Worker,
    Assessor,
}

impl CostRole {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CostRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub ticket_id: String,
    #[serde(default)]
    pub role: CostRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    /// AL-06: `None` means no price was reported — never a measured zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micros: Option<u64>,
    #[serde(default)]
    pub cost_unknown: bool,
    #[serde(default)]
    pub request_id: String,
    #[serde(default)]
    pub at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyCostTotals {
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub records: usize,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    /// Sum over priced rows only; `None` when nothing was priced (AL-06).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micros: Option<u64>,
    #[serde(default)]
    pub cost_unknown: bool,
}

#[derive(Clone)]
pub struct CostLedger {
    repo: SuperagentRepository,
}

impl CostLedger {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self { repo }
    }

    pub fn record_id(ticket_id: &str, role: CostRole, request_id: &str) -> String {
        let ticket_slot = if ticket_id.trim().is_empty() {
            "none"
        } else {
            ticket_id
        };
        ids::key(&["cost", ticket_slot, role.as_str(), request_id])
    }

    pub async fn record(&self, mut record: CostRecord) -> Result<CostRecord, String> {
        record.id = Self::record_id(&record.ticket_id, record.role, &record.request_id);
        if record.at.is_empty() {
            record.at = Utc::now().to_rfc3339();
        }
        self.repo.save_cost_record(&record).await?;
        Ok(record)
    }

    pub async fn costs_for_ticket(&self, ticket_id: &str) -> SuperagentResult<Vec<CostRecord>> {
        self.repo.cost_records_for_ticket(ticket_id, 10_000).await
    }

    pub async fn daily_totals(&self, day: &str) -> Result<DailyCostTotals, String> {
        let (start, end) = Self::day_bounds(day)?;
        let records = self.repo.cost_records_between(&start, &end, 10_000).await?;
        let mut totals = DailyCostTotals {
            day: day.to_string(),
            records: records.len(),
            ..DailyCostTotals::default()
        };
        let mut known_cost = 0u64;
        let mut any_known = false;
        for record in &records {
            totals.input_tokens += record.input_tokens;
            totals.output_tokens += record.output_tokens;
            match record.cost_micros {
                Some(cost) => {
                    known_cost += cost;
                    any_known = true;
                }
                None => totals.cost_unknown = true,
            }
            totals.cost_unknown |= record.cost_unknown;
        }
        // AL-06: only priced rows contribute; an entirely unpriced day has no
        // cost at all (JSON null), not a measured zero.
        totals.cost_micros = any_known.then_some(known_cost);
        Ok(totals)
    }

    fn day_bounds(day: &str) -> Result<(String, String), String> {
        let date = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d")
            .map_err(|_| format!("day must be YYYY-MM-DD, got `{day}`"))?;
        let start = format!("{date}");
        let end = format!("{}", date + Duration::days(1));
        Ok((start, end))
    }

    pub fn next_day(day: &str) -> Result<String, String> {
        Self::day_bounds(day).map(|(_, end)| end)
    }
}

pub struct CostLedgerObserver {
    ledger: CostLedger,
}

impl CostLedgerObserver {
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
            // The turn-level observation carries no price (AL-06): persist an
            // unknown cost, never a fabricated measured zero.
            cost_micros: None,
            cost_unknown: true,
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
            cost_micros: Some(cost_micros),
            cost_unknown: false,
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
        assert_eq!(rows[0].cost_micros, Some(500));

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
        assert_eq!(totals.cost_micros, Some(1_250));
        assert!(!totals.cost_unknown);

        let totals = ledger.daily_totals("2026-03-03").await.expect("totals");
        assert_eq!(totals.records, 1);
        assert_eq!(totals.cost_micros, Some(9_999));

        assert!(ledger.daily_totals("not-a-day").await.is_err());
    }

    #[tokio::test]
    async fn an_unpriced_day_has_null_cost_not_a_measured_zero() {
        let repo = repo().await;
        let ledger = CostLedger::new(repo);

        let mut unpriced = sample("t1", CostRole::Worker, "a1", 0);
        unpriced.cost_micros = None;
        unpriced.cost_unknown = true;
        unpriced.at = "2026-03-05T09:00:00+00:00".into();
        ledger.record(unpriced).await.expect("record");

        let totals = ledger.daily_totals("2026-03-05").await.expect("totals");
        assert_eq!(totals.records, 1);
        assert!(totals.cost_micros.is_none());
        assert!(totals.cost_unknown);
        let json = serde_json::to_value(&totals).expect("serialise");
        assert!(json.get("cost_micros").is_none(), "unknown cost stays null");
        assert_eq!(json["cost_unknown"], true);
    }

    #[tokio::test]
    async fn the_observer_persists_assessor_rows_through_the_eval_engine() {
        let repo = repo().await;
        let ledger = CostLedger::new(repo.clone());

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

        let rows = ledger.costs_for_ticket("").await.expect("rows");
        assert_eq!(rows.len(), 1, "one row for the assessment call");
        assert_eq!(rows[0].role, CostRole::Assessor);
        assert_eq!(rows[0].request_id, trigger.id);
        assert_eq!(rows[0].input_tokens, 0, "turn-level seam: no usage yet");
        assert_eq!(rows[0].output_tokens, 0);
        assert_eq!(rows[0].cost_micros, None, "no price was observed (AL-06)");
        assert!(rows[0].cost_unknown, "never fabricate a measured zero");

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
