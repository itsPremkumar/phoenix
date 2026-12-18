use crate::plan_evolution::{
    is_dag_acyclic, PlanChangeSet, PlanEdge, PlanEvolutionRepository, PlanRevision,
    PlanRevisionStatus,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

/// Bounded retries for optimistic write conflicts. SurrealDB aborts one of two
/// concurrent transactions and reports the loser as a conflict; a retry
/// re-reads the state and recomputes the DAG, so it never applies a stale
/// decision.
const WRITE_ATTEMPTS: usize = 4;

/// Server fragment naming the UNIQUE (owner_id, goal_id, revision_no) index
/// defined by the `0118_plan_revision_unique` migration. A concurrent proposal
/// that lost the revision-number race surfaces this index in its error and is
/// retried with the next number instead of persisting a duplicate.
const REVISION_CONFLICT_MARKER: &str = "plan_revision_goal_unique";

/// Why one apply attempt did not apply the revision.
enum ApplyFailure {
    /// A concurrent writer changed the revision or the applied set; retry.
    Conflict,
    /// The attempt cannot succeed by retrying.
    Failed(PhoenixError),
}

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
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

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

    /// Owner-scoped, state-guarded read of one revision.
    async fn current_revision(&self, revision_id: &str) -> Result<Option<PlanRevisionRecord>> {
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
        Ok(rows.into_iter().next())
    }

    /// The revisions a replay would rebuild the goal's DAG from.
    async fn applied_revisions(&self, goal_id: &str) -> Result<Vec<PlanRevisionRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM plan_revision WHERE owner_id = $owner AND goal_id = $goal AND status = 'applied' ORDER BY revision_no ASC;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)
    }

    /// One attempt of [`PlanEvolutionRepository::apply_revision`]: reads the
    /// revision and the applied set, checks the replayed DAG, then supersedes
    /// and applies inside one guarded transaction.
    async fn apply_once(
        &self,
        revision_id: &str,
    ) -> std::result::Result<PlanRevision, ApplyFailure> {
        let current = self
            .current_revision(revision_id)
            .await
            .map_err(ApplyFailure::Failed)?
            .ok_or_else(|| {
                ApplyFailure::Failed(PhoenixError::Invalid(format!(
                    "no plan revision {revision_id}"
                )))
            })?;
        if current.status != PlanRevisionStatus::Proposed.as_str() {
            return Err(ApplyFailure::Failed(PhoenixError::Invalid(format!(
                "plan revision {revision_id} is {}; only a proposed revision can be applied",
                current.status
            ))));
        }

        let applied = self
            .applied_revisions(&current.goal_id)
            .await
            .map_err(ApplyFailure::Failed)?;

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
            replay(record, &mut nodes, &mut edges).map_err(ApplyFailure::Failed)?;
        }
        replay(&current, &mut nodes, &mut edges).map_err(ApplyFailure::Failed)?;

        if !is_dag_acyclic(&nodes, &edges) {
            // The rejection is itself a guarded transition: a revision that a
            // concurrent writer moved out of `proposed` is left untouched.
            let rejected: Vec<PlanRevisionRecord> = self
                .engine
                .query_with(
                    "UPDATE plan_revision SET status = 'rejected', dag_valid = false \
                     WHERE owner_id = $owner AND record_id = $id AND status = 'proposed' RETURN AFTER;",
                    vec![
                        ("owner", value(self.owner_id.clone())),
                        ("id", value(revision_id.to_owned())),
                    ],
                )
                .await
                .map_err(|error| ApplyFailure::Failed(Self::storage(error)))?;
            if rejected.is_empty() {
                return Err(ApplyFailure::Conflict);
            }
            return Err(ApplyFailure::Failed(PhoenixError::Invalid(format!(
                "revision {revision_id} would introduce a cycle; rejected"
            ))));
        }

        // Supersede and apply in one transaction. The per-goal guard row is
        // upserted first: two concurrent applies for one goal write the same
        // record, so SurrealDB aborts one of them instead of committing two
        // applied revisions (a transaction alone does not serialize them).
        // The expected applied set is re-checked inside the transaction, so a
        // DAG decision computed from a stale read is never written, and the
        // target update is guarded on `proposed`: an interleaved apply can
        // never leave two applied revisions for a goal nor zero after a failed
        // statement (the whole transaction rolls back).
        let expected: Vec<String> = applied.iter().map(|row| row.record_id.clone()).collect();
        let statement = r#"
            BEGIN TRANSACTION;
            LET $guard = UPSERT type::record('plan_revision_guard', $goal)
                SET record_id = $goal, updated_at = time::now() RETURN AFTER;
            LET $applied_now = SELECT VALUE record_id FROM plan_revision
                WHERE owner_id = $owner AND goal_id = $goal AND status = 'applied'
                ORDER BY revision_no ASC;
            IF $applied_now != $expected {
                THROW 'transaction conflict: the applied plan revisions changed concurrently';
            };
            UPDATE plan_revision SET status = 'superseded'
                WHERE owner_id = $owner AND goal_id = $goal AND status = 'applied' AND record_id != $rid;
            LET $updated = UPDATE type::record('plan_revision', $rid)
                SET status = 'applied', applied_at = time::now(), dag_valid = true
                WHERE owner_id = $owner AND status = 'proposed' RETURN AFTER;
            IF array::len($updated) = 0 {
                THROW 'transaction conflict: the plan revision is no longer proposed';
            };
            RETURN $updated;
            COMMIT TRANSACTION;
        "#;
        let updated: Vec<PlanRevisionRecord> = self
            .engine
            .query_with_at(
                statement,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(current.goal_id.clone())),
                    ("rid", value(revision_id.to_owned())),
                    ("expected", value(expected)),
                ],
                7,
            )
            .await
            .map_err(|error| {
                if error.is_conflict() {
                    ApplyFailure::Conflict
                } else {
                    ApplyFailure::Failed(Self::storage(error))
                }
            })?;
        match updated.into_iter().next() {
            Some(record) => Ok(Self::row(record)),
            None => Err(ApplyFailure::Failed(PhoenixError::Storage(
                "apply returned no record".into(),
            ))),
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
        // The revision number is allocated as max+1 in the same statement as
        // the insert. That read-then-insert can race, so the UNIQUE
        // (owner_id, goal_id, revision_no) index rejects the loser and the
        // loop retries with the number the winner just made visible; a
        // duplicate can never be persisted.
        let statement = r#"
            CREATE type::record('plan_revision', $id) CONTENT {
                record_id: $id,
                owner_id: $owner,
                goal_id: $goal,
                parent_revision_id: $parent,
                revision_no: ((SELECT VALUE revision_no FROM plan_revision
                    WHERE owner_id = $owner AND goal_id = $goal
                    ORDER BY revision_no DESC LIMIT 1)[0] ?? 0) + 1,
                status: 'proposed',
                changes: $changes,
                dag_valid: false,
                applied_at: NONE,
                created_at: time::now(),
                note: $note
            } RETURN AFTER;
        "#;
        let mut attempt = 1;
        loop {
            let records: Vec<PlanRevisionRecord> = match self
                .engine
                .query_with(
                    statement,
                    vec![
                        ("id", value(id.clone())),
                        ("owner", value(self.owner_id.clone())),
                        ("goal", value(goal_id.to_owned())),
                        ("parent", optional(parent_revision_id.map(str::to_owned))),
                        ("changes", value(changes_json.clone())),
                        ("note", optional(changes.note.clone())),
                    ],
                )
                .await
            {
                Ok(records) => records,
                Err(error)
                    if attempt < WRITE_ATTEMPTS
                        && error.to_string().contains(REVISION_CONFLICT_MARKER) =>
                {
                    attempt += 1;
                    continue;
                }
                Err(error) => return Err(Self::storage(error)),
            };
            let record = records.into_iter().next().ok_or_else(|| {
                PhoenixError::Storage("plan revision insert returned no record".into())
            })?;
            return Ok(Self::row(record));
        }
    }

    async fn apply_revision(&self, revision_id: &str) -> Result<PlanRevision> {
        let mut attempt = 1;
        loop {
            match self.apply_once(revision_id).await {
                Ok(revision) => return Ok(revision),
                Err(ApplyFailure::Conflict) if attempt < WRITE_ATTEMPTS => {
                    attempt += 1;
                }
                Err(ApplyFailure::Conflict) => {
                    return Err(PhoenixError::Invalid(format!(
                        "plan revision {revision_id} changed concurrently; retry"
                    )));
                }
                Err(ApplyFailure::Failed(error)) => return Err(error),
            }
        }
    }

    async fn reject_revision(
        &self,
        revision_id: &str,
        _reason: Option<&str>,
    ) -> Result<PlanRevision> {
        // Only a proposed revision can be rejected, and only its owner can.
        // `applied` is terminal here: it is superseded solely by applying the
        // next revision, never withdrawn by a reject.
        let updated: Vec<PlanRevisionRecord> = self
            .engine
            .query_with(
                "UPDATE plan_revision SET status = 'rejected' \
                 WHERE owner_id = $owner AND record_id = $id AND status = 'proposed' RETURN AFTER;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(revision_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        updated.into_iter().next().map(Self::row).ok_or_else(|| {
            PhoenixError::Invalid(format!(
                "no proposed plan revision {revision_id} for this owner"
            ))
        })
    }

    async fn get_revision(&self, revision_id: &str) -> Result<Option<PlanRevision>> {
        Ok(self.current_revision(revision_id).await?.map(Self::row))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_evolution::PlanNode;

    // These integration tests need a real SurrealDB service. The embedded
    // engine is deliberately unavailable (see root AGENTS.md), so they open an
    // isolated database on the external test server named by
    // PHOENIX_TEST_SURREAL_ENDPOINT (powershell/tests/Run-IsolatedDbTests.ps1).
    // Missing configuration is a hard failure, never a skip.
    async fn repository(owner: &str) -> SurrealPlanEvolutionRepository {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("PHOENIX_TEST_SURREAL_ENDPOINT must name an isolated SurrealDB test store");
        SurrealPlanEvolutionRepository::new(engine, owner)
    }

    fn changes(note: &str) -> PlanChangeSet {
        PlanChangeSet {
            added: vec![PlanNode {
                id: format!("node-{note}"),
                kind: "task".into(),
                title: note.into(),
                parent: None,
                status: None,
            }],
            note: Some(note.into()),
            ..PlanChangeSet::default()
        }
    }

    fn applied_count(rows: &[PlanRevision]) -> usize {
        rows.iter().filter(|row| row.status == "applied").count()
    }

    #[tokio::test]
    async fn applying_a_second_revision_supersedes_the_first() {
        let repo = repository("owner-a").await;
        let goal = "goal-interleaved";
        let first = repo
            .propose_revision(goal, None, &changes("first"))
            .await
            .expect("first proposal persists");
        let second = repo
            .propose_revision(goal, None, &changes("second"))
            .await
            .expect("second proposal persists");
        assert_eq!(first.revision_no, 1);
        assert_eq!(second.revision_no, 2);

        repo.apply_revision(&first.record_id)
            .await
            .expect("first revision applies");
        repo.apply_revision(&second.record_id)
            .await
            .expect("second revision applies");

        let rows = repo.list_revisions(goal, 50).await.expect("revisions list");
        assert_eq!(
            applied_count(&rows),
            1,
            "exactly one revision stays applied: {rows:?}"
        );
        let applied = rows
            .iter()
            .find(|row| row.status == "applied")
            .expect("one applied row");
        assert_eq!(applied.record_id, second.record_id);
        assert_eq!(
            repo.history(goal, 50).await.expect("history").len(),
            2,
            "the superseded revision stays in history"
        );
    }

    #[tokio::test]
    async fn concurrent_applies_leave_exactly_one_applied_revision() {
        let repo = repository("owner-a").await;
        let goal = "goal-concurrent-apply";
        let first = repo
            .propose_revision(goal, None, &changes("first"))
            .await
            .expect("first proposal persists");
        let second = repo
            .propose_revision(goal, None, &changes("second"))
            .await
            .expect("second proposal persists");

        let (left_repo, right_repo) = (repo.clone(), repo.clone());
        let (left, right) = tokio::join!(
            left_repo.apply_revision(&first.record_id),
            right_repo.apply_revision(&second.record_id)
        );
        assert!(
            left.is_ok() || right.is_ok(),
            "at least one interleaved apply must win: {left:?} / {right:?}"
        );

        let rows = repo.list_revisions(goal, 50).await.expect("revisions list");
        assert_eq!(
            applied_count(&rows),
            1,
            "interleaved applies never leave two applied revisions: {rows:?}"
        );
    }

    #[tokio::test]
    async fn applied_revisions_are_terminal_for_apply_and_reject() {
        let repo = repository("owner-a").await;
        let goal = "goal-terminal";
        let revision = repo
            .propose_revision(goal, None, &changes("terminal"))
            .await
            .expect("proposal persists");
        repo.apply_revision(&revision.record_id)
            .await
            .expect("revision applies");

        assert!(
            repo.reject_revision(&revision.record_id, Some("too late"))
                .await
                .is_err(),
            "an applied revision cannot be rejected"
        );
        assert!(
            repo.apply_revision(&revision.record_id).await.is_err(),
            "an applied revision cannot be applied again"
        );

        let stored = repo
            .get_revision(&revision.record_id)
            .await
            .expect("read succeeds")
            .expect("revision exists");
        assert_eq!(stored.status, "applied");
    }

    #[tokio::test]
    async fn another_owner_cannot_apply_or_reject_a_revision() {
        let repo = repository("owner-a").await;
        let other = repo.scoped_to("owner-b");
        let revision = repo
            .propose_revision("goal-owner", None, &changes("owned"))
            .await
            .expect("proposal persists");

        assert!(
            other
                .get_revision(&revision.record_id)
                .await
                .expect("read succeeds")
                .is_none(),
            "another owner never sees the revision"
        );
        assert!(other.apply_revision(&revision.record_id).await.is_err());
        assert!(other
            .reject_revision(&revision.record_id, None)
            .await
            .is_err());

        let stored = repo
            .get_revision(&revision.record_id)
            .await
            .expect("read succeeds")
            .expect("revision exists");
        assert_eq!(stored.status, "proposed");
    }

    #[tokio::test]
    async fn concurrent_proposals_never_duplicate_a_revision_number() {
        let repo = repository("owner-a").await;
        let goal = "goal-allocate";
        let (first, second, third) = (changes("a"), changes("b"), changes("c"));
        let (a, b, c) = tokio::join!(
            repo.propose_revision(goal, None, &first),
            repo.propose_revision(goal, None, &second),
            repo.propose_revision(goal, None, &third)
        );

        let mut numbers = vec![
            a.expect("first proposal persists").revision_no,
            b.expect("second proposal persists").revision_no,
            c.expect("third proposal persists").revision_no,
        ];
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers.len(), 3, "every proposal got its own number");

        // The schema itself refuses a duplicate, not just the allocation loop.
        let rows = repo.list_revisions(goal, 10).await.expect("revisions list");
        let taken = rows.first().expect("a stored revision").revision_no;
        let victim = rows.get(1).expect("a second stored revision");
        let duplicate: std::result::Result<Vec<PlanRevisionRecord>, _> = repo
            .engine
            .query_with(
                "UPDATE type::record('plan_revision', $id) SET revision_no = $taken RETURN AFTER;",
                vec![
                    ("id", value(victim.record_id.clone())),
                    ("taken", value(taken)),
                ],
            )
            .await;
        assert!(
            duplicate.is_err(),
            "the unique (owner, goal, revision_no) index rejects duplicates"
        );
    }
}
