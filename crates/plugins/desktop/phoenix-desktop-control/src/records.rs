//! Durable desktop session records.
//!
//! One [`SessionRecords`] owns the optional desktop record repository of a
//! control session. Every write is awaited by the owner loop; a failure is
//! logged at `error` and published through [`RecordsHealth`], which the
//! control handle and the plugin health check report instead of losing it.
//!
//! Frames are never written. Observation rows carry the capture bounds, the
//! monitor layout and - only when an artifact was explicitly recorded - its
//! bounded reference; the control session has no artifact writer yet, so it
//! always stores the reference as absent. The focused window title is
//! deliberately not stored either: a title routinely embeds document names,
//! URLs and message subjects, so it is treated as private content.
//!
//! Actions are never stored verbatim. [`SessionRecords::action`] writes a
//! sanitized projection of the action - its kind, bounded numeric metadata and
//! the numeric target - and [`SessionRecords::approval_requested`] derives the
//! review summary from the same projection. Typed text, key chords and window
//! titles never reach the record store; the HUD prompt may still show the
//! detailed label to the human who reviews it.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use phoenix_core::Result as PhoenixResult;
use phoenix_desktop_types::{
    Action, MouseButton, Observation, ObservationId, SessionState, Target,
};
use phoenix_storage_facade::desktop::{
    SESSION_STATUS_ACTIVE, SESSION_STATUS_EDITING, SESSION_STATUS_IDLE, SESSION_STATUS_PAUSED,
    SESSION_STATUS_REVIEWING, SESSION_STATUS_TERMINATED,
};
use phoenix_storage_facade::DesktopRepository;
use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::owner::chord_keys;

/// Backend name recorded for sessions owned by this plugin.
pub(crate) const RECORDS_BACKEND: &str = "phoenix.desktop.control";

/// Principal recorded for decisions taken on the local HUD.
pub(crate) const LOCAL_PRINCIPAL: &str = "local-hud";

/// Principal recorded for lifecycle changes the session itself makes.
pub(crate) const SYSTEM_PRINCIPAL: &str = "system";

/// Outcome recorded when the safety gate let a non-destructive action run.
pub const ACTION_OUTCOME_EXECUTED: &str = "executed";
/// Outcome recorded when a locally confirmed action ran after review.
pub const ACTION_OUTCOME_CONFIRMED: &str = "confirmed";
/// Outcome recorded when the action was refused before any effect.
pub const ACTION_OUTCOME_REFUSED: &str = "refused";
/// Outcome recorded when a parked action was withdrawn without an effect.
pub const ACTION_OUTCOME_CANCELLED: &str = "cancelled";
/// Outcome recorded when stop or takeover abandoned an action mid-way.
pub const ACTION_OUTCOME_INTERRUPTED: &str = "interrupted";

/// Whether the session's records reach a durable store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordsHealth {
    /// No desktop record repository is registered; nothing is recorded.
    Disabled,
    /// Every record write so far succeeded.
    Healthy,
    /// A record write failed; the message names the last failure.
    Failed {
        /// The failed operation and its error.
        message: String,
    },
}

impl RecordsHealth {
    /// True when a write failed.
    #[must_use]
    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }
}

/// The record sink of one control session.
pub(crate) struct SessionRecords {
    /// Owner-scoped repository, when the composition registered one.
    repository: Option<Arc<dyn DesktopRepository>>,
    /// Durable id of the session every child row links to.
    session_id: String,
    /// Health shared with every control handle of the session.
    health: Arc<Mutex<RecordsHealth>>,
}

impl std::fmt::Debug for SessionRecords {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SessionRecords")
            .field("enabled", &self.repository.is_some())
            .field("session_id", &self.session_id)
            .field("health", &self.health())
            .finish_non_exhaustive()
    }
}

impl SessionRecords {
    /// Build the sink for one session; `None` records nothing.
    pub(crate) fn new(repository: Option<Arc<dyn DesktopRepository>>) -> Self {
        let health = if repository.is_some() {
            RecordsHealth::Healthy
        } else {
            RecordsHealth::Disabled
        };
        Self {
            repository,
            session_id: Uuid::new_v4().to_string(),
            health: Arc::new(Mutex::new(health)),
        }
    }

