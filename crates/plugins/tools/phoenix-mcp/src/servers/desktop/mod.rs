//! Desktop control tools over MCP.
//!
//! This server exposes the desktop session as six MCP tools -
//! `desktop_observe`, `desktop_act`, `desktop_annotate`, `session_status`,
//! `session_stop` and `session_resume` - backed by one [`DesktopControl`]
//! service. It never touches the operating system itself: every request goes
//! through the single desktop owner behind that service, so this surface
//! cannot become an alternate input route.
//!
//! # Reaching the control session
//!
//! The desktop control plugin owns the session and registers it in the plugin
//! host. This crate cannot depend on that plugin, so the host adapts it to
//! [`DesktopControl`] and installs the adapter in a [`DesktopControlLocator`]:
//! the process-wide one through [`install_control`], or one passed to
//! [`DesktopServer::with_locator`]. Without an installed service every call
//! returns a typed `unavailable` tool error; no tool falls back to direct
//! input.
//!
//! # Priority of `session_stop`
//!
//! The MCP service loop already reads requests continuously, runs every
//! request as its own task and serializes responses through one writer keyed by
//! JSON-RPC id, so a handler can never stall the reader. On top of that this
//! server runs ordinary desktop calls through a bounded executor (a
//! semaphore): at most [`MAX_CONCURRENT_DESKTOP_CALLS`] observe, act or
//! annotate requests are in flight, and `session_stop` deliberately bypasses
//! it. A stop therefore reaches the control session while a slow
//! `desktop_act` is still pending instead of queueing behind it.

use std::fmt;
use std::future::Future;
use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use parking_lot::RwLock;
use phoenix_desktop_types::{
    Action, ControlError, Envelope, Observation, ObservationId, OverlayShape, Status,
};
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ErrorCode, ErrorData, Implementation, InitializeResult, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig,
    },
    schemars::JsonSchema,
    service::{MaybeSendFuture, RequestContext},
    tool, tool_handler, tool_router, RoleServer, ServerHandler,
};
use schemars::{json_schema, Schema, SchemaGenerator};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{Semaphore, SemaphorePermit};

/// Prefix of the sentinel `desktop_observe` issues.
///
/// The sentinel is `obs-<observation id>`; `desktop_act` parses the id back
/// into an [`ObservationId`] for its [`Envelope`].
const SENTINEL_PREFIX: &str = "obs-";

/// Maximum number of ordinary desktop requests served concurrently.
///
/// The desktop owner serializes real work anyway; this bound only keeps an MCP
/// client from piling up unbounded blocked handler tasks. `session_stop` and
/// `session_status` are deliberately not subject to it.
pub const MAX_CONCURRENT_DESKTOP_CALLS: usize = 4;

/// Narrow view of the desktop control session the MCP tools need.
///
/// The host implements this over the desktop control service
/// (`phoenix.desktop.control`) and installs it in a [`DesktopControlLocator`].
/// `observe` captures the desktop, `act` submits an envelope-bound action,
/// `annotate` draws an annotation batch on the HUD, `status` snapshots the
/// session, `stop` requests the kill switch and `resume` requests local
/// resumption.
///
/// Implementations must keep `stop` independent of any in-flight `act`:
/// holding a lock across both would reintroduce the stall this server exists
/// to avoid.
#[async_trait]
pub trait DesktopControl: Send + Sync {
    /// Capture the current desktop.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError`] when the driver cannot capture or the session
    /// is gone.
    async fn observe(&self) -> Result<Observation, ControlError>;

    /// Dispatch one action planned against `envelope`.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError`] when the session refuses the action (a stale
    /// envelope, policy denial, inactive session, ...).
    async fn act(&self, envelope: Envelope, action: Action) -> Result<(), ControlError>;

    /// Draw one annotation batch on the HUD.
    ///
    /// An empty batch clears the annotations. The default refuses because an
    /// adapter with no annotation path must never report a batch as
    /// presented; adapters that own a HUD override it.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`] when the adapter cannot
    /// present annotations, and [`ControlError`] when the session refuses the
    /// batch (terminated, reviewing, no observation captured, ...) or the HUD
    /// cannot render it.
    async fn annotate(&self, _shapes: Vec<OverlayShape>) -> Result<(), ControlError> {
        Err(ControlError::InvalidRequest(
            "this desktop control adapter cannot present annotations".into(),
        ))
    }

