//! Test support: a recording desktop repository and a spawned owner wired to
//! the deterministic fakes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_desktop_types::testing::{FakeAccessibility, FakeHud};
use phoenix_desktop_types::{
    Accessibility, DesktopError, Driver, NormPoint, ObservedElement, SafetyPolicy, Target,
    WindowInfo,
};
use phoenix_storage_facade::desktop::{
    DesktopActionRow, DesktopAnnotationRow, DesktopApprovalRow, DesktopObservationRow,
    DesktopSessionRow, APPROVAL_APPROVED, APPROVAL_CANCELLED, APPROVAL_DENIED, APPROVAL_PENDING,
    PLATFORMS, SESSION_STATUSES, SESSION_STATUS_ACTIVE, SESSION_STATUS_EDITING,
    SESSION_STATUS_IDLE, SESSION_STATUS_PAUSED, SESSION_STATUS_REVIEWING,
    SESSION_STATUS_TERMINATED,
};
use phoenix_storage_facade::DesktopRepository;
use tokio::task::JoinHandle;

use crate::owner::{ControlHandle, Owner};

/// Spawn an owner against `driver` and `hud`.
pub(crate) fn spawn(
    driver: Arc<dyn Driver>,
    hud: Arc<FakeHud>,
    policy: SafetyPolicy,
) -> (ControlHandle, JoinHandle<()>) {
    Owner::new(driver, hud, policy).spawn()
}

/// Let the owner, takeover and HUD tasks run until they park again.
///
/// Every hop between a fake event and the owner's status update needs one
/// poll; a fixed generous number of yields keeps the tests deterministic on
/// the single-threaded test runtime.
pub(crate) async fn settle() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

/// A normalized point target.
pub(crate) fn point(x: f64, y: f64) -> Target {
    Target::Point(Box::new(NormPoint { x, y }))
}

/// [`FakeAccessibility`] whose window list can change between calls.
///
/// The contracts fake scripts its windows once at construction; identity
/// resolution tests need the list to change between observe and act, so this
/// wrapper keeps the elements/focus behavior of the fake and serves a mutable
/// window list.
#[derive(Debug)]
pub(crate) struct ScriptedAccessibility {
    windows: Mutex<Vec<WindowInfo>>,
    elements: FakeAccessibility,
}

impl ScriptedAccessibility {
    /// Start with `windows` and no scripted elements.
    pub(crate) fn new(windows: Vec<WindowInfo>) -> Self {
        Self {
            windows: Mutex::new(windows),
            elements: FakeAccessibility::new(),
        }
    }

    /// Replace the window list later calls report.
    pub(crate) fn set_windows(&self, windows: Vec<WindowInfo>) {
        *lock(&self.windows) = windows;
    }
}

impl Accessibility for ScriptedAccessibility {
    fn windows(&self) -> std::result::Result<Vec<WindowInfo>, DesktopError> {
        Ok(lock(&self.windows).clone())
    }

    fn elements(
        &self,
        window: &WindowInfo,
    ) -> std::result::Result<Vec<ObservedElement>, DesktopError> {
        self.elements.elements(window)
    }

    fn focus(&self, window: &WindowInfo) -> std::result::Result<(), DesktopError> {
        self.elements.focus(window)
    }
}

/// Every row a [`RecordingRepository`] captured.
#[derive(Debug, Clone, Default)]
pub(crate) struct RecordedRows {
    /// Session rows in write order.
    pub(crate) sessions: Vec<DesktopSessionRow>,
    /// Observation metadata rows in write order.
    pub(crate) observations: Vec<DesktopObservationRow>,
    /// Action outcome rows in write order.
    pub(crate) actions: Vec<DesktopActionRow>,
    /// Approval rows, updated in place by a decision.
    pub(crate) approvals: Vec<DesktopApprovalRow>,
    /// Annotation batch rows in write order.
    pub(crate) annotations: Vec<DesktopAnnotationRow>,
}

#[derive(Debug, Default)]
struct RecordingState {
    rows: RecordedRows,
    next_stamp: u64,
    failure: Option<String>,
}