    /// Durable id of this session.
    pub(crate) fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Current health of the sink.
    pub(crate) fn health(&self) -> RecordsHealth {
        lock(&self.health).clone()
    }

    /// Shared health handle for the control handles of the session.
    pub(crate) fn health_handle(&self) -> Arc<Mutex<RecordsHealth>> {
        Arc::clone(&self.health)
    }

    /// Publish a failure: log it and keep the last error visible in health.
    fn fail(&self, operation: &str, message: impl std::fmt::Display) {
        let message = format!("{operation}: {message}");
        tracing::error!(
            session = %self.session_id,
            operation,
            error = %message,
            "desktop record write failed"
        );
        *lock(&self.health) = RecordsHealth::Failed { message };
    }

    /// Await one repository write and surface its failure instead of dropping it.
    async fn write<T>(&self, operation: &str, write: impl Future<Output = PhoenixResult<T>>) {
        if let Err(error) = write.await {
            self.fail(operation, &error);
        }
    }

    /// Serialize one bounded metadata value, surfacing a serialization failure.
    fn json<T: Serialize>(&self, label: &str, value: &T) -> Option<Value> {
        match serde_json::to_value(value) {
            Ok(value) => Some(value),
            Err(error) => {
                self.fail(&format!("serialize {label}"), &error);
                None
            }
        }
    }

    /// Convert an observation id to the stored integer form.
    fn observation_id(&self, id: ObservationId) -> Option<i64> {
        match i64::try_from(id.0) {
            Ok(id) => Some(id),
            Err(error) => {
                self.fail("observation id", error);
                None
            }
        }
    }

    /// Convert a review id to the stored integer form.
    fn review_id(&self, id: u64) -> Option<i64> {
        match i64::try_from(id) {
            Ok(id) => Some(id),
            Err(error) => {
                self.fail("review id", error);
                None
            }
        }
    }

    /// Create the session row.
    pub(crate) async fn start(&self) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        let Some(platform) = platform() else {
            self.fail(
                "start_session",
                "desktop records support only Windows, macOS and Linux",
            );
            return;
        };
        let model_roles = Value::Object(serde_json::Map::new());
        self.write(
            "start_session",
            repository.start_session(&self.session_id, platform, RECORDS_BACKEND, &model_roles),
        )
        .await;
    }

    /// Record one capture's metadata. The frame is never passed on.
    ///
    /// The focused window title is private content - a title embeds document
    /// names, URLs or message subjects - so the row stores no window even
    /// when the driver reports one. See the module docs for the decision.
    pub(crate) async fn observation(&self, observation: &Observation) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        let Some(observation_id) = self.observation_id(observation.id) else {
            return;
        };
        let Some(bounds) = self.json("bounds", &observation.bounds) else {
            return;
        };
        let Some(monitors) = self.json("monitors", &observation.monitors) else {
            return;
        };
        self.write(
            "record_observation",
            repository.record_observation(
                &self.session_id,
                observation_id,
                &bounds,
                &monitors,
                None,
                None,
            ),
        )
        .await;
    }

    /// Persist one session lifecycle state.
    pub(crate) async fn status(&self, state: SessionState) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        self.write(
            "update_session_status",
            repository.update_session_status(&self.session_id, status_name(state)),
        )
        .await;
    }

    /// Persist one action's terminal outcome.
    ///
    /// The stored action is the sanitized projection built by
    /// [`sanitized_action`], never the action itself: the typed text and the
    /// key chord stay in memory only.
    pub(crate) async fn action(
        &self,
        observation_id: ObservationId,
        action: &Action,
        outcome: &str,
        latency_ms: Option<i64>,
    ) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        let Some(observation_id) = self.observation_id(observation_id) else {
            return;
        };
        let Some(action_json) = self.json("action", &sanitized_action(action)) else {
            return;
        };
        let target_json = match action_target(action) {
            Some(target) => self.json("target", &target_value(target)),
            None => None,
        };
        self.write(
            "record_action",
            repository.record_action(
                &self.session_id,
                observation_id,
                &action_json,
                target_json.as_ref(),
                outcome,
                latency_ms,
            ),
        )
        .await;
    }

    /// Open the approval request of a parked review.
    ///
    /// The stored summary is derived from the action's sanitized projection
    /// here, so a caller cannot accidentally persist the raw action label
    /// (which embeds typed text and key chord names).
    pub(crate) async fn approval_requested(&self, review_id: u64, action: &Action) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        let Some(review_id) = self.review_id(review_id) else {
            return;
        };
        let summary = approval_summary(action);
        self.write(
            "request_approval",
            repository.request_approval(&self.session_id, review_id, &summary, LOCAL_PRINCIPAL),
        )
        .await;
    }

    /// Decide a pending approval exactly once.
    pub(crate) async fn approval_decided(&self, review_id: u64, decision: &str, principal: &str) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        let Some(review_id) = self.review_id(review_id) else {
            return;
        };
        self.write(
            "decide_approval",
            repository.decide_approval(&self.session_id, review_id, decision, principal),
        )
        .await;
    }

    /// Record one annotation batch.
    pub(crate) async fn annotation(&self, shapes: &Value) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        self.write(
            "record_annotation",
            repository.record_annotation(&self.session_id, shapes),
        )
        .await;
    }

    /// Terminate the session row.
    pub(crate) async fn end(&self) {
        let Some(repository) = self.repository.as_ref() else {
            return;
        };
        self.write("end_session", repository.end_session(&self.session_id))
            .await;
    }
}