    /// Snapshot the session status.
    fn status(&self) -> Status;

    /// Stop the session with priority over pending actions.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError`] when the session is already terminated or a
    /// stop is already in progress.
    async fn stop(&self) -> Result<(), ControlError>;

    /// Request local resumption of a paused session.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError`] when the session is not paused.
    async fn resume(&self) -> Result<(), ControlError>;
}

/// Failures the desktop MCP tools classify before answering.
#[derive(Debug, thiserror::Error)]
pub enum DesktopToolError {
    /// No control service is installed in the locator.
    #[error(
        "the desktop control service is not available; activate the desktop control plugin first"
    )]
    Unavailable,
    /// The control session refused or failed the request.
    #[error("the desktop control session failed: {0}")]
    Control(#[from] ControlError),
    /// The bounded executor was closed.
    #[error("the desktop request executor is closed")]
    ExecutorClosed,
}

/// Slot holding the desktop control service the MCP server dispatches through.
///
/// Cloning shares the same slot. The host installs the adapter once and clears
/// it on plugin unload; tests build private locators instead of touching the
/// process-wide one.
#[derive(Clone, Default)]
pub struct DesktopControlLocator {
    control: Arc<RwLock<Option<Arc<dyn DesktopControl>>>>,
}

impl fmt::Debug for DesktopControlLocator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopControlLocator")
            .field("installed", &self.is_installed())
            .finish()
    }
}

impl DesktopControlLocator {
    /// Create an empty locator.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Install `control`, returning the service it replaced.
    pub fn install(&self, control: Arc<dyn DesktopControl>) -> Option<Arc<dyn DesktopControl>> {
        self.control.write().replace(control)
    }

    /// Remove the installed service, returning it.
    #[must_use]
    pub fn clear(&self) -> Option<Arc<dyn DesktopControl>> {
        self.control.write().take()
    }

    /// Whether a service is installed.
    #[must_use]
    pub fn is_installed(&self) -> bool {
        self.control.read().is_some()
    }

    /// The installed service.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopToolError::Unavailable`] when nothing is installed.
    pub fn control(&self) -> Result<Arc<dyn DesktopControl>, DesktopToolError> {
        self.control
            .read()
            .clone()
            .ok_or(DesktopToolError::Unavailable)
    }
}

/// Process-wide locator the built-in desktop MCP server reads.
static PROCESS_LOCATOR: LazyLock<DesktopControlLocator> =
    LazyLock::new(DesktopControlLocator::default);

/// The process-wide desktop control locator.
#[must_use]
pub fn process_locator() -> &'static DesktopControlLocator {
    &PROCESS_LOCATOR
}

/// Install the desktop control service used by the built-in server.
///
/// Returns the service it replaced, if any.
pub fn install_control(control: Arc<dyn DesktopControl>) -> Option<Arc<dyn DesktopControl>> {
    PROCESS_LOCATOR.install(control)
}

/// Remove the desktop control service, returning it.
///
/// The host calls this when the desktop control plugin unloads so a stale
/// session is never reachable.
pub fn clear_control() -> Option<Arc<dyn DesktopControl>> {
    PROCESS_LOCATOR.clear()
}

/// MCP server exposing the desktop control session.
#[derive(Clone)]
pub struct DesktopServer {
    tool_router: ToolRouter<Self>,
    locator: DesktopControlLocator,
    ordinary: Arc<Semaphore>,
}

impl fmt::Debug for DesktopServer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopServer")
            .field("locator", &self.locator)
            .finish_non_exhaustive()
    }
}

impl Default for DesktopServer {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_router(router = tool_router)]
impl DesktopServer {
    /// Build the server over the process-wide locator.
    #[must_use]
    pub fn new() -> Self {
        Self::with_locator(process_locator().clone())
    }

    /// Build the server over `locator`.
    ///
    /// The host passes the locator its control adapter was installed in; tests
    /// pass a private one.
    #[must_use]
    pub fn with_locator(locator: DesktopControlLocator) -> Self {
        Self {
            tool_router: Self::tool_router(),
            locator,
            ordinary: Arc::new(Semaphore::new(MAX_CONCURRENT_DESKTOP_CALLS)),
        }
    }

    /// Acquire one bounded-executor permit and resolve the control service.
    async fn dispatch(
        &self,
    ) -> Result<(SemaphorePermit<'_>, Arc<dyn DesktopControl>), DesktopToolError> {
        let permit = self
            .ordinary
            .acquire()
            .await
            .map_err(|_| DesktopToolError::ExecutorClosed)?;
        let control = self.locator.control()?;
        Ok((permit, control))
    }

