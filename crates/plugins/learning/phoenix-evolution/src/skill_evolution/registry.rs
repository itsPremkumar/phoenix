use std::{path::Path, sync::Arc};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;

use phoenix_storage_surrealdb::engine::{value, SurrealEngine};
use phoenix_storage_surrealdb::{SurrealConfig, SurrealEndpoint, SurrealRepositories};
use surrealdb::types::SurrealValue;

use crate::skill_evolution::{MetricScore, SkillConstraints};

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("database error: {0}")]
    Store(String),
    #[error("candidate `{0}` was not found")]
    CandidateNotFound(String),
    #[error("run `{0}` was not found")]
    RunNotFound(String),
    #[error("database error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("candidate has not been approved")]
    NotApproved,
    #[error("maximum number of concurrent evolution jobs ({0}) is already running")]
    ConcurrencyLimit(usize),
    #[error(
        "run `{0}` has no acceptance report; refusing to use a candidate without its run's evidence"
    )]
    MissingRunReport(String),
    #[error("run `{0}` report is invalid: {1}")]
    InvalidRunReport(String, String),
    #[error("candidate `{0}` was not accepted by its run report")]
    CandidateNotAccepted(String),
    #[error("candidate `{0}` content no longer matches its stored digest")]
    CandidateChanged(String),
    #[error("candidate `{0}` has a non-finite quality score")]
    InvalidCandidateScore(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub target: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub report_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateRecord {
    pub id: String,
    pub run_id: String,
    pub target: String,
    pub content: String,
    pub sha256: String,
    pub baseline_sha256: String,
    pub score: MetricScore,
    pub feedback: String,
    pub approved: bool,
    pub promoted: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize, SurrealValue)]
struct RunRow {
    record_id: String,
    target: String,
    status: String,
    created_at: String,
    report_json: Option<String>,
}

#[derive(Deserialize, SurrealValue)]
struct CandidateRow {
    record_id: String,
    run_id: String,
    target: String,
    content: String,
    sha256: String,
    baseline_sha256: String,
    score_json: String,
    feedback: String,
    approved: bool,
    promoted: bool,
    created_at: String,
}

impl RunRow {
    fn into_record(self) -> Result<RunRecord, RegistryError> {
        Ok(RunRecord {
            id: self.record_id,
            target: self.target,
            status: self.status,
            created_at: parse_stamp(&self.created_at)?,
            report_json: self.report_json,
        })
    }
}

impl CandidateRow {
    fn into_record(self) -> Result<CandidateRecord, RegistryError> {
        Ok(CandidateRecord {
            id: self.record_id,
            run_id: self.run_id,
            target: self.target,
            content: self.content,
            sha256: self.sha256,
            baseline_sha256: self.baseline_sha256,
            score: serde_json::from_str(&self.score_json)?,
            feedback: self.feedback,
            approved: self.approved,
            promoted: self.promoted,
            created_at: parse_stamp(&self.created_at)?,
        })
    }
}

fn parse_stamp(stamp: &str) -> Result<DateTime<Utc>, RegistryError> {
    DateTime::parse_from_rfc3339(stamp)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| RegistryError::Store(e.to_string()))
}

/// The evidence a candidate's run must provide before the candidate may be
/// approved or promoted: an acceptance report that names the candidate, and
/// the constraints the run evaluated it under.
///
/// The run record has no separate constraints column; the report written by the
/// evolution pipeline is the run's stored record of the limits it enforced
/// (`max_skill_bytes`, `max_growth_ratio`). A report that does not carry them is
/// refused instead of falling back to the defaults.
#[derive(Debug, Clone)]
pub(crate) struct PromotionEvidence {
    pub(crate) constraints: SkillConstraints,
}

impl PromotionEvidence {
    /// Checks the candidate and its run and returns the constraints the run
    /// evaluated under. Every refusal is typed; nothing is skipped.
    pub(crate) fn checked(
        candidate: &CandidateRecord,
        run: &RunRecord,
    ) -> Result<Self, RegistryError> {
        if hex_digest(&candidate.content) != candidate.sha256 {
            return Err(RegistryError::CandidateChanged(candidate.id.clone()));
        }
        if !candidate.score.quality.is_finite() {
            return Err(RegistryError::InvalidCandidateScore(candidate.id.clone()));
        }
        let report_json = run
            .report_json
            .as_deref()
            .ok_or_else(|| RegistryError::MissingRunReport(run.id.clone()))?;
        let report: serde_json::Value = serde_json::from_str(report_json)
            .map_err(|error| RegistryError::InvalidRunReport(run.id.clone(), error.to_string()))?;
        if report.get("accepted").and_then(serde_json::Value::as_bool) != Some(true)
            || report
                .get("best_candidate_id")
                .and_then(serde_json::Value::as_str)
                != Some(candidate.id.as_str())
        {
            return Err(RegistryError::CandidateNotAccepted(candidate.id.clone()));
        }
        let constraints = constraints_from_report(&report)
            .map_err(|reason| RegistryError::InvalidRunReport(run.id.clone(), reason))?;
        Ok(Self { constraints })
    }
}