/// The target an action operates on, when it names one.
fn action_target(action: &Action) -> Option<&Target> {
    match action {
        Action::Move { to }
        | Action::Scroll { target: to, .. }
        | Action::Drag { to, .. }
        | Action::Click { target: to, .. } => Some(to),
        Action::Key { .. } | Action::Type { .. } | Action::Wait { .. } => None,
    }
}

/// The sanitized projection of one action stored in the action row.
///
/// The row is audit metadata, not a replay log: it keeps the action kind, its
/// bounded numeric metadata and the numeric target, and never the typed text
/// or the key chord. `type` records the byte length of the text and `key` the
/// number of keys and the direction, so an audit still tells what kind of
/// input happened without storing what was entered.
fn sanitized_action(action: &Action) -> Value {
    match action {
        Action::Move { to } => json!({"kind": "move", "target": target_value(to)}),
        Action::Click {
            target,
            button,
            count,
        } => json!({
            "kind": "click",
            "button": button_name(*button),
            "count": count,
            "target": target_value(target),
        }),
        Action::Drag { from, to } => json!({
            "kind": "drag",
            "from": target_value(from),
            "to": target_value(to),
        }),
        Action::Scroll { target, notches } => json!({
            "kind": "scroll",
            "notches": notches,
            "target": target_value(target),
        }),
        Action::Key { chord, down } => json!({
            "kind": "key",
            "keys": chord_keys(chord).len(),
            "down": down,
        }),
        Action::Type { text } => json!({
            "kind": "type",
            "text_bytes": text.len(),
        }),
        Action::Wait { ms } => json!({"kind": "wait", "ms": ms}),
    }
}

/// The stored target of an action: a normalized point or an element index.
///
/// Both forms are numeric and carry no text, so the target is kept for the
/// audit while the action's payload is dropped.
fn target_value(target: &Target) -> Value {
    match target {
        Target::Point(point) => json!({"kind": "point", "x": point.x, "y": point.y}),
        Target::Element(index) => json!({"kind": "element", "index": index}),
    }
}

/// Lowercase name of a mouse button for the stored projection and summary.
fn button_name(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "left",
        MouseButton::Right => "right",
        MouseButton::Middle => "middle",
    }
}