    /// Resolve the control service without touching the bounded executor.
    fn priority(&self) -> Result<Arc<dyn DesktopControl>, DesktopToolError> {
        self.locator.control()
    }

    /// Observe the desktop through the control session.
    #[tool(
        name = "desktop_observe",
        description = "Capture the operator's desktop through the Phoenix desktop control session. Returns a sentinel (`obs-<id>`) that desktop_act must carry, plus the capture bounds, monitors, pointer and focused window. Pixels are never returned; recording and file export are separate capabilities."
    )]
    pub async fn desktop_observe(&self) -> CallToolResult {
        let (_permit, control) = match self.dispatch().await {
            Ok(dispatch) => dispatch,
            Err(error) => return tool_error(&error),
        };
        match control.observe().await {
            Ok(observation) => observation_result(&observation),
            Err(error) => tool_error(&DesktopToolError::Control(error)),
        }
    }

    /// Act on the desktop through the control session.
    ///
    /// # Errors
    ///
    /// Returns an `invalid_params` error when `sentinel` was not issued by
    /// `desktop_observe` or `action` is not a valid desktop action.
    #[tool(
        name = "desktop_act",
        description = "Dispatch one action against the desktop control session, planned from the LAST desktop_observe. The sentinel binds the action to that observation and a stale sentinel is refused. The action is the desktop action contract, tagged by `kind`: move, click, drag, scroll, key, type or wait. Destructive actions are reviewed locally; no tool can confirm a review."
    )]
    pub async fn desktop_act(
        &self,
        params: Parameters<DesktopActParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let observation_id = match parse_sentinel(&params.sentinel) {
            Ok(observation_id) => observation_id,
            Err(message) => return Err(invalid_arguments(message)),
        };
        if let Err(error) = params.action.validate() {
            return Err(invalid_arguments(format!(
                "`action` is not a valid desktop action: {error}"
            )));
        }
        let envelope = Envelope {
            observation_id,
            revision: 0,
        };
        let (_permit, control) = match self.dispatch().await {
            Ok(dispatch) => dispatch,
            Err(error) => return Ok(tool_error(&error)),
        };
        match control.act(envelope, params.action).await {
            Ok(()) => Ok(CallToolResult::structured(json!({
                "sentinel": params.sentinel,
                "dispatched": true,
            }))),
            Err(error) => Ok(tool_error(&DesktopToolError::Control(error))),
        }
    }

    /// Annotate the desktop through the control session.
    ///
    /// # Errors
    ///
    /// Returns an `invalid_params` error when the batch carries more than
    /// `MAX_ANNOTATION_SHAPES` shapes or a label longer than
    /// `MAX_ANNOTATION_TEXT_CHARS` characters.
    #[tool(
        name = "desktop_annotate",
        description = "Draw annotation shapes (circle, box, arrow, label) on the desktop HUD; an empty shape list clears them. At most 64 shapes and 256 characters per label. Annotations are display only: frames are never captured or recorded."
    )]
    pub async fn desktop_annotate(
        &self,
        params: Parameters<DesktopAnnotateParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let shapes = params.0.shapes;
        if let Err(message) = validate_annotation(&shapes) {
            return Err(invalid_arguments(message));
        }
        let count = shapes.len();
        let (_permit, control) = match self.dispatch().await {
            Ok(dispatch) => dispatch,
            Err(error) => return Ok(tool_error(&error)),
        };
        match control.annotate(shapes).await {
            Ok(()) => Ok(CallToolResult::structured(json!({ "shapes": count }))),
            Err(error) => Ok(tool_error(&DesktopToolError::Control(error))),
        }
    }

    /// Report the session status.
    #[tool(
        name = "session_status",
        description = "Report the desktop control session state, revision and pending review id. This never waits behind pending observe, act or annotate calls."
    )]
    pub async fn session_status(&self) -> CallToolResult {
        match self.priority() {
            Ok(control) => status_result(control.status()),
            Err(error) => tool_error(&error),
        }
    }

    /// Stop the session.
    #[tool(
        name = "session_stop",
        description = "Stop the desktop control session: release held input and terminate. Processed with priority even while a desktop_act is pending. A terminated session answers with its final status."
    )]
    pub async fn session_stop(&self) -> CallToolResult {
        let control = match self.priority() {
            Ok(control) => control,
            Err(error) => return tool_error(&error),
        };
        let status = control.status();
        if status.state.is_terminal() {
            return status_result(status);
        }
        match control.stop().await {
            Ok(()) => status_result(control.status()),
            Err(error) => tool_error(&DesktopToolError::Control(error)),
        }
    }

    /// Resume a paused session.
    #[tool(
        name = "session_resume",
        description = "Request local resumption of a paused desktop control session. A review in progress cannot be cleared from here; only the local HUD can confirm or cancel it."
    )]
    pub async fn session_resume(&self) -> CallToolResult {
        let (_permit, control) = match self.dispatch().await {
            Ok(dispatch) => dispatch,
            Err(error) => return tool_error(&error),
        };
        match control.resume().await {
            Ok(()) => status_result(control.status()),
            Err(error) => tool_error(&DesktopToolError::Control(error)),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for DesktopServer {
    fn get_info(&self) -> ServerConfig {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "phoenix-desktop",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "Desktop control for the Phoenix operator. Observe, act, and read or change the \
                 session through the single desktop owner. Destructive actions are reviewed \
                 locally and no tool here can confirm a review. session_stop is processed with \
                 priority even while another call is pending."
                    .to_string(),
            )
    }

    fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + MaybeSendFuture + '_ {
        std::future::ready(crate::servers::list_tools_for_router(
            &self.tool_router,
            request.as_ref(),
            &context,
        ))
    }
}