impl RecordingState {
    /// A unique timestamp stand-in so rows keep their write order.
    fn stamp(&mut self) -> String {
        self.next_stamp += 1;
        let stamp = self.next_stamp;
        format!("t{stamp}")
    }

    /// The session row named `session_id`.
    fn session(&self, session_id: &str) -> Result<&DesktopSessionRow> {
        self.rows
            .sessions
            .iter()
            .find(|row| row.record_id == session_id)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "desktop session",
                id: session_id.to_owned(),
            })
    }

    /// The session row named `session_id`, mutably.
    fn session_mut(&mut self, session_id: &str) -> Result<&mut DesktopSessionRow> {
        self.rows
            .sessions
            .iter_mut()
            .find(|row| row.record_id == session_id)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "desktop session",
                id: session_id.to_owned(),
            })
    }

    /// The approval row of `session_id`/`review_id`, mutably.
    fn approval_mut(
        &mut self,
        session_id: &str,
        review_id: i64,
    ) -> Result<&mut DesktopApprovalRow> {
        self.rows
            .approvals
            .iter_mut()
            .find(|row| row.session_id == session_id && row.review_id == review_id)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "desktop approval",
                id: format!("{session_id}:{review_id}"),
            })
    }
}

/// In-memory [`DesktopRepository`] that records every row.
///
/// It enforces the same guarded transitions as the `SurrealDB` implementation:
/// a terminated session cannot leave its state, and an approval is decided
/// exactly once from `pending`. Construct it with [`Self::failing`] to make
/// every write return a typed storage error.
#[derive(Debug, Clone, Default)]
pub(crate) struct RecordingRepository {
    state: Arc<Mutex<RecordingState>>,
    owner_id: String,
}

impl RecordingRepository {
    /// An empty recording repository for `owner`.
    pub(crate) fn new(owner: &str) -> Self {
        Self {
            state: Arc::new(Mutex::new(RecordingState::default())),
            owner_id: owner.to_owned(),
        }
    }

    /// A repository whose every operation fails with `message`.
    pub(crate) fn failing(owner: &str, message: &str) -> Self {
        let repository = Self::new(owner);
        lock(&repository.state).failure = Some(message.to_owned());
        repository
    }

    /// Snapshot every captured row.
    pub(crate) fn rows(&self) -> RecordedRows {
        lock(&self.state).rows.clone()
    }

    /// The scripted failure, if any.
    fn failure(&self) -> Option<PhoenixError> {
        lock(&self.state).failure.clone().map(PhoenixError::Storage)
    }

    /// True when `session_id` names an existing session row.
    fn session_exists(&self, session_id: &str) -> bool {
        lock(&self.state)
            .rows
            .sessions
            .iter()
            .any(|row| row.record_id == session_id)
    }

    /// Reject child rows of a session that was never started.
    fn require_session(&self, session_id: &str) -> Result<()> {
        if self.session_exists(session_id) {
            Ok(())
        } else {
            Err(PhoenixError::NotFound {
                entity: "desktop session",
                id: session_id.to_owned(),
            })
        }
    }
}

/// Whether the store accepts a lifecycle change from `from` to `to`.
fn transition_allowed(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        (
            SESSION_STATUS_IDLE | SESSION_STATUS_PAUSED | SESSION_STATUS_EDITING,
            SESSION_STATUS_ACTIVE | SESSION_STATUS_TERMINATED
        ) | (
            SESSION_STATUS_ACTIVE,
            SESSION_STATUS_PAUSED
                | SESSION_STATUS_REVIEWING
                | SESSION_STATUS_EDITING
                | SESSION_STATUS_TERMINATED
        ) | (
            SESSION_STATUS_REVIEWING,
            SESSION_STATUS_ACTIVE | SESSION_STATUS_EDITING | SESSION_STATUS_TERMINATED
        )
    )
}