/// The sanitized one-line summary stored with a review request.
///
/// It mirrors the action projection: kind and bounded counts only, never the
/// typed text, the key chord names or the window title. The HUD prompt shown
/// to the human reviewer keeps the detailed label.
fn approval_summary(action: &Action) -> String {
    match action {
        Action::Move { .. } => "move pointer".to_owned(),
        Action::Click { button, count, .. } => format!("click {} {count}x", button_name(*button)),
        Action::Drag { .. } => "drag".to_owned(),
        Action::Scroll { notches, .. } => format!("scroll {notches}"),
        Action::Key { chord, .. } => format!("key {} keys", chord_keys(chord).len()),
        Action::Type { text } => format!("type {} bytes", text.len()),
        Action::Wait { ms } => format!("wait {ms} ms"),
    }
}

/// The stored name of one lifecycle state.
fn status_name(state: SessionState) -> &'static str {
    match state {
        SessionState::Idle => SESSION_STATUS_IDLE,
        SessionState::Active => SESSION_STATUS_ACTIVE,
        SessionState::Paused => SESSION_STATUS_PAUSED,
        SessionState::Reviewing => SESSION_STATUS_REVIEWING,
        SessionState::Editing => SESSION_STATUS_EDITING,
        SessionState::Terminated => SESSION_STATUS_TERMINATED,
    }
}

/// The stored platform name of this build, when the schema supports it.
fn platform() -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        return Some("windows");
    }
    if cfg!(target_os = "macos") {
        return Some("macos");
    }
    if cfg!(target_os = "linux") {
        return Some("linux");
    }
    None
}