/// Parameters of `desktop_act`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesktopActParams {
    /// Sentinel of the observation this action was planned against.
    pub sentinel: String,
    /// One action of the desktop action contract, tagged by `kind`.
    #[schemars(with = "std::collections::BTreeMap<String, serde_json::Value>")]
    pub action: Action,
}

/// Parameters of `desktop_annotate`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesktopAnnotateParams {
    /// Shapes to draw; an empty list clears the annotations.
    #[schemars(schema_with = "annotation_shapes_schema")]
    pub shapes: Vec<OverlayShape>,
}

/// Longest label text accepted by `desktop_annotate`, in characters.
///
/// Mirrors the bound of the desktop control tool: this crate cannot depend on
/// the control plugin, so the shared contract value is repeated here.
const MAX_ANNOTATION_TEXT_CHARS: usize = 256;

/// Most shapes accepted in one `desktop_annotate` batch.
///
/// Mirrors the bound of the desktop control tool (see
/// [`MAX_ANNOTATION_TEXT_CHARS`]).
const MAX_ANNOTATION_SHAPES: usize = 64;

/// Advertised schema of one annotation batch.
///
/// [`OverlayShape`] is a contract type without a `JsonSchema` implementation,
/// so the tool advertises the tagged shape the desktop control tool documents
/// instead of introducing a parallel Rust type.
fn annotation_shapes_schema(_generator: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": "array",
        "maxItems": MAX_ANNOTATION_SHAPES,
        "description": "Shapes to draw; an empty list clears the annotations",
        "items": {
            "oneOf": [
                {"type": "object", "properties": {"kind": {"const": "circle"}, "center": {"type": "object", "properties": {"x": {"type": "number"}, "y": {"type": "number"}}, "required": ["x", "y"], "additionalProperties": false}, "radius_px": {"type": "number"}}, "required": ["kind", "center", "radius_px"], "additionalProperties": false},
                {"type": "object", "properties": {"kind": {"const": "box"}, "bounds": {"type": "object", "properties": {"x": {"type": "integer"}, "y": {"type": "integer"}, "width": {"type": "integer", "minimum": 0}, "height": {"type": "integer", "minimum": 0}}, "required": ["x", "y", "width", "height"], "additionalProperties": false}}, "required": ["kind", "bounds"], "additionalProperties": false},
                {"type": "object", "properties": {"kind": {"const": "arrow"}, "from": {"type": "object", "properties": {"x": {"type": "number"}, "y": {"type": "number"}}, "required": ["x", "y"], "additionalProperties": false}, "to": {"type": "object", "properties": {"x": {"type": "number"}, "y": {"type": "number"}}, "required": ["x", "y"], "additionalProperties": false}}, "required": ["kind", "from", "to"], "additionalProperties": false},
                {"type": "object", "properties": {"kind": {"const": "label"}, "at": {"type": "object", "properties": {"x": {"type": "number"}, "y": {"type": "number"}}, "required": ["x", "y"], "additionalProperties": false}, "text": {"type": "string", "maxLength": MAX_ANNOTATION_TEXT_CHARS}}, "required": ["kind", "at", "text"], "additionalProperties": false}
            ]
        }
    })
}

