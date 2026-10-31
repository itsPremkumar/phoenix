//! Owner-fenced external-effect journal. Unknown effects are never replayed here.

use std::sync::Arc;

use crate::effects::{payload_digest, EffectSummary, EffectVerdict, EffectsRepository, SideEffect};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::{optional, value};
use crate::{SurrealEngine, SurrealError};

#[derive(Clone, SurrealValue)]
struct Effect {
    record_id: String,
    owner_id: String,
    run_id: Option<String>,
    thread_id: Option<String>,
    call_id: Option<String>,
    tool: String,
    level: String,
    status: String,
    verdict: Option<String>,
    verdict_note: Option<String>,
    payload_digest: String,
    created_at: String,
    accounted_at: Option<String>,
    reconciled_at: Option<String>,
}

impl Effect {
    fn row(self) -> SideEffect {
        SideEffect {
            id: self.record_id,
            run_id: self.run_id,
            thread_id: self.thread_id,
            call_id: self.call_id,
            tool: self.tool,
            level: self.level,
            status: self.status,
            verdict: self.verdict,
            verdict_note: self.verdict_note,
            payload_digest: self.payload_digest,
            created_at: self.created_at,
            accounted_at: self.accounted_at,
            reconciled_at: self.reconciled_at,
        }
    }
}

#[derive(SurrealValue)]
struct Count {
    total: i64,
}
#[derive(SurrealValue)]
struct Group {
    label: String,
    total: i64,
}
#[derive(SurrealValue)]
struct Oldest {
    created_at: String,
}

fn query_error(error: impl std::fmt::Display) -> SurrealError {
    SurrealError::Query(error.to_string())
}

#[derive(Clone)]
pub struct SurrealEffectsRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealEffectsRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }
}