#[async_trait]
impl DesktopRepository for RecordingRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn DesktopRepository> {
        Arc::new(Self {
            state: Arc::clone(&self.state),
            owner_id: owner_id.to_owned(),
        })
    }

    async fn start_session(
        &self,
        session_id: &str,
        platform: &str,
        backend: &str,
        model_roles: &serde_json::Value,
    ) -> Result<DesktopSessionRow> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if !PLATFORMS.contains(&platform) {
            return Err(PhoenixError::Invalid(format!(
                "desktop platform must be one of {PLATFORMS:?}"
            )));
        }
        if backend.trim().is_empty() || !model_roles.is_object() {
            return Err(PhoenixError::Invalid(
                "the desktop session metadata is incomplete".into(),
            ));
        }
        let mut state = lock(&self.state);
        if state
            .rows
            .sessions
            .iter()
            .any(|row| row.record_id == session_id)
        {
            return Err(PhoenixError::Conflict(format!(
                "desktop session {session_id} already exists"
            )));
        }
        let at = state.stamp();
        let row = DesktopSessionRow {
            record_id: session_id.to_owned(),
            owner_id: self.owner_id.clone(),
            platform: platform.to_owned(),
            backend: backend.to_owned(),
            started_at: at,
            ended_at: None,
            status: SESSION_STATUS_ACTIVE.to_owned(),
            model_roles: model_roles.clone(),
        };
        state.rows.sessions.push(row.clone());
        Ok(row)
    }

    async fn session(&self, session_id: &str) -> Result<Option<DesktopSessionRow>> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        Ok(lock(&self.state)
            .rows
            .sessions
            .iter()
            .find(|row| row.record_id == session_id)
            .cloned())
    }

    async fn update_session_status(
        &self,
        session_id: &str,
        status: &str,
    ) -> Result<DesktopSessionRow> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if !SESSION_STATUSES.contains(&status) {
            return Err(PhoenixError::Invalid(format!(
                "desktop session status must be one of {SESSION_STATUSES:?}"
            )));
        }
        let mut state = lock(&self.state);
        let current = state.session(session_id)?.status.clone();
        if current == SESSION_STATUS_TERMINATED {
            if status != SESSION_STATUS_TERMINATED {
                return Err(PhoenixError::Conflict(format!(
                    "desktop session {session_id} is terminated and cannot become {status}"
                )));
            }
            return Ok(state.session(session_id)?.clone());
        }
        if !transition_allowed(&current, status) {
            return Err(PhoenixError::Conflict(format!(
                "desktop session {session_id} cannot transition from {current} to {status}"
            )));
        }
        let at = state.stamp();
        let row = state.session_mut(session_id)?;
        row.status = status.to_owned();
        if status == SESSION_STATUS_TERMINATED && row.ended_at.is_none() {
            row.ended_at = Some(at);
        }
        Ok(row.clone())
    }

    async fn end_session(&self, session_id: &str) -> Result<DesktopSessionRow> {
        self.update_session_status(session_id, SESSION_STATUS_TERMINATED)
            .await
    }

    async fn list_sessions(&self, limit: usize) -> Result<Vec<DesktopSessionRow>> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        Ok(lock(&self.state)
            .rows
            .sessions
            .iter()
            .take(limit)
            .cloned()
            .collect())
    }

    async fn record_observation(
        &self,
        session_id: &str,
        observation_id: i64,
        bounds: &serde_json::Value,
        monitors: &serde_json::Value,
        window: Option<&str>,
        artifact_ref: Option<&str>,
    ) -> Result<DesktopObservationRow> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        if observation_id < 0 || !bounds.is_object() || !monitors.is_array() {
            return Err(PhoenixError::Invalid(
                "the observation metadata is malformed".into(),
            ));
        }
        let mut state = lock(&self.state);
        let at = state.stamp();
        let row = DesktopObservationRow {
            record_id: format!("observation-{observation_id}-{at}"),
            owner_id: self.owner_id.clone(),
            session_id: session_id.to_owned(),
            observation_id,
            bounds: bounds.clone(),
            monitors: monitors.clone(),
            window: window.map(str::to_owned),
            artifact_ref: artifact_ref.map(str::to_owned),
            at,
        };
        state.rows.observations.push(row.clone());
        Ok(row)
    }

    async fn list_observations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopObservationRow>> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        Ok(lock(&self.state)
            .rows
            .observations
            .iter()
            .filter(|row| row.session_id == session_id)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn record_action(
        &self,
        session_id: &str,
        observation_id: i64,
        action: &serde_json::Value,
        target: Option<&serde_json::Value>,
        outcome: &str,
        latency_ms: Option<i64>,
    ) -> Result<DesktopActionRow> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        if observation_id < 0
            || !action.is_object()
            || target.is_some_and(|target| !target.is_object())
            || outcome.trim().is_empty()
            || latency_ms.is_some_and(|latency| latency < 0)
        {
            return Err(PhoenixError::Invalid(
                "the action record is malformed".into(),
            ));
        }
        let mut state = lock(&self.state);
        let at = state.stamp();
        let row = DesktopActionRow {
            record_id: format!("action-{at}"),
            owner_id: self.owner_id.clone(),
            session_id: session_id.to_owned(),
            observation_id,
            action: action.clone(),
            target: target.cloned(),
            outcome: outcome.to_owned(),
            latency_ms,
            at,
        };
        state.rows.actions.push(row.clone());
        Ok(row)
    }

    async fn list_actions(&self, session_id: &str, limit: usize) -> Result<Vec<DesktopActionRow>> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        Ok(lock(&self.state)
            .rows
            .actions
            .iter()
            .filter(|row| row.session_id == session_id)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn request_approval(
        &self,
        session_id: &str,
        review_id: i64,
        summary: &str,
        principal: &str,
    ) -> Result<DesktopApprovalRow> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        if review_id < 0 || summary.trim().is_empty() || principal.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "the approval request is malformed".into(),
            ));
        }
        let mut state = lock(&self.state);
        let at = state.stamp();
        let row = DesktopApprovalRow {
            record_id: format!("approval-{review_id}-{at}"),
            owner_id: self.owner_id.clone(),
            session_id: session_id.to_owned(),
            review_id,
            summary: summary.to_owned(),
            decision: APPROVAL_PENDING.to_owned(),
            principal: principal.to_owned(),
            at,
        };
        state.rows.approvals.push(row.clone());
        Ok(row)
    }

    async fn decide_approval(
        &self,
        session_id: &str,
        review_id: i64,
        decision: &str,
        principal: &str,
    ) -> Result<DesktopApprovalRow> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        if ![APPROVAL_APPROVED, APPROVAL_DENIED, APPROVAL_CANCELLED].contains(&decision) {
            return Err(PhoenixError::Invalid(
                "an approval decision must be approved, denied or cancelled".into(),
            ));
        }
        let mut state = lock(&self.state);
        let approval = state.approval_mut(session_id, review_id)?;
        if approval.decision != APPROVAL_PENDING {
            return Err(PhoenixError::Conflict(format!(
                "desktop approval {session_id}:{review_id} was already decided"
            )));
        }
        approval.decision = decision.to_owned();
        approval.principal = principal.to_owned();
        Ok(approval.clone())
    }

    async fn approval(
        &self,
        session_id: &str,
        review_id: i64,
    ) -> Result<Option<DesktopApprovalRow>> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        Ok(lock(&self.state)
            .rows
            .approvals
            .iter()
            .find(|row| row.session_id == session_id && row.review_id == review_id)
            .cloned())
    }

    async fn list_approvals(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopApprovalRow>> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        Ok(lock(&self.state)
            .rows
            .approvals
            .iter()
            .filter(|row| row.session_id == session_id)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn record_annotation(
        &self,
        session_id: &str,
        shapes: &serde_json::Value,
    ) -> Result<DesktopAnnotationRow> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        if !shapes.is_array() {
            return Err(PhoenixError::Invalid(
                "annotation shapes must be a JSON array".into(),
            ));
        }
        let mut state = lock(&self.state);
        let at = state.stamp();
        let row = DesktopAnnotationRow {
            record_id: format!("annotation-{at}"),
            owner_id: self.owner_id.clone(),
            session_id: session_id.to_owned(),
            shapes: shapes.clone(),
            at,
        };
        state.rows.annotations.push(row.clone());
        Ok(row)
    }

    async fn list_annotations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopAnnotationRow>> {
        tokio::task::yield_now().await;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.require_session(session_id)?;
        Ok(lock(&self.state)
            .rows
            .annotations
            .iter()
            .filter(|row| row.session_id == session_id)
            .take(limit)
            .cloned()
            .collect())
    }
}

/// Lock `mutex`, recovering the guard if a test panicked while holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
