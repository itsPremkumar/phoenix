use crate::worktree::{
    is_valid_change, is_valid_outcome, validate_worktree, ChangedFile, ChangedFileInput,
    IntegrationReport, Worktree, WorktreeRepository, WorktreeStatus,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, Param, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct WorktreeRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    scope_id: String,
    base_branch: String,
    branch: String,
    path: String,
    assignee: Option<String>,
    status: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct ChangedFileRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    worktree_id: String,
    path: String,
    change: String,
    conflicted: bool,
}

#[derive(Debug, Clone, SurrealValue)]
struct IntegrationRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    worktree_id: String,
    outcome: String,
    files_integrated: i64,
    conflicts: i64,
    summary: String,
    created_at: Datetime,
}

// Both writes are keyed by a caller-supplied record id, so the owner predicate
// is the only thing that keeps one tenant from mutating another tenant's
// worktree. `$owner` must always be bound from `self.owner_id`, never from
// caller-supplied fields.
const ASSIGN_STATEMENT: &str =
    "UPDATE type::record('worktree', $id) SET assignee = $assignee, status = 'active' WHERE owner_id = $owner RETURN AFTER;";
const SET_STATUS_STATEMENT: &str =
    "UPDATE type::record('worktree', $id) SET status = $status WHERE owner_id = $owner RETURN AFTER;";

fn assign_params(worktree_id: &str, assignee: &str, owner: &str) -> Vec<Param> {
    vec![
        ("id", value(worktree_id.to_owned())),
        ("assignee", value(assignee.to_owned())),
        ("owner", value(owner.to_owned())),
    ]
}

fn set_status_params(worktree_id: &str, status: &str, owner: &str) -> Vec<Param> {
    vec![
        ("id", value(worktree_id.to_owned())),
        ("status", value(status.to_owned())),
        ("owner", value(owner.to_owned())),
    ]
}

#[derive(Clone)]
pub struct SurrealWorktreeRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealWorktreeRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: WorktreeRecord) -> Worktree {
        Worktree {
            record_id: record.record_id,
            scope_id: record.scope_id,
            base_branch: record.base_branch,
            branch: record.branch,
            path: record.path,
            assignee: record.assignee,
            status: record.status,
            created_at: record.created_at.to_string(),
        }
    }

    fn change_row(record: ChangedFileRecord) -> ChangedFile {
        ChangedFile {
            record_id: record.record_id,
            worktree_id: record.worktree_id,
            path: record.path,
            change: record.change,
            conflicted: record.conflicted,
        }
    }

    fn integration_row(record: IntegrationRecord) -> IntegrationReport {
        IntegrationReport {
            record_id: record.record_id,
            worktree_id: record.worktree_id,
            outcome: record.outcome,
            files_integrated: record.files_integrated,
            conflicts: record.conflicts,
            summary: record.summary,
            created_at: record.created_at.to_string(),
        }
    }
}