/// Check one annotation batch against the HUD bounds.
fn validate_annotation(shapes: &[OverlayShape]) -> Result<(), String> {
    if shapes.len() > MAX_ANNOTATION_SHAPES {
        return Err(format!(
            "at most {MAX_ANNOTATION_SHAPES} annotation shapes fit one batch (got {})",
            shapes.len()
        ));
    }
    for (index, shape) in shapes.iter().enumerate() {
        if let OverlayShape::Label { text, .. } = shape {
            let chars = text.chars().count();
            if chars > MAX_ANNOTATION_TEXT_CHARS {
                return Err(format!(
                    "annotation {index} label text is {chars} characters; at most \
                     {MAX_ANNOTATION_TEXT_CHARS} are allowed"
                ));
            }
        }
    }
    Ok(())
}

/// Format the sentinel of one observation.
fn sentinel(id: ObservationId) -> String {
    let number = id.0;
    format!("{SENTINEL_PREFIX}{number}")
}

/// Parse a sentinel back into the observation it names.
fn parse_sentinel(value: &str) -> Result<ObservationId, String> {
    let digits = value.trim().strip_prefix(SENTINEL_PREFIX).ok_or_else(|| {
        format!(
            "`sentinel` `{value}` was not issued by desktop_observe; call desktop_observe again"
        )
    })?;
    let id = digits.parse::<u64>().map_err(|_| {
        format!(
            "`sentinel` `{value}` was not issued by desktop_observe; call desktop_observe again"
        )
    })?;
    Ok(ObservationId(id))
}

/// Sanitized observation view: descriptors only, never frame pixels.
fn observation_view(observation: &Observation) -> serde_json::Value {
    json!({
        "sentinel": sentinel(observation.id),
        "id": observation.id.0,
        "at_ms": observation.at_ms,
        "bounds": observation.bounds,
        "monitors": observation.monitors,
        "pointer": observation.pointer,
        "active_window": observation.active_window,
    })
}

/// Result of `desktop_observe`.
fn observation_result(observation: &Observation) -> CallToolResult {
    CallToolResult::structured(observation_view(observation))
}

/// Result of a session tool.
fn status_result(status: Status) -> CallToolResult {
    CallToolResult::structured(json!({
        "state": status.state,
        "revision": status.revision,
        "review_id": status.review_id,
    }))
}

/// A malformed-argument protocol error.
fn invalid_arguments(message: String) -> ErrorData {
    ErrorData::new(ErrorCode::INVALID_PARAMS, message, None)
}

