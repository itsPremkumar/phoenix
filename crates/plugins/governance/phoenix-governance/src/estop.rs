use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::{
    estop::{Estop, SCOPE_GLOBAL, SCOPE_OWNER},
    EstopRepository,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The persisted view of the emergency stop, shaped for the governance
/// plugin's HTTP routes and tool output.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EstopStatus {
    pub engaged: bool,
    pub engaged_at: Option<DateTime<Utc>>,
    pub operator_id: Option<String>,
    pub reason: Option<String>,
}

impl EstopStatus {
    fn holding(estop: &Estop) -> Self {
        Self {
            engaged: estop.is_active(),
            engaged_at: parse_timestamp(&estop.created_at),
            operator_id: Some(estop.raised_by.clone()),
            reason: Some(estop.reason.clone()),
        }
    }

    fn released(estop: &Estop) -> Self {
        Self {
            engaged: false,
            engaged_at: None,
            operator_id: estop.cleared_by.clone(),
            reason: None,
        }
    }
}

fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

/// The emergency-stop authority for the governance plugin.
///
/// This controller holds no stop state of its own: every read and write goes
/// to the persisted [`EstopRepository`] shared with the API governance routes,
/// the CLI and agent turn admission. A process restart therefore cannot lose an
/// engaged stop, and engaging through the plugin route is visible to every
/// other adapter immediately.
///
/// Admission policy: the stop is checked when a turn is admitted. Engaging it
/// refuses new turns but deliberately does not cancel a run that is already in
/// flight; an operator cancels those explicitly through the run cancellation
/// route.
#[derive(Clone)]
pub struct EstopController {
    repository: Arc<dyn EstopRepository>,
}

impl std::fmt::Debug for EstopController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EstopController")
            .field("repository", &"persisted")
            .finish()
    }
}

impl EstopController {
    pub fn new(repository: Arc<dyn EstopRepository>) -> Self {
        Self { repository }
    }

    pub fn repository(&self) -> &Arc<dyn EstopRepository> {
        &self.repository
    }

    /// The stop currently holding, preferring the global scope over the owner
    /// scope. Both scopes block admission.
    async fn holding(&self) -> Result<Option<Estop>> {
        if let Some(estop) = self.repository.global_estop().await? {
            return Ok(Some(estop));
        }
        self.repository.active_estop(SCOPE_OWNER).await
    }

    /// Read the persisted stop. Returns an error when the store cannot be read;
    /// callers that must fail closed (admission, health) treat that as holding.
    pub async fn status(&self) -> Result<EstopStatus> {
        Ok(match self.holding().await? {
            Some(estop) => EstopStatus::holding(&estop),
            None => EstopStatus::default(),
        })
    }

    pub async fn is_engaged(&self) -> Result<bool> {
        Ok(self.holding().await?.is_some())
    }

    /// Raise a persisted stop for `scope` (`global` or `owner`) on behalf of
    /// the authenticated operator.
    pub async fn engage(&self, scope: &str, reason: &str, operator_id: &str) -> Result<EstopStatus> {
        let scope = scope.trim();
        if scope != SCOPE_GLOBAL && scope != SCOPE_OWNER {
            return Err(PhoenixError::Invalid(format!(
                "an emergency stop scope must be `{SCOPE_GLOBAL}` or `{SCOPE_OWNER}`"
            )));
        }
        let estop = self
            .repository
            .raise_estop(scope, reason, operator_id)
            .await?;
        Ok(EstopStatus::holding(&estop))
    }

    /// Release the stop `id`, or the stop currently holding when no id is
    /// given. `Ok(None)` means there was nothing to release.
    pub async fn release(
        &self,
        id: Option<&str>,
        operator_id: &str,
        note: Option<&str>,
    ) -> Result<Option<EstopStatus>> {
        let id = match id {
            Some(id) => id.to_string(),
            None => match self.holding().await? {
                Some(estop) => estop.id,
                None => return Ok(None),
            },
        };
        Ok(self
            .repository
            .clear_estop(&id, operator_id, note)
            .await?
            .as_ref()
            .map(EstopStatus::released))
    }
}
