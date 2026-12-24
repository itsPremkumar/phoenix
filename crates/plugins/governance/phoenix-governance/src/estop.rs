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
    pub async fn engage(
        &self,
        scope: &str,
        reason: &str,
        operator_id: &str,
    ) -> Result<EstopStatus> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use phoenix_storage_surrealdb::estop::STATE_ACTIVE;
    use std::sync::Mutex;

    /// A pure in-memory stand-in for the storage adapter, used only to test the
    /// status mapping. The real cross-adapter behavior is covered against the
    /// external store in tests/crates/phoenix-api/estop_authority.rs.
    #[derive(Default)]
    struct FakeEstopRepository {
        stops: Mutex<Vec<Estop>>,
    }

    impl FakeEstopRepository {
        fn with(stops: Vec<Estop>) -> Self {
            Self {
                stops: Mutex::new(stops),
            }
        }
    }

    fn stop(id: &str, scope: &str, reason: &str) -> Estop {
        Estop {
            id: id.into(),
            scope: scope.into(),
            reason: reason.into(),
            raised_by: "operator-1".into(),
            state: STATE_ACTIVE.into(),
            created_at: "2026-12-14T10:00:00+00:00".into(),
            cleared_at: None,
            cleared_by: None,
            note: None,
        }
    }

    #[async_trait]
    impl EstopRepository for FakeEstopRepository {
        async fn raise_estop(&self, scope: &str, reason: &str, _raised_by: &str) -> Result<Estop> {
            let raised = stop("stop-1", scope, reason);
            self.stops.lock().unwrap().push(raised.clone());
            Ok(raised)
        }

        async fn active_estop(&self, scope: &str) -> Result<Option<Estop>> {
            Ok(self
                .stops
                .lock()
                .unwrap()
                .iter()
                .find(|estop| estop.scope == scope && estop.is_active())
                .cloned())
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
            let mut stops = self.stops.lock().unwrap();
            let Some(estop) = stops
                .iter_mut()
                .find(|estop| estop.id == id && estop.is_active())
            else {
                return Ok(None);
            };
            estop.state = "cleared".into();
            estop.cleared_by = Some(cleared_by.into());
            estop.note = note.map(str::to_owned);
            Ok(Some(estop.clone()))
        }

        async fn list_estops(&self, limit: usize) -> Result<Vec<Estop>> {
            Ok(self
                .stops
                .lock()
                .unwrap()
                .iter()
                .take(limit)
                .cloned()
                .collect())
        }
    }

    fn controller(repository: FakeEstopRepository) -> EstopController {
        EstopController::new(Arc::new(repository))
    }

    #[tokio::test]
    async fn the_status_is_empty_when_no_stop_is_holding() {
        let status = controller(FakeEstopRepository::default())
            .status()
            .await
            .unwrap();
        assert!(!status.engaged);
        assert!(status.engaged_at.is_none());
        assert!(status.operator_id.is_none());
        assert!(status.reason.is_none());
    }

    #[tokio::test]
    async fn the_status_maps_the_persisted_global_stop() {
        let status = controller(FakeEstopRepository::with(vec![stop(
            "stop-1",
            SCOPE_GLOBAL,
            "a test reason",
        )]))
        .status()
        .await
        .unwrap();
        assert!(status.engaged);
        assert_eq!(status.operator_id.as_deref(), Some("operator-1"));
        assert_eq!(status.reason.as_deref(), Some("a test reason"));
        assert!(status.engaged_at.is_some());
    }

    #[tokio::test]
    async fn an_owner_scoped_stop_also_reads_as_engaged() {
        let controller = controller(FakeEstopRepository::with(vec![stop(
            "stop-2",
            SCOPE_OWNER,
            "owner reason",
        )]));
        assert!(controller.is_engaged().await.unwrap());
        let status = controller.status().await.unwrap();
        assert!(status.engaged);
        assert_eq!(status.reason.as_deref(), Some("owner reason"));
    }

    #[tokio::test]
    async fn the_global_stop_is_preferred_over_the_owner_stop() {
        let controller = controller(FakeEstopRepository::with(vec![
            stop("stop-1", SCOPE_GLOBAL, "global reason"),
            stop("stop-2", SCOPE_OWNER, "owner reason"),
        ]));
        let status = controller.status().await.unwrap();
        assert_eq!(status.reason.as_deref(), Some("global reason"));
    }

    #[tokio::test]
    async fn engage_persists_and_rejects_an_unknown_scope() {
        let repository = FakeEstopRepository::default();
        let controller = controller(repository);
        let error = controller
            .engage("fleet", "a reason", "operator-1")
            .await
            .unwrap_err();
        assert!(matches!(error, PhoenixError::Invalid(_)));
        assert!(!controller.is_engaged().await.unwrap());

        let status = controller
            .engage(SCOPE_GLOBAL, "a reason", "operator-1")
            .await
            .unwrap();
        assert!(status.engaged);
        assert!(controller.is_engaged().await.unwrap());
    }

    #[tokio::test]
    async fn release_without_an_id_clears_the_holding_stop() {
        let controller = controller(FakeEstopRepository::with(vec![stop(
            "stop-1",
            SCOPE_GLOBAL,
            "a reason",
        )]));
        let released = controller
            .release(None, "operator-2", Some("resolved"))
            .await
            .unwrap()
            .expect("a stop was released");
        assert!(!released.engaged);
        assert_eq!(released.operator_id.as_deref(), Some("operator-2"));
        assert!(!controller.is_engaged().await.unwrap());
        assert!(controller
            .release(None, "operator-2", None)
            .await
            .unwrap()
            .is_none());
    }
}