#[async_trait]
impl WorktreeRepository for SurrealWorktreeRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn WorktreeRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn provision(
        &self,
        scope_id: &str,
        base_branch: &str,
        branch: &str,
        path: &str,
        assignee: Option<&str>,
    ) -> Result<Worktree> {
        validate_worktree(scope_id, base_branch, branch, path)?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<WorktreeRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('worktree', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    scope_id: $scope,
                    base_branch: $base,
                    branch: $branch,
                    path: $path,
                    assignee: $assignee,
                    status: 'provisioned',
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("scope", value(scope_id.to_owned())),
                    ("base", value(base_branch.to_owned())),
                    ("branch", value(branch.to_owned())),
                    ("path", value(path.to_owned())),
                    ("assignee", optional(assignee.map(str::to_owned))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("worktree provision returned no record".into()))
    }

    async fn assign(&self, worktree_id: &str, assignee: &str) -> Result<Worktree> {
        let updated: Vec<WorktreeRecord> = self
            .engine
            .query_with(
                ASSIGN_STATEMENT,
                assign_params(worktree_id, assignee, &self.owner_id),
            )
            .await
            .map_err(Self::storage)?;
        updated
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("assign returned no record".into()))
    }

    async fn set_status(&self, worktree_id: &str, status: WorktreeStatus) -> Result<Worktree> {
        let updated: Vec<WorktreeRecord> = self
            .engine
            .query_with(
                SET_STATUS_STATEMENT,
                set_status_params(worktree_id, status.as_str(), &self.owner_id),
            )
            .await
            .map_err(Self::storage)?;
        updated
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("set_status returned no record".into()))
    }

    async fn record_changes(
        &self,
        worktree_id: &str,
        changes: &[ChangedFileInput],
    ) -> Result<Vec<ChangedFile>> {
        let mut out = Vec::with_capacity(changes.len());
        for change in changes {
            if !is_valid_change(&change.change) {
                return Err(PhoenixError::Invalid(format!(
                    "invalid change type {change:?}"
                )));
            }
            let id = phoenix_core::EventId::new().to_string();
            let records: Vec<ChangedFileRecord> = self
                .engine
                .query_with(
                    r#"
                    CREATE type::record('worktree_change', $id) CONTENT {
                        record_id: $id,
                        owner_id: $owner,
                        worktree_id: $wt,
                        path: $path,
                        change: $change,
                        conflicted: $conflicted
                    } RETURN AFTER;
                    "#,
                    vec![
                        ("id", value(id)),
                        ("owner", value(self.owner_id.clone())),
                        ("wt", value(worktree_id.to_owned())),
                        ("path", value(change.path.clone())),
                        ("change", value(change.change.clone())),
                        ("conflicted", value(change.conflicted)),
                    ],
                )
                .await
                .map_err(Self::storage)?;
            if let Some(record) = records.into_iter().next() {
                out.push(Self::change_row(record));
            }
        }
        Ok(out)
    }

    async fn set_conflict(
        &self,
        worktree_id: &str,
        path: &str,
        conflicted: bool,
    ) -> Result<Option<ChangedFile>> {
        let updated: Vec<ChangedFileRecord> = self
            .engine
            .query_with(
                "UPDATE worktree_change SET conflicted = $conflicted WHERE owner_id = $owner AND worktree_id = $wt AND path = $path RETURN AFTER;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("wt", value(worktree_id.to_owned())),
                    ("path", value(path.to_owned())),
                    ("conflicted", value(conflicted)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(updated.into_iter().next().map(Self::change_row))
    }

    async fn integrate(
        &self,
        worktree_id: &str,
        outcome: &str,
        summary: &str,
    ) -> Result<IntegrationReport> {
        if !is_valid_outcome(outcome) {
            return Err(PhoenixError::Invalid(format!(
                "invalid integration outcome {outcome:?}"
            )));
        }
        let changes: Vec<ChangedFileRecord> = self
            .engine
            .query_with(
                "SELECT * FROM worktree_change WHERE owner_id = $owner AND worktree_id = $wt;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("wt", value(worktree_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let files_integrated = changes.len() as i64;
        let conflicts = changes.iter().filter(|c| c.conflicted).count() as i64;
        let new_status = if outcome == "conflicts" {
            WorktreeStatus::Conflict
        } else {
            WorktreeStatus::Integrated
        };
        self.set_status(worktree_id, new_status).await?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<IntegrationRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('worktree_integration', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    worktree_id: $wt,
                    outcome: $outcome,
                    files_integrated: $files,
                    conflicts: $conflicts,
                    summary: $summary,
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("wt", value(worktree_id.to_owned())),
                    ("outcome", value(outcome.to_owned())),
                    ("files", value(files_integrated)),
                    ("conflicts", value(conflicts)),
                    ("summary", value(summary.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::integration_row)
            .ok_or_else(|| PhoenixError::Storage("integrate returned no record".into()))
    }

    async fn get_worktree(&self, worktree_id: &str) -> Result<Option<Worktree>> {
        let rows: Vec<WorktreeRecord> = self
            .engine
            .query_with(
                "SELECT * FROM worktree WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(worktree_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn list_worktrees(&self, scope_id: &str) -> Result<Vec<Worktree>> {
        let rows: Vec<WorktreeRecord> = self
            .engine
            .query_with(
                "SELECT * FROM worktree WHERE owner_id = $owner AND scope_id = $scope ORDER BY created_at ASC;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("scope", value(scope_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn list_changes(&self, worktree_id: &str) -> Result<Vec<ChangedFile>> {
        let rows: Vec<ChangedFileRecord> = self
            .engine
            .query_with(
                "SELECT * FROM worktree_change WHERE owner_id = $owner AND worktree_id = $wt ORDER BY path ASC;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("wt", value(worktree_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::change_row).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // These are SQL-shape assertions, not DB round-trip tests: the in-crate
    // harness opens `mem://` via `SurrealEngine::open_in_memory()`, which the
    // repository rules forbid adding to. The assertions still pin the exact
    // predicate and bindings that stop a foreign owner from writing here.

    #[test]
    fn worktree_writes_require_an_owner_predicate() {
        for statement in [ASSIGN_STATEMENT, SET_STATUS_STATEMENT] {
            assert!(
                statement.contains("WHERE owner_id = $owner"),
                "worktree write must be owner-scoped: {statement}"
            );
            assert!(
                statement.contains("RETURN AFTER;"),
                "zero matching rows must still map to the not-found error: {statement}"
            );
        }
    }

    #[test]
    fn foreign_owner_cannot_pass_the_owner_binding() {
        let owner = "tenant-a";
        let foreign_owner = "tenant-b";
        let assignee = "some-assignee";

        for params in [
            assign_params("worktree-1", assignee, owner),
            set_status_params("worktree-1", "integrated", owner),
        ] {
            assert_eq!(params.len(), 3, "id, payload and owner must be bound");
            assert_eq!(
                params
                    .iter()
                    .find(|(key, _)| *key == "owner")
                    .map(|(_, value)| value),
                Some(&value(owner.to_owned())),
                "owner binding must come from the repository owner"
            );
            assert!(
                !params
                    .iter()
                    .any(|(_, bound)| *bound == value(foreign_owner.to_owned())),
                "caller-supplied data must never supply the owner binding"
            );
        }
    }
}