#[async_trait]
impl EffectsRepository for SurrealEffectsRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn EffectsRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn begin(
        &self,
        run_id: Option<RunId>,
        thread_id: Option<ThreadId>,
        call_id: Option<&str>,
        tool: &str,
        level: &str,
        arguments: &str,
    ) -> Result<SideEffect> {
        if tool.trim().is_empty()
            || tool.len() > 128
            || level.trim().is_empty()
            || level.len() > 32
            || call_id.is_some_and(|id| id.len() > 256)
            || arguments.len() > 2 * 1024 * 1024
        {
            return Err(PhoenixError::Invalid(
                "side effect exceeds its tool, level, call, or payload limits".into(),
            ));
        }
        let effect = Effect {
            record_id: phoenix_core::EventId::new().to_string(),
            owner_id: self.owner_id.clone(),
            run_id: run_id.map(|id| id.to_string()),
            thread_id: thread_id.map(|id| id.to_string()),
            call_id: call_id.map(str::to_owned),
            tool: tool.into(),
            level: level.into(),
            status: "pending".into(),
            verdict: None,
            verdict_note: None,
            payload_digest: payload_digest(tool, arguments),
            created_at: chrono::Utc::now().to_rfc3339(),
            accounted_at: None,
            reconciled_at: None,
        };
        let saved = effect.clone();
        self.engine
            .transaction(move |tx| {
                Box::pin(async move {
                    crate::repositories::references::verify_run_thread(
                        tx,
                        &saved.owner_id,
                        saved.run_id.as_deref(),
                        saved.thread_id.as_deref(),
                    )
                    .await?;
                    tx.query("CREATE $id CONTENT $effect;")
                        .bind((
                            "id",
                            value(RecordId::new("side_effect", saved.record_id.as_str())),
                        ))
                        .bind(("effect", value(saved)))
                        .await
                        .map_err(query_error)?
                        .check()
                        .map_err(query_error)?;
                    Ok(())
                })
            })
            .await?;
        Ok(effect.row())
    }

    async fn account(&self, id: &str) -> Result<bool> {
        let rows: Vec<Effect> = self.engine.query_with(
            "UPDATE side_effect SET status = 'accounted', accounted_at = $now WHERE record_id = $id AND owner_id = $owner AND status = 'pending' RETURN AFTER;",
            vec![("id", value(id)), ("owner", value(self.owner_id.clone())), ("now", value(chrono::Utc::now().to_rfc3339()))]).await?;
        Ok(!rows.is_empty())
    }

    async fn mark_run_unknown(&self, run_id: RunId) -> Result<i64> {
        let owner = self.owner_id.clone();
        let run = run_id.to_string();
        Ok(self.engine.transaction(move |tx| Box::pin(async move {
            let mut response = tx.query("SELECT count() AS total FROM side_effect WHERE owner_id = $owner AND run_id = $run AND status = 'pending' GROUP ALL;")
                .bind(("owner", value(owner.clone()))).bind(("run", value(run.clone()))).await.map_err(query_error)?.check().map_err(query_error)?;
            let count = response.take::<Vec<Count>>(0).map_err(query_error)?.first().map_or(0, |row| row.total);
            tx.query("UPDATE side_effect SET status = 'unknown' WHERE owner_id = $owner AND run_id = $run AND status = 'pending' RETURN NONE;")
                .bind(("owner", value(owner))).bind(("run", value(run))).await.map_err(query_error)?.check().map_err(query_error)?;
            Ok(count)
        })).await?)
    }

    async fn reconcile(
        &self,
        id: &str,
        verdict: EffectVerdict,
        note: Option<&str>,
    ) -> Result<Option<SideEffect>> {
        if note.is_some_and(|note| note.len() > 4096) {
            return Err(PhoenixError::Invalid(
                "effect reconciliation note exceeds 4096 bytes".into(),
            ));
        }
        let rows: Vec<Effect> = self.engine.query_with(
            "UPDATE side_effect SET status = 'reconciled', verdict = $verdict, verdict_note = $note, reconciled_at = $now WHERE record_id = $id AND owner_id = $owner AND verdict = NONE RETURN AFTER;",
            vec![("id", value(id)), ("owner", value(self.owner_id.clone())), ("verdict", value(verdict.as_str())),
                ("note", optional(note.map(str::to_owned))), ("now", value(chrono::Utc::now().to_rfc3339()))]).await?;
        Ok(rows.into_iter().next().map(Effect::row))
    }

    async fn get(&self, id: &str) -> Result<Option<SideEffect>> {
        let rows: Vec<Effect> = self
            .engine
            .query_with(
                "SELECT * FROM side_effect WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                vec![("id", value(id)), ("owner", value(self.owner_id.clone()))],
            )
            .await?;
        Ok(rows.into_iter().next().map(Effect::row))
    }

    async fn list_run(&self, run_id: RunId, limit: usize) -> Result<Vec<SideEffect>> {
        let rows: Vec<Effect> = self.engine.query_with(
            "SELECT * FROM side_effect WHERE owner_id = $owner AND run_id = $run ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("run", value(run_id.to_string())), ("limit", value(limit.clamp(1, 500) as i64))]).await?;
        Ok(rows.into_iter().map(Effect::row).collect())
    }

    async fn unaccounted(&self, limit: usize) -> Result<Vec<SideEffect>> {
        let rows: Vec<Effect> = self.engine.query_with(
            "SELECT * FROM side_effect WHERE owner_id = $owner AND status IN ['pending','unknown'] ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("limit", value(limit.clamp(1, 500) as i64))]).await?;
        Ok(rows.into_iter().map(Effect::row).collect())
    }

    async fn summary(&self) -> Result<EffectSummary> {
        let owner = self.owner_id.clone();
        Ok(self.engine.transaction(move |tx| Box::pin(async move {
            let mut response = tx.query(
                "SELECT status AS label, count() AS total FROM side_effect WHERE owner_id = $owner GROUP BY status ORDER BY label; \
                 SELECT level AS label, count() AS total FROM side_effect WHERE owner_id = $owner GROUP BY level ORDER BY label; \
                 SELECT created_at FROM side_effect WHERE owner_id = $owner AND status IN ['pending','unknown'] ORDER BY created_at ASC LIMIT 1;")
                .bind(("owner", value(owner))).await.map_err(query_error)?.check().map_err(query_error)?;
            let statuses: Vec<Group> = response.take(0).map_err(query_error)?;
            let levels: Vec<Group> = response.take(1).map_err(query_error)?;
            let oldest: Vec<Oldest> = response.take(2).map_err(query_error)?;
            let oldest_seconds = oldest.first().map(|row| {
                chrono::DateTime::parse_from_rfc3339(&row.created_at)
                    .map(|created| (chrono::Utc::now() - created.with_timezone(&chrono::Utc)).num_seconds().max(0))
                    .map_err(|error| SurrealError::Record(format!("invalid persisted effect timestamp: {error}")))
            }).transpose()?;
            Ok(EffectSummary {
                unaccounted: statuses.iter().filter(|row| matches!(row.label.as_str(), "pending" | "unknown")).map(|row| row.total).sum(),
                by_status: statuses.into_iter().map(|row| (row.label, row.total)).collect(),
                by_level: levels.into_iter().map(|row| (row.label, row.total)).collect(),
                oldest_unaccounted_seconds: oldest_seconds,
            })
        })).await?)
    }
}