/// Lock `mutex`, recovering the guard if a previous holder panicked.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phoenix_desktop_types::testing::{FakeDriver, FakeHud};
    use phoenix_desktop_types::{
        Action, Capabilities, CaptureRequest, DesktopError, Driver, Envelope, HudEvent,
        InputSignal, MonitorInfo, MouseButton, NormPoint, Observation, OverlayShape, PointerState,
        Primitive, Rect, SafetyPolicy, SessionState, Target, WindowInfo,
    };
    use phoenix_plugin_sdk::PhoenixTool;
    use phoenix_storage_facade::desktop::{
        APPROVAL_APPROVED, APPROVAL_CANCELLED, SESSION_STATUS_TERMINATED,
    };
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::owner::Owner;
    use crate::records::{
        approval_summary, sanitized_action, RecordsHealth, ACTION_OUTCOME_CANCELLED,
        ACTION_OUTCOME_CONFIRMED, ACTION_OUTCOME_REFUSED,
    };
    use crate::support::{point, settle, RecordingRepository};

    /// Frame canary that must never reach the record store.
    const FRAME_CANARY: &str = "FRAME-CANARY-9f3a";

    /// Window-title canary that must never reach the record store.
    const WINDOW_CANARY: &str = "WINDOW-CANARY-4b1d";

    /// Typed-text canary that must never reach the record store.
    const TEXT_CANARY: &str = "TEXT-CANARY-8e2f";

    /// Key-chord canary that must never reach the record store.
    const CHORD_CANARY: &str = "CHORD-CANARY-6a9c";

    /// The first row of a recorded table, or a named test failure.
    fn first_row<'a, T>(rows: &'a [T], label: &str) -> Result<&'a T, Box<dyn std::error::Error>> {
        rows.first()
            .ok_or_else(|| format!("the {label} row is missing").into())
    }

    /// Driver wrapper that attaches a canary frame to every observation.
    struct FramingDriver {
        inner: Arc<FakeDriver>,
    }

    impl FramingDriver {
        fn new(inner: Arc<FakeDriver>) -> Self {
            Self { inner }
        }
    }

    impl Driver for FramingDriver {
        fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
            self.inner.monitors()
        }

        fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError> {
            let mut observation = self.inner.capture(request)?;
            observation.frame = Some(FRAME_CANARY.as_bytes().to_vec());
            Ok(observation)
        }

        fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
            self.inner.active_window()
        }

        fn pointer(&self) -> Result<Option<PointerState>, DesktopError> {
            self.inner.pointer()
        }

        fn perform(&self, primitive: Primitive) -> Result<(), DesktopError> {
            self.inner.perform(primitive)
        }

        fn input_events(&self) -> mpsc::Receiver<InputSignal> {
            self.inner.input_events()
        }

        fn capabilities(&self) -> Capabilities {
            self.inner.capabilities()
        }
    }

    #[tokio::test]
    async fn a_confirmed_destructive_action_records_every_row_without_frames(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::new("records-owner");
        let driver = Arc::new(FramingDriver::new(Arc::new(FakeDriver::new())));
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver, hud.clone(), SafetyPolicy::default())
            .with_records(Arc::new(repository.clone()))
            .spawn();

        // One explicit capture, then a destructive action whose dispatch and
        // confirmation each capture again.
        let first = handle.capture().await?;
        handle.submit(
            Envelope {
                observation_id: first.id,
                revision: 0,
            },
            Action::Type {
                text: "delete draft".into(),
            },
        )?;
        settle().await;
        let Some(review_id) = handle.status().review_id else {
            return Err("the parked review has no id".into());
        };
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;

        let before = repository.rows();
        assert!(
            before.annotations.is_empty(),
            "nothing is annotated before desktop_annotate is called"
        );
        handle
            .annotate(vec![OverlayShape::Label {
                at: NormPoint { x: 0.25, y: 0.5 },
                text: "draft".into(),
            }])
            .await?;

        handle.stop().await?;
        task.await?;

        let rows = repository.rows();
        assert_eq!(rows.sessions.len(), 1, "one session row");
        let Some(session) = rows.sessions.first() else {
            return Err("the session row is missing".into());
        };
        assert_eq!(session.status, SESSION_STATUS_TERMINATED);
        assert!(session.ended_at.is_some(), "the end is stamped once");
        assert_eq!(
            rows.observations.len(),
            3,
            "one observation row per capture"
        );
        assert_eq!(
            rows.observations
                .iter()
                .map(|row| row.observation_id)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(
            rows.observations
                .iter()
                .all(|row| row.artifact_ref.is_none()),
            "no artifact was recorded, so no reference is stored"
        );
        assert_eq!(rows.actions.len(), 1, "one action row");
        assert_eq!(
            first_row(&rows.actions, "action")?.outcome,
            ACTION_OUTCOME_CONFIRMED
        );
        assert_eq!(rows.approvals.len(), 1, "one approval row");
        assert_eq!(
            first_row(&rows.approvals, "approval")?.decision,
            APPROVAL_APPROVED
        );
        assert_eq!(rows.annotations.len(), 1, "the annotation batch");

        // The canary frame of every capture is absent from every stored row.
        let stored = json!({
            "sessions": &rows.sessions,
            "observations": &rows.observations,
            "actions": &rows.actions,
            "approvals": &rows.approvals,
            "annotations": &rows.annotations,
        })
        .to_string();
        assert!(
            !stored.contains(FRAME_CANARY),
            "a frame reached the record store"
        );
        Ok(())
    }

    #[tokio::test]
    async fn private_payloads_never_reach_the_record_store(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::new("records-privacy");
        let driver = Arc::new(FakeDriver::new());
        driver.set_active_window(Some(WindowInfo {
            title: WINDOW_CANARY.into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: true,
        }));
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver, hud.clone(), SafetyPolicy::default())
            .with_records(Arc::new(repository.clone()))
            .spawn();

        // A destructive typed action parks for review, then runs on confirm.
        let observation = handle.capture().await?;
        let typed = format!("delete {TEXT_CANARY}");
        handle.submit(
            Envelope {
                observation_id: observation.id,
                revision: 0,
            },
            Action::Type {
                text: typed.clone(),
            },
        )?;
        settle().await;
        let Some(review_id) = handle.status().review_id else {
            return Err("the parked review has no id".into());
        };
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;

        // A held key chord with a canary name executes and stays held until
        // stop releases it.
        let observation = handle.capture().await?;
        let chord = format!("ctrl+{CHORD_CANARY}");
        handle.submit(
            Envelope {
                observation_id: observation.id,
                revision: 0,
            },
            Action::Key { chord, down: true },
        )?;
        settle().await;

        handle.stop().await?;
        task.await?;

        let rows = repository.rows();
        assert_eq!(rows.actions.len(), 2, "the typed and the key action");
        assert_eq!(rows.approvals.len(), 1, "the one review request");
        assert!(
            rows.observations.iter().all(|row| row.window.is_none()),
            "no observation row stores the focused window title"
        );

        // Every recorded row is serialized once and searched for each canary.
        let stored = json!({
            "sessions": &rows.sessions,
            "observations": &rows.observations,
            "actions": &rows.actions,
            "approvals": &rows.approvals,
            "annotations": &rows.annotations,
        })
        .to_string();
        for canary in [WINDOW_CANARY, TEXT_CANARY, CHORD_CANARY] {
            assert!(
                !stored.contains(canary),
                "canary `{canary}` reached the record store"
            );
        }

        // The stored action is a projection: kind plus counts, no payload.
        let type_row = rows
            .actions
            .iter()
            .find(|row| row.action.get("kind") == Some(&json!("type")))
            .ok_or("the type action row is missing")?;
        assert_eq!(type_row.action.get("text_bytes"), Some(&json!(typed.len())));
        assert!(
            type_row.action.get("text").is_none(),
            "the typed text is not stored"
        );
        let key_row = rows
            .actions
            .iter()
            .find(|row| row.action.get("kind") == Some(&json!("key")))
            .ok_or("the key action row is missing")?;
        assert_eq!(key_row.action.get("keys"), Some(&json!(2)));
        assert_eq!(key_row.action.get("down"), Some(&json!(true)));
        assert!(
            key_row.action.get("chord").is_none(),
            "the key chord is not stored"
        );

        // The approval summary is the sanitized projection too.
        let approval = first_row(&rows.approvals, "approval")?;
        assert_eq!(approval.summary, format!("type {} bytes", typed.len()));

        // The status tool cannot echo a private payload either.
        let status = crate::tools::ComputerSessionStatusTool::new(handle.clone());
        let output = status.execute(&json!({})).await;
        let reported = format!("{}{:?}", output.content, output.structured);
        for canary in [WINDOW_CANARY, TEXT_CANARY, CHORD_CANARY] {
            assert!(
                !reported.contains(canary),
                "canary `{canary}` reached the status tool"
            );
        }
        Ok(())
    }

    #[test]
    fn the_action_projection_keeps_kind_counts_and_target_but_no_payload() {
        assert_eq!(
            sanitized_action(&Action::Type {
                text: "SECRET-TEXT".into()
            }),
            json!({"kind": "type", "text_bytes": 11})
        );
        assert_eq!(
            sanitized_action(&Action::Key {
                chord: "ctrl+shift+s".into(),
                down: true
            }),
            json!({"kind": "key", "keys": 3, "down": true})
        );
        assert_eq!(
            sanitized_action(&Action::Click {
                target: Target::Element(4),
                button: MouseButton::Left,
                count: 2
            }),
            json!({
                "kind": "click",
                "button": "left",
                "count": 2,
                "target": {"kind": "element", "index": 4}
            })
        );
        assert_eq!(
            sanitized_action(&Action::Move {
                to: point(0.25, 0.5)
            }),
            json!({"kind": "move", "target": {"kind": "point", "x": 0.25, "y": 0.5}})
        );
        assert_eq!(
            sanitized_action(&Action::Scroll {
                target: Target::Element(1),
                notches: -2
            }),
            json!({"kind": "scroll", "notches": -2, "target": {"kind": "element", "index": 1}})
        );
        assert_eq!(
            sanitized_action(&Action::Drag {
                from: Target::Element(0),
                to: Target::Element(1)
            }),
            json!({
                "kind": "drag",
                "from": {"kind": "element", "index": 0},
                "to": {"kind": "element", "index": 1}
            })
        );
        assert_eq!(
            sanitized_action(&Action::Wait { ms: 10 }),
            json!({"kind": "wait", "ms": 10})
        );
    }

    #[test]
    fn the_approval_summary_is_sanitized() {
        assert_eq!(
            approval_summary(&Action::Type {
                text: "SECRET-TEXT".into()
            }),
            "type 11 bytes"
        );
        assert_eq!(
            approval_summary(&Action::Key {
                chord: "ctrl+s".into(),
                down: true
            }),
            "key 2 keys"
        );
        assert_eq!(
            approval_summary(&Action::Click {
                target: Target::Element(0),
                button: MouseButton::Left,
                count: 1
            }),
            "click left 1x"
        );
        assert_eq!(
            approval_summary(&Action::Move {
                to: point(0.5, 0.5)
            }),
            "move pointer"
        );
        assert_eq!(
            approval_summary(&Action::Scroll {
                target: Target::Element(0),
                notches: -3
            }),
            "scroll -3"
        );
        assert_eq!(
            approval_summary(&Action::Drag {
                from: Target::Element(0),
                to: Target::Element(1)
            }),
            "drag"
        );
        assert_eq!(approval_summary(&Action::Wait { ms: 10 }), "wait 10 ms");
    }

    #[tokio::test]
    async fn a_cancelled_review_records_the_cancelled_decision_once(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::new("records-owner");
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver, hud.clone(), SafetyPolicy::default())
            .with_records(Arc::new(repository.clone()))
            .spawn();

        let observation = handle.capture().await?;
        handle.submit(
            Envelope {
                observation_id: observation.id,
                revision: 0,
            },
            Action::Type {
                text: "delete draft".into(),
            },
        )?;
        settle().await;
        let Some(review_id) = handle.status().review_id else {
            return Err("the parked review has no id".into());
        };
        assert!(hud.send_event(HudEvent::Cancel(review_id)));
        settle().await;

        // A second cancel finds no pending review and writes nothing.
        assert!(hud.send_event(HudEvent::Cancel(review_id)));
        settle().await;

        handle.stop().await?;
        task.await?;

        let rows = repository.rows();
        assert_eq!(rows.approvals.len(), 1);
        assert_eq!(
            first_row(&rows.approvals, "approval")?.decision,
            APPROVAL_CANCELLED
        );
        assert_eq!(rows.actions.len(), 1);
        assert_eq!(
            first_row(&rows.actions, "action")?.outcome,
            ACTION_OUTCOME_CANCELLED
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_refused_action_records_its_refusal() -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::new("records-owner");
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver.clone(), hud, SafetyPolicy::default())
            .with_records(Arc::new(repository.clone()))
            .spawn();

        let observation = handle.capture().await?;
        driver.set_active_window(Some(WindowInfo {
            title: "Terminal".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: true,
        }));
        handle.submit(
            Envelope {
                observation_id: observation.id,
                revision: 0,
            },
            Action::Move {
                to: point(0.5, 0.5),
            },
        )?;
        settle().await;

        handle.stop().await?;
        task.await?;

        let rows = repository.rows();
        assert_eq!(rows.actions.len(), 1);
        assert_eq!(
            first_row(&rows.actions, "action")?.outcome,
            ACTION_OUTCOME_REFUSED
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_failing_repository_is_surfaced_without_stopping_the_session(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::failing("records-owner", "scripted storage outage");
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver, hud, SafetyPolicy::default())
            .with_records(Arc::new(repository))
            .spawn();

        let observation = handle.capture().await?;
        assert_eq!(observation.id.0, 1, "the session captured normally");
        settle().await;
        let health = handle.records_status();
        assert!(
            matches!(health, RecordsHealth::Failed { .. }),
            "a failed write must be visible: {health:?}"
        );
        assert_eq!(handle.status().state, SessionState::Active);

        // Stop still completes: a broken record sink never wedges the session.
        handle.stop().await?;
        task.await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_session_without_a_repository_reports_disabled(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver, hud, SafetyPolicy::default()).spawn();

        assert_eq!(handle.records_status(), RecordsHealth::Disabled);
        let _observation = handle.capture().await?;
        handle.stop().await?;
        task.await?;
        assert_eq!(handle.records_status(), RecordsHealth::Disabled);
        Ok(())
    }
}