fn constraints_from_report(report: &serde_json::Value) -> Result<SkillConstraints, String> {
    let max_bytes = report
        .get("max_skill_bytes")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| "missing or zero max_skill_bytes".to_owned())?;
    let max_growth_ratio = report
        .get("max_growth_ratio")
        .and_then(serde_json::Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or_else(|| "missing or invalid max_growth_ratio".to_owned())?;
    Ok(SkillConstraints {
        max_bytes,
        max_growth_ratio,
    })
}

#[derive(Clone)]
pub struct EvolutionRegistry {
    engine: Arc<SurrealEngine>,
    gate: Arc<Mutex<()>>,
}

impl EvolutionRegistry {
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, RegistryError> {
        let path = path.as_ref();
        let repos = if path.as_os_str().is_empty() || path == Path::new(":memory:") {
            SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await
                .map_err(|e| RegistryError::Store(e.to_string()))?
        } else {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            let cfg = SurrealConfig {
                endpoint: SurrealEndpoint::Local {
                    path: path.to_path_buf(),
                },
                namespace: "phoenix".into(),
                database: "phoenix".into(),
                username: None,
                password: None,
                tuning: Default::default(),
            };
            SurrealRepositories::open(&cfg, phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await
                .map_err(|e| RegistryError::Store(e.to_string()))?
        };
        let engine = Arc::new(repos.engine);

        // `record_id` is the only identity every read matches on. Rows written
        // before that field existed are intentionally unreadable rather than
        // guessed at from the SurrealDB record id: no backfill is performed
        // here, and a future migration must add `record_id` in one pass before
        // any legacy row can be read again.
        engine
            .query_with::<serde_json::Value>(
                "DEFINE TABLE IF NOT EXISTS evolution_runs SCHEMAFULL;
                 DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_runs TYPE string;
                 DEFINE FIELD IF NOT EXISTS target ON TABLE evolution_runs TYPE string;
                 DEFINE FIELD IF NOT EXISTS status ON TABLE evolution_runs TYPE string;
                 DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_runs TYPE string;
                 DEFINE FIELD IF NOT EXISTS report_json ON TABLE evolution_runs TYPE option<string>;
                 DEFINE INDEX IF NOT EXISTS evolution_runs_target ON TABLE evolution_runs FIELDS target, created_at;
                 DEFINE TABLE IF NOT EXISTS evolution_candidates SCHEMAFULL;
                 DEFINE FIELD IF NOT EXISTS record_id ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS run_id ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS target ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS content ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS sha256 ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS baseline_sha256 ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS score_json ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS feedback ON TABLE evolution_candidates TYPE string;
                 DEFINE FIELD IF NOT EXISTS approved ON TABLE evolution_candidates TYPE bool DEFAULT false;
                 DEFINE FIELD IF NOT EXISTS promoted ON TABLE evolution_candidates TYPE bool DEFAULT false;
                 DEFINE FIELD IF NOT EXISTS previous_content ON TABLE evolution_candidates TYPE option<string>;
                 DEFINE FIELD IF NOT EXISTS created_at ON TABLE evolution_candidates TYPE string;
                 DEFINE INDEX IF NOT EXISTS evolution_candidates_target ON TABLE evolution_candidates FIELDS target, created_at;",
                vec![],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;

        let stale_before = (Utc::now() - chrono::Duration::days(1)).to_rfc3339();
        engine
            .query_with::<serde_json::Value>(
                "UPDATE evolution_runs SET status = 'interrupted' WHERE status = 'running' AND created_at < $stale_before;",
                vec![("stale_before", value(stale_before))],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;

        Ok(Self {
            engine,
            gate: Arc::new(Mutex::new(())),
        })
    }

    pub async fn create_run(
        &self,
        target: &str,
        max_concurrent_jobs: usize,
    ) -> Result<String, RegistryError> {
        let _guard = self.gate.lock().await;
        let active: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT count() AS total FROM evolution_runs WHERE status = 'running';",
                vec![],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        let active_count = active
            .first()
            .and_then(|row| row.get("total"))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0) as usize;
        if active_count >= max_concurrent_jobs.max(1) {
            return Err(RegistryError::ConcurrencyLimit(max_concurrent_jobs.max(1)));
        }
        let id = Uuid::now_v7().to_string();
        let now = Utc::now().to_rfc3339();
        self.engine
            .query_with::<serde_json::Value>(
                "CREATE ONLY evolution_runs CONTENT { record_id: $id, target: $target, status: 'running', created_at: $now };",
                vec![
                    ("id", value(id.clone())),
                    ("target", value(target)),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        Ok(id)
    }

    pub async fn finish_run(
        &self,
        id: &str,
        status: &str,
        report: &impl Serialize,
    ) -> Result<(), RegistryError> {
        let _guard = self.gate.lock().await;
        let json = serde_json::to_string(report)?;
        self.engine
            .query_with::<serde_json::Value>(
                "UPDATE evolution_runs SET status = $status, report_json = $report WHERE record_id = $id;",
                vec![
                    ("id", value(id)),
                    ("status", value(status)),
                    ("report", value(json)),
                ],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        Ok(())
    }

    pub async fn insert_candidate(
        &self,
        run_id: &str,
        target: &str,
        content: &str,
        baseline_sha256: &str,
        score: &MetricScore,
        feedback: &str,
    ) -> Result<String, RegistryError> {
        let _guard = self.gate.lock().await;
        let id = Uuid::now_v7().to_string();
        let digest = hex_digest(content);
        let now = Utc::now().to_rfc3339();
        self.engine
            .query_with::<serde_json::Value>(
                "CREATE ONLY evolution_candidates CONTENT {
                    record_id: $id,
                    run_id: $run_id,
                    target: $target,
                    content: $content,
                    sha256: $sha256,
                    baseline_sha256: $baseline,
                    score_json: $score_json,
                    feedback: $feedback,
                    approved: false,
                    promoted: false,
                    previous_content: NONE,
                    created_at: $now
                 };",
                vec![
                    ("id", value(id.clone())),
                    ("run_id", value(run_id)),
                    ("target", value(target)),
                    ("content", value(content)),
                    ("sha256", value(digest)),
                    ("baseline", value(baseline_sha256)),
                    ("score_json", value(serde_json::to_string(score)?)),
                    ("feedback", value(feedback)),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        Ok(id)
    }

    pub async fn candidate(&self, id: &str) -> Result<CandidateRecord, RegistryError> {
        let _guard = self.gate.lock().await;
        self.candidate_row(id)
            .await?
            .ok_or_else(|| RegistryError::CandidateNotFound(id.to_owned()))
    }

    pub async fn best_candidate(
        &self,
        run_id: &str,
    ) -> Result<Option<CandidateRecord>, RegistryError> {
        let _guard = self.gate.lock().await;
        let rows: Vec<CandidateRow> = self
            .engine
            .query_with(
                "SELECT * FROM evolution_candidates WHERE run_id = $run_id;",
                vec![("run_id", value(run_id))],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        let mut records: Vec<CandidateRecord> = rows
            .into_iter()
            .map(CandidateRow::into_record)
            .collect::<Result<_, _>>()?;
        records.sort_by(|left, right| {
            right
                .score
                .quality
                .partial_cmp(&left.score.quality)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.score.tokens.cmp(&right.score.tokens))
        });
        Ok(records.into_iter().next())
    }

    /// Approves a candidate only after its own run's evidence has been
    /// checked: stored digest, finite quality, acceptance report and the
    /// constraints the run evaluated under (see [`PromotionEvidence`]).
    pub async fn approve(&self, id: &str) -> Result<(), RegistryError> {
        let _guard = self.gate.lock().await;
        let candidate = self
            .candidate_row(id)
            .await?
            .ok_or_else(|| RegistryError::CandidateNotFound(id.to_owned()))?;
        let run = self.run_row(&candidate.run_id).await?;
        PromotionEvidence::checked(&candidate, &run)?;
        let changed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE evolution_candidates SET approved = true WHERE record_id = $id RETURN BEFORE;",
                vec![("id", value(id))],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        if changed.is_empty() {
            return Err(RegistryError::CandidateNotFound(id.into()));
        }
        Ok(())
    }

    pub async fn mark_promoted(
        &self,
        id: &str,
        previous_content: &str,
    ) -> Result<(), RegistryError> {
        let _guard = self.gate.lock().await;
        let approved: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT approved FROM evolution_candidates WHERE record_id = $id LIMIT 1;",
                vec![("id", value(id))],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        match approved.first().and_then(|row| row.get("approved")) {
            None => return Err(RegistryError::CandidateNotFound(id.into())),
            Some(serde_json::Value::Bool(true)) => {}
            Some(_) => return Err(RegistryError::NotApproved),
        }
        self.engine
            .query_with::<serde_json::Value>(
                "UPDATE evolution_candidates SET promoted = true, previous_content = $previous_content WHERE record_id = $id;",
                vec![
                    ("id", value(id)),
                    ("previous_content", value(previous_content)),
                ],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        Ok(())
    }

    pub async fn rollback_content(&self, id: &str) -> Result<String, RegistryError> {
        let _guard = self.gate.lock().await;
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT previous_content FROM evolution_candidates WHERE record_id = $id AND promoted = true LIMIT 1;",
                vec![("id", value(id))],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        rows.first()
            .and_then(|row| row.get("previous_content"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| RegistryError::CandidateNotFound(id.into()))
    }

    pub async fn latest_promoted_before(
        &self,
        target: &str,
        id: &str,
    ) -> Result<Option<CandidateRecord>, RegistryError> {
        let _guard = self.gate.lock().await;
        let rows: Vec<CandidateRow> = self
            .engine
            .query_with(
                "SELECT * FROM evolution_candidates WHERE target = $target AND promoted = true AND record_id != $id ORDER BY created_at DESC LIMIT 1;",
                vec![
                    ("target", value(target)),
                    ("id", value(id)),
                ],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        rows.into_iter()
            .next()
            .map(CandidateRow::into_record)
            .transpose()
    }

    pub async fn run(&self, id: &str) -> Result<RunRecord, RegistryError> {
        let _guard = self.gate.lock().await;
        self.run_row(id).await
    }

    /// Reads one run without taking the gate; callers either hold it or are
    /// outside any registry state change.
    async fn run_row(&self, id: &str) -> Result<RunRecord, RegistryError> {
        let rows: Vec<RunRow> = self
            .engine
            .query_with(
                "SELECT * FROM evolution_runs WHERE record_id = $id LIMIT 1;",
                vec![("id", value(id))],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        match rows.into_iter().next() {
            Some(row) => row.into_record(),
            None => Err(RegistryError::RunNotFound(id.to_owned())),
        }
    }

    async fn candidate_row(&self, id: &str) -> Result<Option<CandidateRecord>, RegistryError> {
        let rows: Vec<CandidateRow> = self
            .engine
            .query_with(
                "SELECT * FROM evolution_candidates WHERE record_id = $id LIMIT 1;",
                vec![("id", value(id))],
            )
            .await
            .map_err(|e| RegistryError::Store(e.to_string()))?;
        rows.into_iter()
            .next()
            .map(CandidateRow::into_record)
            .transpose()
    }
}

fn hex_digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTENT: &str =
        "---\nname: demo\ndescription: a demo skill\n---\n\n# Demo\nFollow the requested procedure.\n";

    async fn registry() -> EvolutionRegistry {
        EvolutionRegistry::open(":memory:").await.unwrap()
    }

    async fn candidate(registry: &EvolutionRegistry, run: &str) -> String {
        registry
            .insert_candidate(
                run,
                "demo",
                CONTENT,
                &hex_digest(CONTENT),
                &MetricScore::default(),
                "",
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn approving_a_candidate_without_a_run_report_is_refused() {
        let registry = registry().await;
        let run = registry.create_run("demo", 1).await.unwrap();
        let candidate = candidate(&registry, &run).await;

        let error = registry.approve(&candidate).await.unwrap_err();

        assert!(
            matches!(&error, RegistryError::MissingRunReport(id) if id == &run),
            "{error}"
        );
        assert!(!registry.candidate(&candidate).await.unwrap().approved);
    }

    #[tokio::test]
    async fn approving_a_candidate_without_stored_constraints_is_refused() {
        let registry = registry().await;
        let run = registry.create_run("demo", 1).await.unwrap();
        let candidate = candidate(&registry, &run).await;
        registry
            .finish_run(
                &run,
                "candidate_ready",
                &serde_json::json!({"accepted": true, "best_candidate_id": candidate}),
            )
            .await
            .unwrap();

        let error = registry.approve(&candidate).await.unwrap_err();

        assert!(
            matches!(&error, RegistryError::InvalidRunReport(id, _) if id == &run),
            "{error}"
        );
        assert!(!registry.candidate(&candidate).await.unwrap().approved);
    }
}
