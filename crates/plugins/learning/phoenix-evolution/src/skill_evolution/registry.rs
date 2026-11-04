use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::skill_evolution::MetricScore;

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("SQLite error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("candidate `{0}` was not found")]
    CandidateNotFound(String),
    #[error("database error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("candidate has not been approved")]
    NotApproved,
    #[error("maximum number of concurrent evolution jobs ({0}) is already running")]
    ConcurrencyLimit(usize),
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

#[derive(Clone)]
pub struct EvolutionRegistry {
    path: Arc<PathBuf>,
    gate: Arc<Mutex<()>>,
}

impl EvolutionRegistry {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RegistryError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "busy_timeout", "5000")?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS evolution_runs (
            id TEXT PRIMARY KEY, target TEXT NOT NULL, status TEXT NOT NULL,
            created_at TEXT NOT NULL, report_json TEXT
        );
        CREATE TABLE IF NOT EXISTS evolution_candidates (
            id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES evolution_runs(id),
            target TEXT NOT NULL, content TEXT NOT NULL, sha256 TEXT NOT NULL,
            score_json TEXT NOT NULL, feedback TEXT NOT NULL,
            approved INTEGER NOT NULL DEFAULT 0, promoted INTEGER NOT NULL DEFAULT 0,
            baseline_sha256 TEXT NOT NULL DEFAULT '', previous_content TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS evolution_candidates_target ON evolution_candidates(target, created_at);
        CREATE TRIGGER IF NOT EXISTS evolution_candidate_immutable_fields
        BEFORE UPDATE OF run_id, target, content, sha256, score_json, feedback, baseline_sha256, created_at
        ON evolution_candidates BEGIN SELECT RAISE(ABORT, 'evolution candidate provenance is immutable'); END;
        CREATE TRIGGER IF NOT EXISTS evolution_candidate_no_delete
        BEFORE DELETE ON evolution_candidates BEGIN SELECT RAISE(ABORT, 'evolution candidate records are immutable'); END;")?;
        let has_baseline: bool = conn
            .prepare("PRAGMA table_info(evolution_candidates)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(Result::ok)
            .any(|name| name == "baseline_sha256");
        if !has_baseline {
            conn.execute("ALTER TABLE evolution_candidates ADD COLUMN baseline_sha256 TEXT NOT NULL DEFAULT ''", [])?;
        }
        let has_previous: bool = conn
            .prepare("PRAGMA table_info(evolution_candidates)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(Result::ok)
            .any(|name| name == "previous_content");
        if !has_previous {
            conn.execute(
                "ALTER TABLE evolution_candidates ADD COLUMN previous_content TEXT",
                [],
            )?;
        }
        let stale_before = (Utc::now() - chrono::Duration::days(1)).to_rfc3339();
        conn.execute("UPDATE evolution_runs SET status='interrupted' WHERE status='running' AND created_at < ?1", [stale_before])?;
        Ok(Self {
            path: Arc::new(path),
            gate: Arc::new(Mutex::new(())),
        })
    }

    fn connection(&self) -> Result<Connection, RegistryError> {
        let conn = Connection::open(self.path.as_path())?;
        conn.pragma_update(None, "busy_timeout", "5000")?;
        Ok(conn)
    }

    pub async fn create_run(
        &self,
        target: &str,
        max_concurrent_jobs: usize,
    ) -> Result<String, RegistryError> {
        let _guard = self.gate.lock().await;
        let id = Uuid::now_v7().to_string();
        let mut conn = self.connection()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let active: usize = tx.query_row(
            "SELECT COUNT(*) FROM evolution_runs WHERE status='running'",
            [],
            |row| row.get(0),
        )?;
        if active >= max_concurrent_jobs.max(1) {
            return Err(RegistryError::ConcurrencyLimit(max_concurrent_jobs.max(1)));
        }
        tx.execute(
            "INSERT INTO evolution_runs(id,target,status,created_at) VALUES (?1,?2,'running',?3)",
            params![id, target, Utc::now().to_rfc3339()],
        )?;
        tx.commit()?;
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
        let conn = self.connection()?;
        conn.execute(
            "UPDATE evolution_runs SET status=?2, report_json=?3 WHERE id=?1",
            params![id, status, json],
        )?;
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
        let conn = self.connection()?;
        conn.execute("INSERT INTO evolution_candidates(id,run_id,target,content,sha256,score_json,feedback,baseline_sha256,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![id,run_id,target,content,digest,serde_json::to_string(score)?,feedback,baseline_sha256,Utc::now().to_rfc3339()])?;
        Ok(id)
    }

    pub async fn candidate(&self, id: &str) -> Result<CandidateRecord, RegistryError> {
        let _guard = self.gate.lock().await;
        let conn = self.connection()?;
        conn.query_row("SELECT id,run_id,target,content,sha256,baseline_sha256,score_json,feedback,approved,promoted,created_at FROM evolution_candidates WHERE id=?1", [id], row_candidate)
            .optional()?.ok_or_else(|| RegistryError::CandidateNotFound(id.to_owned()))
    }

    pub async fn best_candidate(
        &self,
        run_id: &str,
    ) -> Result<Option<CandidateRecord>, RegistryError> {
        let _guard = self.gate.lock().await;
        let conn = self.connection()?;
        let mut stmt = conn.prepare("SELECT id,run_id,target,content,sha256,baseline_sha256,score_json,feedback,approved,promoted,created_at FROM evolution_candidates WHERE run_id=?1 ORDER BY json_extract(score_json,'$.quality') DESC, json_extract(score_json,'$.tokens') ASC")?;
        let mut rows = stmt.query([run_id])?;
        rows.next()?
            .map(|row| row_candidate(row))
            .transpose()
            .map_err(Into::into)
    }

    pub async fn approve(&self, id: &str) -> Result<(), RegistryError> {
        let _guard = self.gate.lock().await;
        let conn = self.connection()?;
        let changed = conn.execute(
            "UPDATE evolution_candidates SET approved=1 WHERE id=?1",
            [id],
        )?;
        if changed == 0 {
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
        let conn = self.connection()?;
        let approved: Option<bool> = conn
            .query_row(
                "SELECT approved FROM evolution_candidates WHERE id=?1",
                [id],
                |r| r.get::<_, i64>(0).map(|n| n != 0),
            )
            .optional()?;
        match approved {
            None => return Err(RegistryError::CandidateNotFound(id.into())),
            Some(false) => return Err(RegistryError::NotApproved),
            Some(true) => {}
        }
        conn.execute(
            "UPDATE evolution_candidates SET promoted=1, previous_content=?2 WHERE id=?1",
            params![id, previous_content],
        )?;
        Ok(())
    }

    pub async fn rollback_content(&self, id: &str) -> Result<String, RegistryError> {
        let _guard = self.gate.lock().await;
        let conn = self.connection()?;
        conn.query_row(
            "SELECT previous_content FROM evolution_candidates WHERE id=?1 AND promoted=1",
            [id],
            |r| r.get::<_, Option<String>>(0),
        )?
        .ok_or_else(|| RegistryError::CandidateNotFound(id.into()))
    }

    pub async fn latest_promoted_before(
        &self,
        target: &str,
        id: &str,
    ) -> Result<Option<CandidateRecord>, RegistryError> {
        let _guard = self.gate.lock().await;
        let conn = self.connection()?;
        let mut stmt = conn.prepare("SELECT id,run_id,target,content,sha256,baseline_sha256,score_json,feedback,approved,promoted,created_at FROM evolution_candidates WHERE target=?1 AND promoted=1 AND id<>?2 ORDER BY created_at DESC LIMIT 1")?;
        let mut rows = stmt.query(params![target, id])?;
        rows.next()?
            .map(|r| row_candidate(r))
            .transpose()
            .map_err(Into::into)
    }

    pub async fn run(&self, id: &str) -> Result<RunRecord, RegistryError> {
        let _guard = self.gate.lock().await;
        let conn = self.connection()?;
        conn.query_row(
            "SELECT id,target,status,created_at,report_json FROM evolution_runs WHERE id=?1",
            [id],
            |r| {
                let ts: String = r.get(3)?;
                Ok(RunRecord {
                    id: r.get(0)?,
                    target: r.get(1)?,
                    status: r.get(2)?,
                    created_at: DateTime::parse_from_rfc3339(&ts)
                        .map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                3,
                                rusqlite::types::Type::Text,
                                Box::new(e),
                            )
                        })?
                        .with_timezone(&Utc),
                    report_json: r.get(4)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| RegistryError::CandidateNotFound(id.to_owned()))
    }
}

fn row_candidate(row: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateRecord> {
    let score_json: String = row.get(6)?;
    let created: String = row.get(10)?;
    let score = serde_json::from_str(&score_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let created_at = DateTime::parse_from_rfc3339(&created)
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(e))
        })?
        .with_timezone(&Utc);
    Ok(CandidateRecord {
        id: row.get(0)?,
        run_id: row.get(1)?,
        target: row.get(2)?,
        content: row.get(3)?,
        sha256: row.get(4)?,
        baseline_sha256: row.get(5)?,
        score,
        feedback: row.get(7)?,
        approved: row.get::<_, i64>(8)? != 0,
        promoted: row.get::<_, i64>(9)? != 0,
        created_at,
    })
}

fn hex_digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}
