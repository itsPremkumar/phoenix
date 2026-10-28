//! SurrealDB adapter for declared file and artifact scopes.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage::scope::{
    grant_covers, is_safe_target, is_valid_access, is_valid_kind, ScopeGrant, ScopeRepository,
    ScopeViolation,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct ScopeGrantRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    scope_id: String,
    kind: String,
    target: String,
    access: String,
    note: Option<String>,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealScopeRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealScopeRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> phoenix_core::PhoenixError {
        phoenix_core::PhoenixError::Storage(error.to_string())
    }

    fn row(record: ScopeGrantRecord) -> ScopeGrant {
        ScopeGrant {
            record_id: record.record_id,
            scope_id: record.scope_id,
            kind: record.kind,
            target: record.target,
            access: record.access,
            note: record.note,
            created_at: record.created_at.to_string(),
        }
    }
}

#[async_trait]
impl ScopeRepository for SurrealScopeRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ScopeRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn grant(
        &self,
        scope_id: &str,
        kind: &str,
        target: &str,
        access: &str,
        note: Option<&str>,
    ) -> Result<ScopeGrant> {
        if !is_valid_kind(kind) {
            return Err(phoenix_core::PhoenixError::Invalid(format!(
                "invalid scope kind {kind:?}"
            )));
        }
        if !is_valid_access(access) {
            return Err(phoenix_core::PhoenixError::Invalid(format!(
                "invalid scope access {access:?}"
            )));
        }
        if !is_safe_target(kind, target) {
            return Err(phoenix_core::PhoenixError::Invalid(format!(
                "unsafe scope target {target:?}"
            )));
        }
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<ScopeGrantRecord> = self
            .engine
            .query_with::<ScopeGrantRecord>(
                r#"
                CREATE type::record('scope_grant', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    scope_id: $scope,
                    kind: $kind,
                    target: $target,
                    access: $access,
                    note: $note,
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("scope", value(scope_id.to_owned())),
                    ("kind", value(kind.to_owned())),
                    ("target", value(target.to_owned())),
                    ("access", value(access.to_owned())),
                    ("note", optional(note.map(str::to_owned))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| phoenix_core::PhoenixError::Storage("grant returned no record".into()))
    }

    async fn revoke(&self, grant_id: &str) -> Result<()> {
        self.engine
            .query_with::<serde_json::Value>(
                "DELETE type::record('scope_grant', $id) WHERE owner_id = $owner;",
                vec![
                    ("id", value(grant_id.to_owned())),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn list_grants(&self, scope_id: &str) -> Result<Vec<ScopeGrant>> {
        let rows: Vec<ScopeGrantRecord> = self
            .engine
            .query_with(
                "SELECT * FROM scope_grant WHERE owner_id = $owner AND scope_id = $scope ORDER BY created_at ASC;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("scope", value(scope_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn check_path(
        &self,
        scope_id: &str,
        path: &str,
        access: &str,
    ) -> std::result::Result<ScopeGrant, ScopeViolation> {
        let grants = self
            .list_grants(scope_id)
            .await
            .map_err(|_| ScopeViolation::path_denied(path, access))?;
        for grant in &grants {
            if grant.kind != "path" {
                continue;
            }
            if grant_covers(&grant.target, path, &grant.access, access) {
                return Ok(grant.clone());
            }
        }
        Err(ScopeViolation::path_denied(path, access))
    }

    async fn check_external(
        &self,
        scope_id: &str,
        target: &str,
        access: &str,
    ) -> std::result::Result<ScopeGrant, ScopeViolation> {
        let grants = self
            .list_grants(scope_id)
            .await
            .map_err(|_| ScopeViolation::external_denied(target, access))?;
        for grant in &grants {
            if grant.kind != "external" {
                continue;
            }
            if grant_covers(&grant.target, target, &grant.access, access) {
                return Ok(grant.clone());
            }
        }
        Err(ScopeViolation::external_denied(target, access))
    }
}
