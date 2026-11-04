//! Native goal-autopilot bookkeeping, ported from the deleted operation contracts.

use std::sync::Arc;

use crate::autopilot::{AutopilotGoalRow, AutopilotRepository, MAX_BRIEF_BYTES, STAGES};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::{optional, value};
use crate::{SurrealEngine, SurrealError};

#[derive(Clone, SurrealValue)]
struct Enrollment {
    goal_id: String,
    owner_id: String,
    mode: String,
    stage: String,
    recon_notes: Option<String>,
    attempts: i64,
    replans: i64,
    last_event: Option<String>,
    last_error: Option<String>,
    enrolled_at: String,
    updated_at: String,
}

impl Enrollment {
    fn row(self) -> AutopilotGoalRow {
        AutopilotGoalRow {
            goal_id: self.goal_id,
            owner_id: self.owner_id,
            mode: self.mode,
            stage: self.stage,
            recon_notes: self.recon_notes,
            attempts: self.attempts,
            replans: self.replans,
            last_event: self.last_event,
            last_error: self.last_error,
            enrolled_at: self.enrolled_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(SurrealValue)]
struct GoalOwner {
    owner_id: String,
}

#[derive(Clone)]
pub struct SurrealAutopilotRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealAutopilotRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn note(raw: Option<&str>, max: usize, field: &str) -> Result<Option<String>> {
        let note = raw.map(str::trim).filter(|value| !value.is_empty());
        if note.is_some_and(|value| value.len() > max) {
            return Err(PhoenixError::Invalid(format!(
                "autopilot {field} exceeds {max} bytes"
            )));
        }
        Ok(note.map(str::to_owned))
    }

    fn missing(goal: &str) -> PhoenixError {
        PhoenixError::NotFound {
            entity: "autopilot enrollment",
            id: goal.into(),
        }
    }
}

#[async_trait]
impl AutopilotRepository for SurrealAutopilotRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AutopilotRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn enroll(&self, goal_id: &str, mode: &str) -> Result<AutopilotGoalRow> {
        if !matches!(mode, "supervised" | "autonomous") {
            return Err(PhoenixError::Invalid(
                "autopilot mode must be supervised or autonomous".into(),
            ));
        }
        if goal_id.trim().is_empty() || goal_id.len() > 128 || self.owner_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "autopilot requires a goal and owner".into(),
            ));
        }
        let now = chrono::Utc::now().to_rfc3339();
        let record = Enrollment {
            goal_id: goal_id.into(),
            owner_id: self.owner_id.clone(),
            mode: mode.into(),
            stage: "enrolled".into(),
            recon_notes: None,
            attempts: 0,
            replans: 0,
            last_event: None,
            last_error: None,
            enrolled_at: now.clone(),
            updated_at: now,
        };
        let owner = self.owner_id.clone();
        let goal = RecordId::new("goal", goal_id);
        let id = RecordId::new("autopilot_goal", goal_id);
        let enrolled = self
            .engine
            .transaction(move |tx| {
                Box::pin(async move {
                    let mut response = tx
                        .query("SELECT owner_id FROM $goal WHERE owner_id = $owner;")
                        .bind(("goal", value(goal)))
                        .bind(("owner", value(owner)))
                        .await
                        .map_err(|e| SurrealError::Query(e.to_string()))?
                        .check()
                        .map_err(|e| SurrealError::Query(e.to_string()))?;
                    if response
                        .take::<Vec<GoalOwner>>(0)
                        .map_err(|e| SurrealError::Record(e.to_string()))?
                        .is_empty()
                    {
                        return Err(SurrealError::Record(
                            "autopilot goal does not exist for owner".into(),
                        ));
                    }
                    let mut response = tx
                        .query("CREATE $id CONTENT $record RETURN AFTER;")
                        .bind(("id", value(id)))
                        .bind(("record", value(record)))
                        .await
                        .map_err(|e| SurrealError::Query(e.to_string()))?
                        .check()
                        .map_err(|e| SurrealError::Query(e.to_string()))?;
                    response
                        .take::<Vec<Enrollment>>(0)
                        .map_err(|e| SurrealError::Record(e.to_string()))?
                        .into_iter()
                        .next()
                        .ok_or_else(|| {
                            SurrealError::Record("autopilot enrollment was not persisted".into())
                        })
                })
            })
            .await
            .map_err(|error| {
                if error.to_string().contains("already exists") {
                    PhoenixError::Invalid("the goal is already enrolled with autopilot".into())
                } else {
                    PhoenixError::from(error)
                }
            })?;
        Ok(enrolled.row())
    }

    async fn unenroll(&self, goal_id: &str) -> Result<()> {
        self.engine
            .execute_with(
                "DELETE autopilot_goal WHERE goal_id = $goal AND owner_id = $owner;",
                vec![
                    ("goal", value(goal_id)),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Into::into)
    }

    async fn get(&self, goal_id: &str) -> Result<Option<AutopilotGoalRow>> {
        let rows: Vec<Enrollment> = self
            .engine
            .query_with(
                "SELECT * FROM autopilot_goal WHERE goal_id = $goal AND owner_id = $owner LIMIT 1;",
                vec![
                    ("goal", value(goal_id)),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await?;
        Ok(rows.into_iter().next().map(Enrollment::row))
    }

    async fn list(&self, active_only: bool, limit: usize) -> Result<Vec<AutopilotGoalRow>> {
        let rows: Vec<Enrollment> = self.engine.query_with(
            "SELECT * FROM autopilot_goal WHERE owner_id = $owner AND ($active = false OR stage NOT IN ['done','failed','cancelled']) ORDER BY enrolled_at DESC, goal_id ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("active", value(active_only)), ("limit", value(limit.clamp(1, 500) as i64))]).await?;
        Ok(rows.into_iter().map(Enrollment::row).collect())
    }

    async fn set_stage(
        &self,
        goal_id: &str,
        stage: &str,
        event: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        if !STAGES.contains(&stage) {
            return Err(PhoenixError::Invalid("unknown autopilot stage".into()));
        }
        let rows: Vec<Enrollment> = self.engine.query_with(
            "UPDATE autopilot_goal SET stage = $stage, last_event = $event, last_error = $error, updated_at = $now WHERE goal_id = $goal AND owner_id = $owner RETURN AFTER;",
            vec![("stage", value(stage)), ("event", optional(Self::note(event, 2048, "event")?)),
                ("error", optional(Self::note(error, 2048, "error")?)), ("now", value(chrono::Utc::now().to_rfc3339())),
                ("goal", value(goal_id)), ("owner", value(self.owner_id.clone()))]).await?;
        if rows.is_empty() {
            return Err(Self::missing(goal_id));
        }
        Ok(())
    }

    async fn set_brief(&self, goal_id: &str, brief: Option<&str>) -> Result<()> {
        let rows: Vec<Enrollment> = self.engine.query_with(
            "UPDATE autopilot_goal SET recon_notes = $brief, updated_at = $now WHERE goal_id = $goal AND owner_id = $owner RETURN AFTER;",
            vec![("brief", optional(Self::note(brief, MAX_BRIEF_BYTES, "brief")?)), ("now", value(chrono::Utc::now().to_rfc3339())),
                ("goal", value(goal_id)), ("owner", value(self.owner_id.clone()))]).await?;
        if rows.is_empty() {
            return Err(Self::missing(goal_id));
        }
        Ok(())
    }

    async fn bump(&self, goal_id: &str, attempts: bool, replans: bool) -> Result<(i64, i64)> {
        let rows: Vec<Enrollment> = self.engine.query_with(
            "UPDATE autopilot_goal SET attempts += $attempts, replans += $replans, updated_at = $now WHERE goal_id = $goal AND owner_id = $owner RETURN AFTER;",
            vec![("attempts", value(i64::from(attempts))), ("replans", value(i64::from(replans))),
                ("now", value(chrono::Utc::now().to_rfc3339())), ("goal", value(goal_id)), ("owner", value(self.owner_id.clone()))]).await?;
        let row = rows
            .into_iter()
            .next()
            .ok_or_else(|| Self::missing(goal_id))?;
        Ok((row.attempts, row.replans))
    }
}
