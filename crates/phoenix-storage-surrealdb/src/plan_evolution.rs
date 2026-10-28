//! SurrealDB adapter for versioned plan evolution.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::plan_evolution::{
    is_dag_acyclic, PlanChangeSet, PlanEdge, PlanEvolutionRepository, PlanRevision,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct PlanRevisionRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: String,
    parent_revision_id: Option<String>,
    revision_no: i64,
    status: String,
    changes: String,
    dag_valid: bool,
    applied_at: Option<Datetime>,
    created_at: Datetime,
    note: Option<String>,
}

#[derive(Clone)]
pub struct SurrealPlanEvolutionRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealPlanEvolutionRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: PlanRevisionRecord) -> PlanRevision {
        PlanRevision {
            record_id: record.record_id,
            goal_id: record.goal_id,
            parent_revision_id: record.parent_revision_id,
            revision_no: record.revision_no,
            status: record.status,
            changes: record.changes,
            dag_valid: record.dag_valid,
            applied_at: record.applied_at.map(|time| time.to_string()),
            created_at: record.created_at.to_string(),
            note: record.note,
        }
    }
}

#[async_trait]
impl PlanEvolutionRepository for SurrealPlanEvolutionRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn PlanEvolutionRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn propose_revision(
        &self,
        goal_id: &str,
        parent_revision_id: Option<&str>,
        changes: &PlanChangeSet,
    ) -> Result<PlanRevision> {
        if goal_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a revision needs a goal_id".into()));
        }
        if changes.is_empty() {
            return Err(PhoenixError::Invalid(
                "a revision needs at least one change".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let changes_json = serde_json::to_string(changes)
            .map_err(|error| PhoenixError::Invalid(format!("cannot serialise changes: {error}")))?;
        let statement = r#"
            LET $max = SELECT VALUE revision_no FROM plan_revision WHERE owner_id = $owner AND goal_id = $goal ORDER BY revision_no DESC LIMIT 1;
            LET $next = IF array::len($max) > 0 { $max[0] + 1 } ELSE { 1 };
            CREATE type::record('plan_revision', $id) CONTENT {
                record_id: $id,
                owner_id: $owner,
                goal_id: $goal,
                parent_revision_id: $parent,
                revision_no: $next,
                status: 'proposed',
                changes: $changes,
                dag_valid: false,
                applied_at: NONE,
                created_at: time::now(),
                note: $note
            } RETURN AFTER;
        "#;
        let records: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                statement,
                vec![
                    ("id", value(id.clone())),
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                    ("parent", optional(parent_revision_id.map(str::to_owned))),
                    ("changes", value(changes_json)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let record = records.into_iter().next().ok_or_else(|| {
            PhoenixError::Storage("plan revision insert returned no record".into())
        })?;
        Ok(Self::row(record))
    }

    async fn apply_revision(&self, revision_id: &str) -> Result<PlanRevision> {
        let current: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM plan_revision WHERE owner_id = $owner AND record_id = $rid LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("rid", value(revision_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let current = current
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Invalid(format!("no plan revision {revision_id}")))?;

        // Reconstruct the full DAG by replaying applied revisions plus this delta.
        let applied: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM plan_revision WHERE owner_id = $owner AND goal_id = $goal AND status = 'applied' ORDER BY revision_no ASC;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(current.goal_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;

        let mut nodes: Vec<String> = Vec::new();
        let mut edges: Vec<PlanEdge> = Vec::new();
        let replay = |record: &PlanRevisionRecord,
                      nodes: &mut Vec<String>,
                      edges: &mut Vec<PlanEdge>|
         -> Result<()> {
            let rev = Self::row(record.clone());
            let cs = rev.change_set()?;
            for node in cs.added.iter().chain(cs.updated.iter()) {
                if !nodes.contains(&node.id) {
                    nodes.push(node.id.clone());
                }
            }
            for edge in &cs.edges_added {
                edges.push(edge.clone());
            }
            for removed in &cs.removed {
                nodes.retain(|node| node != removed);
            }
            for removed in &cs.edges_removed {
                edges.retain(|edge| !(edge.from == removed.from && edge.to == removed.to));
            }
            Ok(())
        };

        for record in &applied {
            replay(record, &mut nodes, &mut edges)?;
        }
        replay(&current, &mut nodes, &mut edges)?;

        let acyclic = is_dag_acyclic(&nodes, &edges);
        if !acyclic {
            self.engine
                .query_with::<serde_json::Value>(
                    "UPDATE type::record('plan_revision', $id) SET status = 'rejected', dag_valid = false RETURN AFTER;",
                    vec![("id", value(revision_id.to_owned()))],
                )
                .await
                .map_err(Self::storage)?;
            return Err(PhoenixError::Invalid(format!(
                "revision {revision_id} would introduce a cycle; rejected"
            )));
        }

        self.engine
            .query_with::<serde_json::Value>(
                "UPDATE plan_revision SET status = 'superseded' WHERE owner_id = $owner AND goal_id = $goal AND status = 'applied' AND record_id != $id;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(current.goal_id.clone())),
                    ("id", value(revision_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;

        let updated: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('plan_revision', $id) SET status = 'applied', applied_at = time::now(), dag_valid = true RETURN AFTER;",
                vec![("id", value(revision_id.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        updated
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("apply returned no record".into()))
    }

    async fn reject_revision(
        &self,
        revision_id: &str,
        _reason: Option<&str>,
    ) -> Result<PlanRevision> {
        let updated: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('plan_revision', $id) SET status = 'rejected' RETURN AFTER;",
                vec![("id", value(revision_id.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        updated
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("reject returned no record".into()))
    }

    async fn get_revision(&self, revision_id: &str) -> Result<Option<PlanRevision>> {
        let rows: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM plan_revision WHERE owner_id = $owner AND record_id = $rid LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("rid", value(revision_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn list_revisions(&self, goal_id: &str, limit: usize) -> Result<Vec<PlanRevision>> {
        let limit = limit.clamp(1, 500) as i64;
        let rows: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM plan_revision WHERE owner_id = $owner AND goal_id = $goal ORDER BY revision_no DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn history(&self, goal_id: &str, limit: usize) -> Result<Vec<PlanRevision>> {
        let limit = limit.clamp(1, 500) as i64;
        let rows: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM plan_revision WHERE owner_id = $owner AND goal_id = $goal AND status IN ['applied','superseded'] ORDER BY revision_no ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }
}
