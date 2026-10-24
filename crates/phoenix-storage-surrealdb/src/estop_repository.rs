//! Emergency-stop sentinels persisted in the shared SurrealDB engine.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{
    EstopRepository,
    estop::{Estop, SCOPE_GLOBAL, SCOPE_OWNER, STATE_ACTIVE, STATE_CLEARED},
};
use surrealdb::types::{RecordId, SurrealValue};

use crate::{
    SurrealEngine,
    engine::{optional, value},
};

#[derive(Debug, Clone, SurrealValue)]
struct EstopRecord {
    record_id: String,
    scope: String,
    reason: String,
    raised_by: String,
    state: String,
    created_at: String,
    cleared_at: Option<String>,
    cleared_by: Option<String>,
    note: Option<String>,
}

impl From<EstopRecord> for Estop {
    fn from(row: EstopRecord) -> Self {
        Self {
            id: row.record_id,
            scope: row.scope,
            reason: row.reason,
            raised_by: row.raised_by,
            state: row.state,
            created_at: row.created_at,
            cleared_at: row.cleared_at,
            cleared_by: row.cleared_by,
            note: row.note,
        }
    }
}

#[derive(Clone)]
pub struct SurrealEstopRepository {
    engine: SurrealEngine,
}

impl SurrealEstopRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
}

#[async_trait]
impl EstopRepository for SurrealEstopRepository {
    async fn raise_estop(&self, scope: &str, reason: &str, raised_by: &str) -> Result<Estop> {
        let scope = scope.trim();
        if scope != SCOPE_GLOBAL && scope != SCOPE_OWNER {
            return Err(PhoenixError::Invalid(format!(
                "an emergency stop scope must be `{SCOPE_GLOBAL}` or `{SCOPE_OWNER}`"
            )));
        }
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(PhoenixError::Invalid("an emergency stop needs a reason: without one nobody can tell whether it is still needed".into()));
        }
        if reason.len() > 2_000 {
            return Err(PhoenixError::Invalid(
                "an emergency stop reason must be at most 2000 bytes".into(),
            ));
        }
        if let Some(existing) = self.active_estop(scope).await? {
            return Ok(existing);
        }
        let row = EstopRecord {
            record_id: phoenix_core::EventId::new().to_string(),
            scope: scope.into(),
            reason: reason.into(),
            raised_by: raised_by.trim().into(),
            state: STATE_ACTIVE.into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            cleared_at: None,
            cleared_by: None,
            note: None,
        };
        let created: std::result::Result<Option<EstopRecord>, _> = self
            .engine
            .db()
            .create(RecordId::new("phoenix_estop", row.record_id.clone()))
            .content(row.clone())
            .await;
        if let Err(error) = created {
            // A concurrent raiser may have won the unique active-scope index. Return
            // that canonical active record rather than failing an idempotent request.
            if let Some(existing) = self.active_estop(scope).await? {
                return Ok(existing);
            }
            return Err(Self::storage(error));
        }
        Ok(row.into())
    }

    async fn active_estop(&self, scope: &str) -> Result<Option<Estop>> {
        let rows: Vec<EstopRecord> = self.engine.query_with(
            "SELECT * FROM phoenix_estop WHERE scope = $scope AND state = $active ORDER BY created_at DESC, record_id DESC LIMIT 1;",
            vec![("scope", value(scope.trim().to_owned())), ("active", value(STATE_ACTIVE.to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Into::into))
    }
    async fn global_estop(&self) -> Result<Option<Estop>> {
        self.active_estop(SCOPE_GLOBAL).await
    }
    async fn is_estopped(&self) -> Result<bool> {
        Ok(self.global_estop().await?.is_some())
    }

    async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> Result<Option<Estop>> {
        if note.is_some_and(|value| value.len() > 2_000) {
            return Err(PhoenixError::Invalid(
                "the release note must be at most 2000 bytes".into(),
            ));
        }
        let rows: Vec<EstopRecord> = self.engine.query_with(
            "UPDATE phoenix_estop SET state = $cleared, cleared_at = $now, cleared_by = $actor, note = $note WHERE record_id = $id AND state = $active RETURN AFTER;",
            vec![("cleared", value(STATE_CLEARED.to_owned())), ("now", value(chrono::Utc::now().to_rfc3339())),
                ("actor", value(cleared_by.trim().to_owned())), ("note", optional(note.map(str::to_owned))),
                ("id", value(id.trim().to_owned())), ("active", value(STATE_ACTIVE.to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Into::into))
    }

    async fn list_estops(&self, limit: usize) -> Result<Vec<Estop>> {
        let rows: Vec<EstopRecord> = self.engine.query_with(
            "SELECT * FROM phoenix_estop ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}