/// Render a dispatch failure as a typed tool-level error result.
fn tool_error(error: &DesktopToolError) -> CallToolResult {
    let kind = match error {
        DesktopToolError::Unavailable => "unavailable",
        DesktopToolError::Control(_) => "control",
        DesktopToolError::ExecutorClosed => "executor_closed",
    };
    CallToolResult::structured_error(json!({
        "error": kind,
        "message": error.to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::Duration;

    use anyhow::{anyhow, Result};
    use parking_lot::Mutex;
    use phoenix_desktop_types::{
        Action, ControlError, Envelope, NormPoint, Observation, ObservationId, OverlayShape, Rect,
        SessionState, Status,
    };
    use rmcp::{
        model::{CallToolRequestParams, CallToolResponse, ErrorCode, JsonObject},
        service::RunningService,
        RoleClient, ServiceError, ServiceExt,
    };
    use serde_json::json;
    use tokio::sync::watch;
    use tokio::task::JoinHandle;

    use super::{
        DesktopControl, DesktopControlLocator, DesktopServer, DesktopToolError,
        MAX_ANNOTATION_SHAPES, MAX_ANNOTATION_TEXT_CHARS,
    };

    /// Longest a test waits for an answer that must not be blocked.
    const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

    /// Control double whose `act` blocks until `stop` was called and then
    /// until the test releases it, and which records every annotation batch.
    struct ScriptedControl {
        act_started: watch::Sender<bool>,
        stop_called: watch::Sender<bool>,
        release_act: watch::Sender<bool>,
        annotations: Mutex<Vec<Vec<OverlayShape>>>,
        status: Mutex<Status>,
    }

    impl std::fmt::Debug for ScriptedControl {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter
                .debug_struct("ScriptedControl")
                .field("status", &self.status_value())
                .finish_non_exhaustive()
        }
    }

    impl ScriptedControl {
        fn new() -> Self {
            let (act_started, _) = watch::channel(false);
            let (stop_called, _) = watch::channel(false);
            let (release_act, _) = watch::channel(false);
            Self {
                act_started,
                stop_called,
                release_act,
                annotations: Mutex::new(Vec::new()),
                status: Mutex::new(Status {
                    state: SessionState::Active,
                    revision: 1,
                    review_id: None,
                }),
            }
        }

        fn status_value(&self) -> Status {
            *self.status.lock()
        }

        async fn wait_for(
            receiver: &mut watch::Receiver<bool>,
            what: &str,
        ) -> Result<(), ControlError> {
            receiver
                .wait_for(|value| *value)
                .await
                .map(|_| ())
                .map_err(|_| ControlError::InvalidRequest(format!("{what} watcher was dropped")))
        }
    }

    #[async_trait::async_trait]
    impl DesktopControl for ScriptedControl {
        async fn observe(&self) -> Result<Observation, ControlError> {
            Ok(Observation {
                id: ObservationId(1),
                at_ms: 0,
                monitors: Vec::new(),
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 100,
                    height: 100,
                },
                frame: None,
                pointer: None,
                active_window: None,
            })
        }

        async fn act(&self, _envelope: Envelope, _action: Action) -> Result<(), ControlError> {
            self.act_started.send_replace(true);
            Self::wait_for(&mut self.stop_called.subscribe(), "stop").await?;
            Self::wait_for(&mut self.release_act.subscribe(), "release").await
        }

        async fn annotate(&self, shapes: Vec<OverlayShape>) -> Result<(), ControlError> {
            self.annotations.lock().push(shapes);
            Ok(())
        }

        fn status(&self) -> Status {
            self.status_value()
        }

        async fn stop(&self) -> Result<(), ControlError> {
            self.stop_called.send_replace(true);
            let mut status = self.status_value();
            status.transition(SessionState::Terminated)?;
            *self.status.lock() = status;
            Ok(())
        }

        async fn resume(&self) -> Result<(), ControlError> {
            let mut status = self.status_value();
            status.transition(SessionState::Active)?;
            *self.status.lock() = status;
            Ok(())
        }
    }

    /// A connected client and the server task behind it.
    struct Harness {
        client: RunningService<RoleClient, ()>,
        server: JoinHandle<Result<()>>,
    }

    /// Serve `server` over an in-memory duplex and connect a client to it.
    async fn connect(server: DesktopServer) -> Result<Harness> {
        let (server_io, client_io) = tokio::io::duplex(16 * 1024);
        let server_task = tokio::spawn(async move {
            let running = server.serve(server_io).await?;
            running.waiting().await?;
            Ok(())
        });
        let client = ().serve(client_io).await?;
        Ok(Harness {
            client,
            server: server_task,
        })
    }

    /// Close the client and join the server task.
    async fn shut_down(harness: Harness) -> Result<()> {
        harness.client.cancel().await?;
        harness.server.await??;
        Ok(())
    }

    /// A locator with one scripted control installed.
    fn scripted() -> (DesktopControlLocator, Arc<ScriptedControl>) {
        let control = Arc::new(ScriptedControl::new());
        let locator = DesktopControlLocator::new();
        locator.install(control.clone());
        (locator, control)
    }

    /// A `desktop_act` argument object carrying `sentinel` and `action`.
    fn act_arguments(sentinel: &str, action: &serde_json::Value) -> Result<JsonObject> {
        json!({ "sentinel": sentinel, "action": action })
            .as_object()
            .cloned()
            .ok_or_else(|| anyhow!("the act arguments are not an object"))
    }

    /// A `desktop_annotate` argument object carrying `shapes`.
    fn annotate_arguments(shapes: &[OverlayShape]) -> Result<JsonObject> {
        json!({ "shapes": shapes })
            .as_object()
            .cloned()
            .ok_or_else(|| anyhow!("the annotate arguments are not an object"))
    }

    #[tokio::test]
    async fn tools_list_contains_exactly_the_advertised_desktop_tools() -> Result<()> {
        let (locator, _control) = scripted();
        let harness = connect(DesktopServer::with_locator(locator)).await?;
        let listed = harness.client.peer().list_tools(None).await?;
        let names: BTreeSet<&str> = listed.tools.iter().map(|tool| tool.name.as_ref()).collect();
        assert_eq!(
            names,
            BTreeSet::from([
                "desktop_act",
                "desktop_annotate",
                "desktop_observe",
                "session_resume",
                "session_status",
                "session_stop",
            ]),
            "the desktop server must advertise exactly its six tools"
        );
        shut_down(harness).await
    }

    #[tokio::test]
    async fn a_call_without_the_control_service_is_a_clear_error() -> Result<()> {
        let harness = connect(DesktopServer::with_locator(DesktopControlLocator::new())).await?;
        let answer = harness
            .client
            .peer()
            .call_tool_once(CallToolRequestParams::new("session_status"))
            .await?;
        let CallToolResponse::Complete(result) = answer else {
            return Err(anyhow!("expected a complete tool result, got {answer:?}"));
        };
        assert_eq!(result.is_error, Some(true));
        let text = result
            .content
            .first()
            .ok_or_else(|| anyhow!("the error result carries no content"))?
            .as_text()
            .ok_or_else(|| anyhow!("the error result is not text"))?;
        assert!(
            text.text
                .contains("desktop control service is not available"),
            "the error must name the missing service: {}",
            text.text
        );
        shut_down(harness).await
    }

    #[tokio::test]
    async fn session_stop_is_answered_while_desktop_act_is_pending() -> Result<()> {
        let (locator, control) = scripted();
        let harness = connect(DesktopServer::with_locator(locator)).await?;
        let peer = harness.client.peer().clone();

        let act_peer = peer.clone();
        let act_arguments = act_arguments("obs-1", &json!({"kind": "wait", "ms": 60_000}))?;
        let act = tokio::spawn(async move {
            act_peer
                .call_tool_once(
                    CallToolRequestParams::new("desktop_act").with_arguments(act_arguments),
                )
                .await
        });
        // Wait until the act handler is parked inside the control service.
        tokio::time::timeout(
            ANSWER_TIMEOUT,
            control.act_started.subscribe().wait_for(|value| *value),
        )
        .await??;

        // The stop must be answered although the act still holds a permit.
        let stopped = tokio::time::timeout(
            ANSWER_TIMEOUT,
            peer.call_tool_once(CallToolRequestParams::new("session_stop")),
        )
        .await
        .map_err(|_| anyhow!("session_stop was stalled behind the pending desktop_act"))??;
        let CallToolResponse::Complete(stopped) = stopped else {
            return Err(anyhow!("expected a complete stop result"));
        };
        assert_eq!(stopped.is_error, Some(false));
        assert!(
            !act.is_finished(),
            "the act must still be pending when the stop is answered"
        );

        // Status is answered out-of-band too and reflects the stop.
        let status = peer
            .call_tool_once(CallToolRequestParams::new("session_status"))
            .await?;
        let CallToolResponse::Complete(status) = status else {
            return Err(anyhow!("expected a complete status result"));
        };
        let structured = status
            .structured_content
            .ok_or_else(|| anyhow!("session_status returned no structured content"))?;
        assert_eq!(structured["state"], json!("terminated"));

        // Release the act and let both calls finish.
        control.release_act.send_replace(true);
        let act = act.await??;
        assert!(matches!(act, CallToolResponse::Complete(_)));
        shut_down(harness).await
    }

    #[test]
    fn the_locator_install_is_idempotent_and_clearable() {
        let locator = DesktopControlLocator::new();
        assert!(!locator.is_installed());
        assert!(matches!(
            locator.control(),
            Err(DesktopToolError::Unavailable)
        ));

        let first = Arc::new(ScriptedControl::new());
        assert!(locator.install(first).is_none());
        assert!(locator.is_installed());

        let second = Arc::new(ScriptedControl::new());
        assert!(
            locator.install(second).is_some(),
            "a second install must replace the first adapter"
        );

        assert!(locator.clear().is_some());
        assert!(!locator.is_installed());
        assert!(matches!(
            locator.control(),
            Err(DesktopToolError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn malformed_act_arguments_are_typed_errors() -> Result<()> {
        let (locator, _control) = scripted();
        let harness = connect(DesktopServer::with_locator(locator)).await?;
        let peer = harness.client.peer().clone();

        for (arguments, expected) in [
            (
                act_arguments("not-a-sentinel", &json!({"kind": "wait", "ms": 1}))?,
                "sentinel",
            ),
            (
                act_arguments(
                    "obs-1",
                    &json!({"kind": "click", "target": {"point": {"x": 2.0, "y": 0.5}},
                           "button": "left", "count": 1}),
                )?,
                "action",
            ),
        ] {
            let answer = peer
                .call_tool_once(CallToolRequestParams::new("desktop_act").with_arguments(arguments))
                .await;
            let error = match answer {
                Err(ServiceError::McpError(error)) => error,
                other => return Err(anyhow!("expected an invalid-params error, got {other:?}")),
            };
            assert_eq!(error.code, ErrorCode::INVALID_PARAMS);
            assert!(
                error.message.contains(expected),
                "the error must name `{expected}`: {}",
                error.message
            );
        }
        shut_down(harness).await
    }

    #[tokio::test]
    async fn annotation_batches_beyond_the_hud_bounds_are_refused_before_the_adapter() -> Result<()>
    {
        let (locator, control) = scripted();
        let harness = connect(DesktopServer::with_locator(locator)).await?;
        let peer = harness.client.peer().clone();

        let at = NormPoint { x: 0.5, y: 0.5 };
        let too_many = vec![
            OverlayShape::Circle {
                center: at,
                radius_px: 1.0,
            };
            MAX_ANNOTATION_SHAPES + 1
        ];
        let too_long = vec![OverlayShape::Label {
            at,
            text: "x".repeat(MAX_ANNOTATION_TEXT_CHARS + 1),
        }];
        for (shapes, expected) in [
            (
                too_many,
                format!(
                    "at most {MAX_ANNOTATION_SHAPES} annotation shapes fit one batch (got {})",
                    MAX_ANNOTATION_SHAPES + 1
                ),
            ),
            (
                too_long,
                format!(
                    "annotation 0 label text is {} characters; at most \
                     {MAX_ANNOTATION_TEXT_CHARS} are allowed",
                    MAX_ANNOTATION_TEXT_CHARS + 1
                ),
            ),
        ] {
            let answer = peer
                .call_tool_once(
                    CallToolRequestParams::new("desktop_annotate")
                        .with_arguments(annotate_arguments(&shapes)?),
                )
                .await;
            let error = match answer {
                Err(ServiceError::McpError(error)) => error,
                other => return Err(anyhow!("expected an invalid-params error, got {other:?}")),
            };
            assert_eq!(error.code, ErrorCode::INVALID_PARAMS);
            assert_eq!(error.message, expected);
        }
        assert!(
            control.annotations.lock().is_empty(),
            "a refused batch must never reach the adapter"
        );
        shut_down(harness).await
    }

    #[tokio::test]
    async fn annotation_batches_reach_the_adapter_once_and_an_empty_batch_clears() -> Result<()> {
        let (locator, control) = scripted();
        let harness = connect(DesktopServer::with_locator(locator)).await?;
        let peer = harness.client.peer().clone();

        let shapes = vec![
            OverlayShape::Circle {
                center: NormPoint { x: 0.25, y: 0.5 },
                radius_px: 12.0,
            },
            OverlayShape::Label {
                at: NormPoint { x: 0.5, y: 0.5 },
                text: "look here".into(),
            },
        ];
        for (batch, expected_count) in [(shapes.clone(), 2), (Vec::new(), 0)] {
            let answer = peer
                .call_tool_once(
                    CallToolRequestParams::new("desktop_annotate")
                        .with_arguments(annotate_arguments(&batch)?),
                )
                .await?;
            let CallToolResponse::Complete(result) = answer else {
                return Err(anyhow!("expected a complete tool result, got {answer:?}"));
            };
            assert_eq!(result.is_error, Some(false));
            let structured = result
                .structured_content
                .ok_or_else(|| anyhow!("desktop_annotate returned no structured content"))?;
            assert_eq!(structured["shapes"], json!(expected_count));
        }

        {
            let recorded = control.annotations.lock();
            assert_eq!(
                recorded.len(),
                2,
                "each batch must reach the adapter exactly once"
            );
            assert_eq!(recorded.first(), Some(&shapes));
            assert_eq!(
                recorded.get(1).map(Vec::len),
                Some(0),
                "an empty batch is a clear and must still reach the adapter"
            );
        }
        shut_down(harness).await
    }
}
