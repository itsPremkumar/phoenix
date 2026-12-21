//! Desktop tool family over the control session.
//!
//! `computer_observe` and `computer_act` keep the specs copied verbatim from
//! `phoenix-tools` (the current home of the computer tool family) so
//! operator-visible behavior does not change while the backend moves here; the
//! session tools and `desktop_annotate` are new and specified here first. This
//! crate is the temporary single source of every desktop tool spec until
//! `phoenix-tools` forwards to this plugin, at which point the integration lead
//! reconciles the duplicate spec source.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_desktop_types::{
    Accessibility, Action, DesktopError, Envelope, MouseButton, Observation, ObservationId,
    ObservedElement, OverlayShape, SessionState, Status, Target, WindowInfo,
};
use phoenix_plugin_sdk::PhoenixTool;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::owner::{ControlHandle, ElementBinding, IssuedElement, IssuedSnapshot};
use crate::plugin::PLUGIN_ID;
use crate::records::RecordsHealth;
use crate::{MAX_ANNOTATION_SHAPES, MAX_ANNOTATION_TEXT_CHARS};

/// Prefix of the sentinel `computer_observe` issues.
///
/// The sentinel is `obs-<observation id>`; `computer_act` parses the id back
/// into an [`ObservationId`] and puts it in its [`Envelope`].
const SENTINEL_PREFIX: &str = "obs-";

/// Format the sentinel of one observation.
fn sentinel(id: ObservationId) -> String {
    format!("{SENTINEL_PREFIX}{}", id.0)
}

/// Parse a sentinel back into the observation it names.
fn parse_sentinel(sentinel: &str) -> Option<ObservationId> {
    let digits = sentinel.trim().strip_prefix(SENTINEL_PREFIX)?;
    match digits.parse::<u64>() {
        Ok(id) => Some(ObservationId(id)),
        Err(_) => None,
    }
}

/// The focused window title, or an empty string when none is reported.
fn active_window_title(observation: &Observation) -> &str {
    observation
        .active_window
        .as_ref()
        .map_or("", |window| window.title.as_str())
}

/// One element `computer_observe` issues, with the window it belongs to.
pub(crate) type ListedElement = (WindowInfo, ObservedElement);

/// Enumerate the element list `computer_observe` issues.
///
/// Today the list is one element per top-level window, mirroring
/// `phoenix-computer`; it is the single authority for both the issued sentinel
/// and the re-identification of a carried element index.
pub(crate) fn list_elements(
    accessibility: &dyn Accessibility,
) -> Result<Vec<ListedElement>, DesktopError> {
    let windows = accessibility.windows()?;
    Ok(windows
        .into_iter()
        .enumerate()
        .map(|(index, window)| {
            let element = ObservedElement {
                index,
                role: "window".into(),
                label: window.title.clone(),
                actionable: true,
            };
            (window, element)
        })
        .collect())
}

/// Why a carried element index no longer names the issued element.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
enum IdentityRefusal {
    /// The issued observation never listed that index.
    #[error("element {index} was not part of the issued observation; call computer_observe again")]
    NotIssued {
        /// The carried index.
        index: usize,
    },
    /// The fresh tree is shorter than the carried index.
    #[error(
        "element {index} is gone from the fresh accessibility tree; call computer_observe again"
    )]
    Gone {
        /// The carried index.
        index: usize,
    },
    /// Another element sits at the index now.
    #[error(
        "element {index} changed since the observation was issued: {detail}; \
         call computer_observe again"
    )]
    Changed {
        /// The carried index.
        index: usize,
        /// The issued and fresh identities, for the message.
        detail: String,
    },
    /// The accessibility backend failed.
    #[error("the accessibility tree could not be read: {0}")]
    Unavailable(String),
}

/// Re-identify `index` in the fresh accessibility tree.
///
/// The issued element at `index` must still be the same element: same owning
/// window title and bounds, role and label. A changed list, a substituted
/// element, a reused index with another label or a same-title window at
/// another position is refused; an unchanged target proceeds.
///
/// The resolved window identity is returned so the owner executes against it
/// instead of looking the index up a second time.
fn resolve_element(
    issued: &IssuedSnapshot,
    index: usize,
    accessibility: &dyn Accessibility,
) -> Result<ElementBinding, IdentityRefusal> {
    let issued_element = issued
        .elements
        .iter()
        .find(|element| element.index == index)
        .ok_or(IdentityRefusal::NotIssued { index })?;
    let fresh = list_elements(accessibility)
        .map_err(|error| IdentityRefusal::Unavailable(error.to_string()))?;
    let Some((window, element)) = fresh.get(index) else {
        return Err(IdentityRefusal::Gone { index });
    };
    let identity = (
        element.role.as_str(),
        element.label.as_str(),
        window.title.as_str(),
        window.bounds,
    );
    let issued_identity = (
        issued_element.role.as_str(),
        issued_element.label.as_str(),
        issued_element.window.as_str(),
        issued_element.window_bounds,
    );
    if identity != issued_identity {
        return Err(IdentityRefusal::Changed {
            index,
            detail: format!(
                "was {} `{}` in window `{}` at {:?}, now {} `{}` in window `{}` at {:?}",
                issued_element.role,
                issued_element.label,
                issued_element.window,
                issued_element.window_bounds,
                element.role,
                element.label,
                window.title,
                window.bounds,
            ),
        });
    }
    let index = u32::try_from(index).map_err(|_| IdentityRefusal::NotIssued { index })?;
    Ok(ElementBinding::new(
        index,
        window.clone(),
        element.role.clone(),
        element.label.clone(),
    ))
}

/// Mirror of `phoenix-computer`'s observation element shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct LegacyElement {
    index: usize,
    role: String,
    label: String,
    actionable: bool,
}

/// `computer_observe`: capture the desktop and list its windows.
pub struct ComputerObserveTool {
    control: ControlHandle,
    accessibility: Arc<dyn Accessibility>,
}

impl std::fmt::Debug for ComputerObserveTool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComputerObserveTool")
            .finish_non_exhaustive()
    }
}

impl ComputerObserveTool {
    /// Build the tool over one control session.
    #[must_use]
    pub fn new(control: ControlHandle, accessibility: Arc<dyn Accessibility>) -> Self {
        Self {
            control,
            accessibility,
        }
    }
}

#[async_trait]
impl PhoenixTool for ComputerObserveTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        computer_observe_spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let screenshot_requested = arguments
            .get("screenshot")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if screenshot_requested {
            return ToolOutput::error(
                "screenshot capture is not available through the desktop control adapter yet",
            );
        }
        let observation = match self.control.capture().await {
            Ok(observation) => observation,
            Err(error) => {
                return ToolOutput::error(format!("the desktop could not be observed: {error}"));
            }
        };
        let (listed, note) = match list_elements(self.accessibility.as_ref()) {
            Ok(listed) => (listed, None),
            Err(error) => (
                Vec::new(),
                Some(format!("accessibility unavailable: {error}")),
            ),
        };
        // Bind the sentinel to the element identities it was issued for; an
        // empty list still binds the token so every element act is refused.
        self.control.issue_snapshot(IssuedSnapshot {
            observation_id: observation.id,
            elements: listed
                .iter()
                .map(|(window, element)| IssuedElement {
                    index: element.index,
                    role: element.role.clone(),
                    label: element.label.clone(),
                    window: window.title.clone(),
                    window_bounds: window.bounds,
                })
                .collect(),
        });
        let elements: BTreeMap<usize, LegacyElement> = listed
            .into_iter()
            .map(|(_, element)| {
                (
                    element.index,
                    LegacyElement {
                        index: element.index,
                        role: element.role,
                        label: element.label,
                        actionable: element.actionable,
                    },
                )
            })
            .collect();
        let mut lines = vec![
            format!("window: {}", active_window_title(&observation)),
            format!("sentinel: {}", sentinel(observation.id)),
            format!("elements ({}):", elements.len()),
        ];
        lines.extend(
            elements.values().map(|element| {
                format!("  [{}] {}: {}", element.index, element.role, element.label)
            }),
        );
        if let Some(note) = note {
            lines.push(note);
        }
        let rendered = lines.join("\n");
        ToolOutput::ok(rendered).with_structured(json!({
            "sentinel": sentinel(observation.id),
            "at": observation.at_ms,
            "window": active_window_title(&observation),
            "elements": elements,
        }))
    }
}

/// Mirror of `phoenix-computer`'s element action wire shape.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ElementAction {
    Hover { index: usize },
    Click { index: usize },
    RightClick { index: usize },
    Focus { index: usize },
    PasteClipboard { index: usize },
    Scroll { index: usize, notches: i32 },
}

impl ElementAction {
    /// The element index the action names.
    fn index(&self) -> usize {
        match self {
            Self::Hover { index }
            | Self::Click { index }
            | Self::RightClick { index }
            | Self::Focus { index }
            | Self::PasteClipboard { index }
            | Self::Scroll { index, .. } => *index,
        }
    }

    /// The legacy wire name of the action.
    fn as_str(&self) -> &'static str {
        match self {
            Self::Hover { .. } => "hover",
            Self::Click { .. } => "click",
            Self::RightClick { .. } => "right_click",
            Self::Focus { .. } => "focus",
            Self::PasteClipboard { .. } => "paste_clipboard",
            Self::Scroll { .. } => "scroll",
        }
    }
}

/// Why an element action cannot be dispatched.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
enum DispatchRefusal {
    /// Clipboard paste belongs to the operator and is never read here.
    #[error("paste_clipboard is refused: the desktop control adapter never reads the operator's clipboard")]
    PasteClipboard,
    /// The element index cannot address the driver.
    #[error("element index {0} does not fit the driver's element address space")]
    IndexTooLarge(usize),
}

/// One legacy action mapped onto a driver action.
#[derive(Debug, Clone, PartialEq)]
struct MappedAction {
    action: Action,
    summary: String,
}

/// Map a legacy element action onto the driver's action vocabulary.
fn map_action(action: &ElementAction) -> Result<MappedAction, DispatchRefusal> {
    let index = u32::try_from(action.index())
        .map_err(|_| DispatchRefusal::IndexTooLarge(action.index()))?;
    let target = Target::Element(index);
    let (action, summary) = match action {
        ElementAction::Hover { .. } => (Action::Move { to: target }, "hover"),
        ElementAction::Click { .. } => (
            Action::Click {
                target,
                button: MouseButton::Left,
                count: 1,
            },
            "click",
        ),
        ElementAction::RightClick { .. } => (
            Action::Click {
                target,
                button: MouseButton::Right,
                count: 1,
            },
            "right_click",
        ),
        // The legacy focus focuses the window and clicks it.
        ElementAction::Focus { .. } => (
            Action::Click {
                target,
                button: MouseButton::Left,
                count: 1,
            },
            "focus",
        ),
        ElementAction::Scroll { notches, .. } => (
            Action::Scroll {
                target,
                notches: *notches,
            },
            "scroll",
        ),
        ElementAction::PasteClipboard { .. } => return Err(DispatchRefusal::PasteClipboard),
    };
    Ok(MappedAction {
        action,
        summary: format!("{summary} on element {index}"),
    })
}

/// `computer_act`: dispatch one element action against the last observation.
#[derive(Clone)]
pub struct ComputerActTool {
    control: ControlHandle,
    accessibility: Arc<dyn Accessibility>,
}

impl std::fmt::Debug for ComputerActTool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComputerActTool")
            .finish_non_exhaustive()
    }
}

impl ComputerActTool {
    /// Build the tool over one control session and its accessibility backend.
    #[must_use]
    pub fn new(control: ControlHandle, accessibility: Arc<dyn Accessibility>) -> Self {
        Self {
            control,
            accessibility,
        }
    }
}

#[async_trait]
impl PhoenixTool for ComputerActTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        computer_act_spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let Some(sentinel) = arguments
            .get("sentinel")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|sentinel| !sentinel.is_empty())
        else {
            return ToolOutput::error(
                "`sentinel` must name the observation this action was planned against",
            );
        };
        let Some(observation_id) = parse_sentinel(sentinel) else {
            return ToolOutput::error(format!(
                "`sentinel` `{sentinel}` was not issued by computer_observe; call computer_observe again"
            ));
        };
        let Some(action_value) = arguments.get("action") else {
            return ToolOutput::error("`action` must name one element action");
        };
        let action: ElementAction = match serde_json::from_value(action_value.clone()) {
            Ok(action) => action,
            Err(error) => {
                return ToolOutput::error(format!(
                    "`action` is not a valid element action: {error}"
                ));
            }
        };
        // Consume the issued snapshot first: one act per observation, even
        // when the act is refused below.
        let Some(issued) = self.control.take_issued(observation_id) else {
            return ToolOutput::error(format!(
                "the sentinel `{sentinel}` is stale: it was not issued by computer_observe for \
                 the current observation, or it was already used; call computer_observe again"
            ));
        };
        let binding = match resolve_element(&issued, action.index(), self.accessibility.as_ref()) {
            Ok(binding) => binding,
            Err(refusal) => return ToolOutput::error(refusal.to_string()),
        };
        let mapped = match map_action(&action) {
            Ok(mapped) => mapped,
            Err(refusal) => return ToolOutput::error(refusal.to_string()),
        };
        let envelope = Envelope {
            observation_id,
            revision: 0,
        };
        match self.control.submit_bound(envelope, mapped.action, binding) {
            Ok(()) => ToolOutput::ok(format!("done: {}", mapped.summary)).with_structured(json!({
                "sentinel": sentinel,
                "action": action.as_str(),
                "element": action.index(),
            })),
            Err(error) => ToolOutput::error(format!(
                "refused: {error}; call computer_observe again if the screen changed"
            )),
        }
    }
}

/// The wire name of one session state, matching its serde form.
fn state_name(state: SessionState) -> &'static str {
    match state {
        SessionState::Idle => "idle",
        SessionState::Active => "active",
        SessionState::Paused => "paused",
        SessionState::Reviewing => "reviewing",
        SessionState::Editing => "editing",
        SessionState::Terminated => "terminated",
    }
}

/// Structured snapshot of one session status.
fn status_value(status: &Status) -> Value {
    json!({
        "state": status.state,
        "revision": status.revision,
        "review_id": status.review_id,
    })
}

/// Human-readable record sink state.
fn records_text(health: &RecordsHealth) -> String {
    match health {
        RecordsHealth::Disabled => "disabled (no desktop record repository is registered)".into(),
        RecordsHealth::Healthy => "healthy".into(),
        RecordsHealth::Failed { message } => format!("failed: {message}"),
    }
}

/// Structured record sink state.
fn records_value(health: &RecordsHealth) -> Value {
    match health {
        RecordsHealth::Disabled => json!({"state": "disabled"}),
        RecordsHealth::Healthy => json!({"state": "healthy"}),
        RecordsHealth::Failed { message } => json!({"state": "failed", "message": message}),
    }
}

/// `computer_session_status`: report the session state and record health.
pub struct ComputerSessionStatusTool {
    control: ControlHandle,
}

impl std::fmt::Debug for ComputerSessionStatusTool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComputerSessionStatusTool")
            .finish_non_exhaustive()
    }
}

impl ComputerSessionStatusTool {
    /// Build the tool over one control session.
    #[must_use]
    pub fn new(control: ControlHandle) -> Self {
        Self { control }
    }
}

#[async_trait]
impl PhoenixTool for ComputerSessionStatusTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        computer_session_status_spec()
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        let status = self.control.status();
        let records = self.control.records_status();
        let review = status
            .review_id
            .map_or_else(|| "none".to_owned(), |review_id| review_id.to_string());
        let rendered = format!(
            "state: {}\nrevision: {}\nreview: {review}\nrecords: {}",
            state_name(status.state),
            status.revision,
            records_text(&records),
        );
        ToolOutput::ok(rendered).with_structured(json!({
            "state": status.state,
            "revision": status.revision,
            "review_id": status.review_id,
            "records": records_value(&records),
        }))
    }
}

/// `computer_session_stop`: terminate the session and report the final status.
pub struct ComputerSessionStopTool {
    control: ControlHandle,
}

impl std::fmt::Debug for ComputerSessionStopTool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComputerSessionStopTool")
            .finish_non_exhaustive()
    }
}

impl ComputerSessionStopTool {
    /// Build the tool over one control session.
    #[must_use]
    pub fn new(control: ControlHandle) -> Self {
        Self { control }
    }

    /// Report the terminal status as a successful stop.
    fn terminal(status: &Status) -> ToolOutput {
        ToolOutput::ok(format!(
            "the desktop session is {}",
            state_name(status.state)
        ))
        .with_structured(status_value(status))
    }
}

#[async_trait]
impl PhoenixTool for ComputerSessionStopTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        computer_session_stop_spec()
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        let before = self.control.status();
        if before.state.is_terminal() {
            return Self::terminal(&before);
        }
        let result = self.control.stop().await;
        let after = self.control.status();
        match result {
            // A concurrent stop can win between the check and the request:
            // the terminal status is the same answer either way.
            Err(error) if !after.state.is_terminal() => {
                ToolOutput::error(format!("the desktop session could not be stopped: {error}"))
            }
            _ => Self::terminal(&after),
        }
    }
}

/// `computer_session_resume`: request local resumption of a paused session.
pub struct ComputerSessionResumeTool {
    control: ControlHandle,
}

impl std::fmt::Debug for ComputerSessionResumeTool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComputerSessionResumeTool")
            .finish_non_exhaustive()
    }
}

impl ComputerSessionResumeTool {
    /// Build the tool over one control session.
    #[must_use]
    pub fn new(control: ControlHandle) -> Self {
        Self { control }
    }
}

#[async_trait]
impl PhoenixTool for ComputerSessionResumeTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        computer_session_resume_spec()
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        let status = self.control.status();
        if status.state == SessionState::Reviewing {
            let review = status.review_id.map_or_else(
                || "a pending review".to_owned(),
                |review_id| format!("review {review_id}"),
            );
            return ToolOutput::error(format!(
                "the desktop session is waiting for {review}; only the local HUD can confirm \
                 or cancel it - a resume request cannot clear a review"
            ));
        }
        match self.control.resume().await {
            Ok(()) => {
                let after = self.control.status();
                ToolOutput::ok(format!(
                    "the desktop session resumed: {}",
                    state_name(after.state)
                ))
                .with_structured(status_value(&after))
            }
            Err(error) => {
                ToolOutput::error(format!("the desktop session could not resume: {error}"))
            }
        }
    }
}

/// Input of `desktop_annotate`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DesktopAnnotateInput {
    /// Shapes to draw; an empty list clears the annotations.
    shapes: Vec<OverlayShape>,
    /// Optional session the caller believes it addresses.
    #[serde(default)]
    session: Option<String>,
}

/// Why an annotation batch is refused before it reaches the session.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
enum AnnotateRefusal {
    /// The batch carries more shapes than one HUD presentation accepts.
    #[error("at most {max} annotation shapes fit one batch (got {got})")]
    TooManyShapes {
        /// Batch bound.
        max: usize,
        /// Shapes in the refused batch.
        got: usize,
    },
    /// One label carries more text than the HUD accepts.
    #[error("annotation {index} label text is {chars} characters; at most {max} are allowed")]
    LabelTooLong {
        /// Position of the shape in the batch.
        index: usize,
        /// Characters in the label.
        chars: usize,
        /// Text bound.
        max: usize,
    },
    /// The batch names another session.
    #[error("the annotation names session `{named}` but this session is `{current}`")]
    ForeignSession {
        /// Session the caller named.
        named: String,
        /// Session this tool drives.
        current: String,
    },
}

/// Check one annotation batch against the session and the HUD bounds.
fn validate_annotation(
    input: &DesktopAnnotateInput,
    session_id: &str,
) -> Result<(), AnnotateRefusal> {
    if let Some(named) = &input.session {
        if named != session_id {
            return Err(AnnotateRefusal::ForeignSession {
                named: named.clone(),
                current: session_id.to_owned(),
            });
        }
    }
    if input.shapes.len() > MAX_ANNOTATION_SHAPES {
        return Err(AnnotateRefusal::TooManyShapes {
            max: MAX_ANNOTATION_SHAPES,
            got: input.shapes.len(),
        });
    }
    for (index, shape) in input.shapes.iter().enumerate() {
        if let OverlayShape::Label { text, .. } = shape {
            let chars = text.chars().count();
            if chars > MAX_ANNOTATION_TEXT_CHARS {
                return Err(AnnotateRefusal::LabelTooLong {
                    index,
                    chars,
                    max: MAX_ANNOTATION_TEXT_CHARS,
                });
            }
        }
    }
    Ok(())
}

/// `desktop_annotate`: draw annotation shapes on the HUD or clear them.
pub struct DesktopAnnotateTool {
    control: ControlHandle,
}

impl std::fmt::Debug for DesktopAnnotateTool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DesktopAnnotateTool")
            .finish_non_exhaustive()
    }
}

impl DesktopAnnotateTool {
    /// Build the tool over one control session.
    #[must_use]
    pub fn new(control: ControlHandle) -> Self {
        Self { control }
    }
}

#[async_trait]
impl PhoenixTool for DesktopAnnotateTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        desktop_annotate_spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let input: DesktopAnnotateInput = match serde_json::from_value(arguments.clone()) {
            Ok(input) => input,
            Err(error) => {
                return ToolOutput::error(format!("invalid desktop_annotate input: {error}"));
            }
        };
        if let Err(refusal) = validate_annotation(&input, self.control.session_id()) {
            return ToolOutput::error(refusal.to_string());
        }
        let count = input.shapes.len();
        match self.control.annotate(input.shapes).await {
            Ok(()) => {
                let content = if count == 0 {
                    "annotations cleared".to_owned()
                } else {
                    format!("annotated {count} shapes")
                };
                ToolOutput::ok(content).with_structured(json!({ "shapes": count }))
            }
            Err(error) => ToolOutput::error(format!(
                "the desktop annotations were not presented: {error}"
            )),
        }
    }
}

/// `computer_observe` spec, copied verbatim from `phoenix-tools`.
fn computer_observe_spec() -> ToolSpec {
    ToolSpec::new(
        "computer_observe",
        "Observe the operator's desktop: one numbered element per visible window, with a sentinel that changes on every capture. A later computer_act must carry that sentinel and name an element by index — never by coordinate, selector, key or typed text. Set screenshot=true to also save a full-desktop BMP (view it with vision_analyze) under .phoenix/outputs/.",
        json!({
            "type": "object",
            "properties": {
                "screenshot": {"type": "boolean", "description": "Also save a full-desktop screenshot as BMP", "default": false}
            },
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(20_000)
    .with_max_output_bytes(64 * 1024)
    .with_categories(&["computer"])
}

/// `computer_act` spec, copied verbatim from `phoenix-tools`.
fn computer_act_spec() -> ToolSpec {
    ToolSpec::new(
        "computer_act",
        "Act on the operator's desktop by naming a semantic element from the LAST computer_observe. The action is resolved against a FRESH observation at dispatch time: a stale sentinel, an element that is gone, or a window outside the allowlist is refused. Actions: click, right_click, hover, focus, scroll (notches), paste_clipboard (the operator's clipboard, only if enabled). There is deliberately no type-text and no raw-key action.",
        json!({
            "type": "object",
            "properties": {
                "sentinel": {"type": "string", "description": "The sentinel of the observation this action was planned against"},
                "action": {
                    "type": "object",
                    "oneOf": [
                        {"type": "object", "properties": {"kind": {"const": "click"}, "index": {"type": "integer", "minimum": 0}}, "required": ["kind", "index"], "additionalProperties": false},
                        {"type": "object", "properties": {"kind": {"const": "right_click"}, "index": {"type": "integer", "minimum": 0}}, "required": ["kind", "index"], "additionalProperties": false},
                        {"type": "object", "properties": {"kind": {"const": "hover"}, "index": {"type": "integer", "minimum": 0}}, "required": ["kind", "index"], "additionalProperties": false},
                        {"type": "object", "properties": {"kind": {"const": "focus"}, "index": {"type": "integer", "minimum": 0}}, "required": ["kind", "index"], "additionalProperties": false},
                        {"type": "object", "properties": {"kind": {"const": "scroll"}, "index": {"type": "integer", "minimum": 0}, "notches": {"type": "integer", "minimum": -20, "maximum": 20}}, "required": ["kind", "index", "notches"], "additionalProperties": false},
                        {"type": "object", "properties": {"kind": {"const": "paste_clipboard"}, "index": {"type": "integer", "minimum": 0}}, "required": ["kind", "index"], "additionalProperties": false}
                    ]
                }
            },
            "required": ["sentinel", "action"],
            "additionalProperties": false
        }),
        RiskLevel::Privileged,
    )
    .with_timeout_ms(15_000)
    .with_max_output_bytes(8 * 1024)
    .with_categories(&["computer"])
}

/// `computer_session_status` spec.
///
/// This crate is the temporary source of the desktop tool family until
/// `phoenix-tools` forwards to this plugin.
fn computer_session_status_spec() -> ToolSpec {
    ToolSpec::new(
        "computer_session_status",
        "Report the desktop control session: lifecycle state, revision, pending review id and whether durable records reach the store.",
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(5_000)
    .with_max_output_bytes(4 * 1024)
    .with_categories(&["computer"])
}

/// `computer_session_stop` spec.
fn computer_session_stop_spec() -> ToolSpec {
    ToolSpec::new(
        "computer_session_stop",
        "Stop the desktop control session: held keys and buttons are released in reverse press order and the session terminates. Stopping an already terminated session reports its terminal status without error.",
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }),
        RiskLevel::Destructive,
    )
    .with_timeout_ms(10_000)
    .with_max_output_bytes(4 * 1024)
    .with_categories(&["computer"])
}

/// `computer_session_resume` spec.
fn computer_session_resume_spec() -> ToolSpec {
    ToolSpec::new(
        "computer_session_resume",
        "Request local resumption of a paused desktop session. A session waiting for review cannot be resumed: only the local HUD can confirm or cancel the review.",
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }),
        RiskLevel::Mutating,
    )
    .with_timeout_ms(5_000)
    .with_max_output_bytes(4 * 1024)
    .with_categories(&["computer"])
}

/// `desktop_annotate` spec.
fn desktop_annotate_spec() -> ToolSpec {
    ToolSpec::new(
        "desktop_annotate",
        "Draw annotation shapes (circle, box, arrow, label) on the desktop HUD; an empty shape list clears them. Annotations are display only: frames are never captured or recorded.",
        json!({
            "type": "object",
            "properties": {
                "shapes": {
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
                },
                "session": {"type": "string", "description": "Optional session id; a different session is refused"}
            },
            "required": ["shapes"],
            "additionalProperties": false
        }),
        RiskLevel::Mutating,
    )
    .with_timeout_ms(10_000)
    .with_max_output_bytes(8 * 1024)
    .with_categories(&["computer"])
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phoenix_core::ToolOutput;
    use phoenix_desktop_types::testing::{FakeAccessibility, FakeDriver, FakeHud};
    use phoenix_desktop_types::{
        Accessibility, Action, ConfirmPolicy, Envelope, HudEvent, MouseButton, NormPoint,
        OverlayShape, Primitive, Rect, SafetyPolicy, SessionState, WindowInfo,
    };
    use phoenix_plugin_sdk::PhoenixTool;
    use serde_json::{json, Value};

    use super::{
        computer_act_spec, computer_observe_spec, computer_session_resume_spec,
        computer_session_status_spec, computer_session_stop_spec, desktop_annotate_spec,
        ComputerActTool, ComputerObserveTool, ComputerSessionResumeTool, ComputerSessionStatusTool,
        ComputerSessionStopTool, DesktopAnnotateTool,
    };
    use crate::owner::{ControlHandle, Owner};
    use crate::plugin::NoReviewHud;
    use crate::support::{settle, ScriptedAccessibility};
    use crate::MAX_ANNOTATION_TEXT_CHARS;

    fn bounds(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn window(title: &str, bounds: Rect) -> WindowInfo {
        WindowInfo {
            title: title.into(),
            bounds,
            focused: false,
        }
    }

    fn tools(
        driver: Arc<FakeDriver>,
        accessibility: Arc<dyn Accessibility>,
    ) -> (ControlHandle, ComputerObserveTool, ComputerActTool) {
        let (control, observe, act, _hud) = tools_with_hud(driver, accessibility);
        (control, observe, act)
    }

    /// Spawn an owner over `accessibility` and keep the fake HUD for assertions.
    fn tools_with_hud(
        driver: Arc<FakeDriver>,
        accessibility: Arc<dyn Accessibility>,
    ) -> (
        ControlHandle,
        ComputerObserveTool,
        ComputerActTool,
        Arc<FakeHud>,
    ) {
        tools_with_policy(driver, accessibility, SafetyPolicy::default())
    }

    /// Spawn an owner with `policy` over `accessibility`.
    fn tools_with_policy(
        driver: Arc<FakeDriver>,
        accessibility: Arc<dyn Accessibility>,
        policy: SafetyPolicy,
    ) -> (
        ControlHandle,
        ComputerObserveTool,
        ComputerActTool,
        Arc<FakeHud>,
    ) {
        let hud = Arc::new(FakeHud::new());
        let (control, _task) = Owner::new(driver, hud.clone(), policy)
            .with_accessibility(accessibility.clone())
            .spawn();
        (
            control.clone(),
            ComputerObserveTool::new(control.clone(), accessibility.clone()),
            ComputerActTool::new(control, accessibility),
            hud,
        )
    }

    fn sentinel_of(output: &ToolOutput) -> Result<String, Box<dyn std::error::Error>> {
        let structured = output
            .structured
            .as_ref()
            .ok_or("the observe output carries no structured sentinel")?;
        let sentinel = structured
            .get("sentinel")
            .and_then(Value::as_str)
            .ok_or("the observe output carries no sentinel")?;
        Ok(sentinel.to_owned())
    }

    #[tokio::test]
    async fn observe_lists_windows_as_numbered_elements() -> Result<(), Box<dyn std::error::Error>>
    {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(FakeAccessibility::new().with_windows(vec![
            window("Editor", bounds(0, 0, 800, 600)),
            window("Terminal", bounds(800, 0, 800, 600)),
        ]));
        driver.set_active_window(Some(window("Editor", bounds(0, 0, 800, 600))));
        let (_control, observe, _act) = tools(driver, accessibility);

        let output = observe.execute(&json!({})).await;
        assert!(!output.is_error, "{}", output.content);
        assert!(
            output.content.contains("window: Editor"),
            "{}",
            output.content
        );
        assert!(
            output.content.contains("sentinel: obs-1"),
            "{}",
            output.content
        );
        assert!(
            output.content.contains("[0] window: Editor"),
            "{}",
            output.content
        );
        assert!(
            output.content.contains("[1] window: Terminal"),
            "{}",
            output.content
        );
        let structured = output.structured.ok_or("no structured output")?;
        assert_eq!(
            structured.get("sentinel").and_then(Value::as_str),
            Some("obs-1")
        );
        assert_eq!(
            structured
                .get("elements")
                .and_then(|elements| elements.get("0"))
                .and_then(|element| element.get("label"))
                .and_then(Value::as_str),
            Some("Editor")
        );
        Ok(())
    }

    #[tokio::test]
    async fn act_clicks_the_center_of_the_named_window() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(
            FakeAccessibility::new().with_windows(vec![window("Editor", bounds(0, 0, 800, 600))]),
        );
        let (_control, observe, act) = tools(driver.clone(), accessibility);
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(!output.is_error, "{}", output.content);
        settle().await;
        assert_eq!(
            driver.performed(),
            vec![
                Primitive::PointerMove { x: 400, y: 300 },
                Primitive::Button {
                    button: MouseButton::Left,
                    pressed: true
                },
                Primitive::Button {
                    button: MouseButton::Left,
                    pressed: false
                },
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn act_with_a_stale_sentinel_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(
            FakeAccessibility::new().with_windows(vec![window("Editor", bounds(0, 0, 800, 600))]),
        );
        let (_control, observe, act) = tools(driver, accessibility);
        let stale = sentinel_of(&observe.execute(&json!({})).await)?;
        let _newer = observe.execute(&json!({})).await;

        let output = act
            .execute(&json!({
                "sentinel": stale,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains("stale"), "{}", output.content);
        Ok(())
    }

    #[tokio::test]
    async fn a_reviewed_element_parks_in_reviewing_and_a_second_act_cannot_clear_it(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(
            FakeAccessibility::new()
                .with_windows(vec![window("Delete draft", bounds(0, 0, 800, 600))]),
        );
        // Adapted: the review is forced by policy. A click label no longer
        // embeds the window title, so the window title alone no longer makes
        // the action destructive - which is the point of composing the
        // classification label without it.
        let (control, observe, act, _hud) = tools_with_policy(
            driver.clone(),
            accessibility,
            SafetyPolicy {
                confirm: ConfirmPolicy::Always,
                ..SafetyPolicy::default()
            },
        );
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        let first = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        settle().await;
        assert!(!first.is_error, "{}", first.content);
        assert_eq!(control.status().state, SessionState::Reviewing);
        assert_eq!(driver.performed(), Vec::new());

        // A fresh sentinel does not let a second act clear the review.
        let fresh = sentinel_of(&observe.execute(&json!({})).await)?;
        let second = act
            .execute(&json!({
                "sentinel": fresh,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(second.is_error);
        assert!(second.content.contains("Reviewing"), "{}", second.content);
        assert_eq!(control.status().state, SessionState::Reviewing);
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn paste_clipboard_is_refused_without_reading_the_clipboard(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(
            FakeAccessibility::new().with_windows(vec![window("Editor", bounds(0, 0, 800, 600))]),
        );
        let (_control, observe, act) = tools(driver.clone(), accessibility);
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "paste_clipboard", "index": 0},
            }))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains("clipboard"), "{}", output.content);
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn act_with_a_malformed_sentinel_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(FakeAccessibility::new());
        let (_control, _observe, act) = tools(driver, accessibility);

        let output = act
            .execute(&json!({
                "sentinel": "not-a-sentinel",
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(output.is_error);
        assert!(
            output.content.contains("computer_observe"),
            "{}",
            output.content
        );
        Ok(())
    }

    /// Spawn an owner with a fake HUD and build the session tools.
    fn session_tools(
        driver: Arc<FakeDriver>,
        hud: Arc<FakeHud>,
    ) -> (
        ControlHandle,
        ComputerSessionStatusTool,
        ComputerSessionStopTool,
        ComputerSessionResumeTool,
        DesktopAnnotateTool,
    ) {
        let (control, _task) = Owner::new(driver, hud, SafetyPolicy::default()).spawn();
        (
            control.clone(),
            ComputerSessionStatusTool::new(control.clone()),
            ComputerSessionStopTool::new(control.clone()),
            ComputerSessionResumeTool::new(control.clone()),
            DesktopAnnotateTool::new(control),
        )
    }

    #[tokio::test]
    async fn status_reports_the_session_and_the_record_health(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (_control, status, stop, _resume, _annotate) = session_tools(driver, hud);

        let output = status.execute(&json!({})).await;
        assert!(!output.is_error, "{}", output.content);
        assert!(
            output.content.contains("state: active"),
            "{}",
            output.content
        );
        assert!(
            output.content.contains("records: disabled"),
            "{}",
            output.content
        );
        let structured = output.structured.ok_or("no structured status")?;
        assert_eq!(
            structured.get("state").and_then(Value::as_str),
            Some("active")
        );
        assert_eq!(
            structured
                .get("records")
                .and_then(|records| records.get("state"))
                .and_then(Value::as_str),
            Some("disabled")
        );
        assert_eq!(
            structured.get("review_id"),
            Some(&Value::Null),
            "no review is pending"
        );

        let stopped = stop.execute(&json!({})).await;
        assert!(!stopped.is_error, "{}", stopped.content);
        let output = status.execute(&json!({})).await;
        assert!(
            output.content.contains("state: terminated"),
            "{}",
            output.content
        );
        Ok(())
    }

    #[tokio::test]
    async fn stop_terminates_and_a_second_stop_reports_the_terminal_status(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (control, _status, stop, _resume, _annotate) = session_tools(driver, hud);
        assert_eq!(control.status().state, SessionState::Active);

        let first = stop.execute(&json!({})).await;
        assert!(!first.is_error, "{}", first.content);
        assert_eq!(control.status().state, SessionState::Terminated);

        let second = stop.execute(&json!({})).await;
        assert!(
            !second.is_error,
            "a second stop is a no-op: {}",
            second.content
        );
        assert!(second.content.contains("terminated"), "{}", second.content);
        Ok(())
    }

    #[tokio::test]
    async fn resume_reactivates_a_paused_session() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (control, _status, _stop, resume, _annotate) = session_tools(driver, hud);
        control.pause();
        settle().await;
        assert_eq!(control.status().state, SessionState::Paused);

        let output = resume.execute(&json!({})).await;
        assert!(!output.is_error, "{}", output.content);
        assert_eq!(control.status().state, SessionState::Active);
        Ok(())
    }

    #[tokio::test]
    async fn resume_refuses_while_a_review_is_pending() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (control, _status, _stop, resume, _annotate) = session_tools(driver, hud);
        let observation = control.capture().await?;
        control.submit(
            Envelope {
                observation_id: observation.id,
                revision: 0,
            },
            Action::Type {
                text: "delete draft".into(),
            },
        )?;
        settle().await;
        assert_eq!(control.status().state, SessionState::Reviewing);

        let output = resume.execute(&json!({})).await;
        assert!(output.is_error);
        assert!(output.content.contains("HUD"), "{}", output.content);
        assert_eq!(control.status().state, SessionState::Reviewing);
        Ok(())
    }

    #[tokio::test]
    async fn annotate_presents_shapes_and_clears_them() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (control, _status, _stop, _resume, annotate) = session_tools(driver, hud.clone());
        let _observation = control.capture().await?;

        let shapes = vec![OverlayShape::Label {
            at: NormPoint { x: 0.5, y: 0.5 },
            text: "here".into(),
        }];
        let output = annotate.execute(&json!({ "shapes": shapes.clone() })).await;
        assert!(!output.is_error, "{}", output.content);
        let presented = hud.presented();
        let Some(scene) = presented.last() else {
            return Err("the HUD presented no scene".into());
        };
        assert_eq!(scene.shapes, shapes);

        let output = annotate.execute(&json!({ "shapes": [] })).await;
        assert!(!output.is_error, "{}", output.content);
        let presented = hud.presented();
        let Some(scene) = presented.last() else {
            return Err("the HUD presented no scene".into());
        };
        assert!(
            scene.shapes.is_empty(),
            "an empty batch clears the annotations"
        );
        Ok(())
    }

    #[tokio::test]
    async fn annotate_refuses_when_the_hud_cannot_present() -> Result<(), Box<dyn std::error::Error>>
    {
        let driver = Arc::new(FakeDriver::new());
        let (control, _task) = Owner::new(
            driver,
            Arc::new(NoReviewHud::new()),
            SafetyPolicy::default(),
        )
        .spawn();
        let _observation = control.capture().await?;
        let annotate = DesktopAnnotateTool::new(control);

        let output = annotate
            .execute(&json!({
                "shapes": [{"kind": "label", "at": {"x": 0.5, "y": 0.5}, "text": "hi"}]
            }))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains("HUD"), "{}", output.content);
        Ok(())
    }

    #[tokio::test]
    async fn annotate_refuses_unbounded_text_and_foreign_sessions(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (control, _status, _stop, _resume, annotate) = session_tools(driver, hud);
        let _observation = control.capture().await?;

        let text = "x".repeat(MAX_ANNOTATION_TEXT_CHARS + 1);
        let output = annotate
            .execute(&json!({
                "shapes": [{"kind": "label", "at": {"x": 0.5, "y": 0.5}, "text": text}]
            }))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains("label text"), "{}", output.content);

        let output = annotate
            .execute(&json!({"shapes": [], "session": "another-session"}))
            .await;
        assert!(output.is_error);
        assert!(
            output.content.contains("another-session"),
            "{}",
            output.content
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_unchanged_element_executes_once() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            bounds(0, 0, 800, 600),
        )]));
        let (_control, observe, act) = tools(driver.clone(), accessibility);
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(!output.is_error, "{}", output.content);
        settle().await;
        assert!(
            !driver.performed().is_empty(),
            "the unchanged target executed"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_same_title_element_at_another_position_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            bounds(0, 0, 800, 600),
        )]));
        let (_control, observe, act) = tools(driver.clone(), accessibility.clone());
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        // Same title, role and label - only the bounds moved.
        accessibility.set_windows(vec![window("Editor", bounds(200, 120, 800, 600))]);
        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(output.is_error, "{}", output.content);
        assert!(output.content.contains("changed"), "{}", output.content);
        settle().await;
        assert_eq!(driver.performed(), Vec::new(), "no driver effect");
        Ok(())
    }

    #[tokio::test]
    async fn a_substituted_element_at_the_same_index_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            bounds(0, 0, 800, 600),
        )]));
        let (_control, observe, act) = tools(driver.clone(), accessibility.clone());
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;
        accessibility.set_windows(vec![window("Terminal", bounds(0, 0, 800, 600))]);

        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains("changed"), "{}", output.content);
        settle().await;
        assert_eq!(driver.performed(), Vec::new(), "no driver effect");

        // The refused act consumed the sentinel: a replay cannot succeed.
        let replay = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(replay.is_error);
        assert!(
            replay.content.contains("already used"),
            "{}",
            replay.content
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_reordered_window_list_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![
            window("Editor", bounds(0, 0, 800, 600)),
            window("Terminal", bounds(800, 0, 800, 600)),
        ]));
        let (_control, observe, act) = tools(driver.clone(), accessibility.clone());
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;
        accessibility.set_windows(vec![
            window("Terminal", bounds(800, 0, 800, 600)),
            window("Editor", bounds(0, 0, 800, 600)),
        ]);

        // Index 0 named Editor when issued; it names Terminal now.
        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(output.is_error);
        assert!(
            output.content.contains("Editor") && output.content.contains("Terminal"),
            "{}",
            output.content
        );
        settle().await;
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn a_second_act_with_the_same_sentinel_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            bounds(0, 0, 800, 600),
        )]));
        let (_control, observe, act) = tools(driver.clone(), accessibility);
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        let first = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(!first.is_error, "{}", first.content);
        settle().await;
        let performed = driver.performed().len();

        let second = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(second.is_error, "{}", second.content);
        settle().await;
        assert_eq!(driver.performed().len(), performed, "no second effect");
        Ok(())
    }

    #[tokio::test]
    async fn a_sentinel_from_another_observation_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            bounds(0, 0, 800, 600),
        )]));
        let (control, observe, act) = tools(driver.clone(), accessibility);
        let _issued = observe.execute(&json!({})).await;
        // A later capture is the latest observation, but no sentinel was
        // issued for it.
        let later = control.capture().await?;

        let output = act
            .execute(&json!({
                "sentinel": format!("obs-{}", later.id.0),
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(output.is_error);
        assert!(
            output.content.contains("computer_observe"),
            "{}",
            output.content
        );
        settle().await;
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn an_element_substituted_before_execution_is_refused_without_effect(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            bounds(0, 0, 800, 600),
        )]));
        let (_control, observe, act, hud) = tools_with_hud(driver.clone(), accessibility.clone());
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        // The act resolves Editor and queues it; the tree changes before the
        // owner executes the queued command.
        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(!output.is_error, "{}", output.content);
        accessibility.set_windows(vec![window("Terminal", bounds(0, 0, 800, 600))]);
        settle().await;

        assert_eq!(driver.performed(), Vec::new(), "no driver effect");
        assert!(
            hud.presented()
                .iter()
                .any(|scene| scene.context.status_text.contains("Refused")),
            "the owner presents the refusal"
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_element_substituted_while_reviewing_is_refused_on_confirm(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Delete draft",
            bounds(0, 0, 800, 600),
        )]));
        // Adapted: the review is forced by policy, since a click label no
        // longer embeds the window title (and so is no longer classified
        // destructive by it).
        let (control, observe, act, hud) = tools_with_policy(
            driver.clone(),
            accessibility.clone(),
            SafetyPolicy {
                confirm: ConfirmPolicy::Always,
                ..SafetyPolicy::default()
            },
        );
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(!output.is_error, "{}", output.content);
        settle().await;
        assert_eq!(control.status().state, SessionState::Reviewing);
        let Some(review_id) = control.status().review_id else {
            return Err("the parked review has no id".into());
        };

        accessibility.set_windows(vec![window("Terminal", bounds(0, 0, 800, 600))]);
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;

        assert_eq!(control.status().state, SessionState::Active);
        assert_eq!(driver.performed(), Vec::new(), "no driver effect");
        assert!(
            hud.presented()
                .iter()
                .any(|scene| scene.context.status_text.contains("Refused")),
            "the confirmed action is refused after the identity changed"
        );
        Ok(())
    }

    #[tokio::test]
    async fn the_bound_window_is_used_after_a_reorder() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![
            window("Editor", bounds(0, 0, 800, 600)),
            window("Terminal", bounds(800, 0, 800, 600)),
        ]));
        let (_control, observe, act, _hud) = tools_with_hud(driver.clone(), accessibility.clone());
        let sentinel = sentinel_of(&observe.execute(&json!({})).await)?;

        let output = act
            .execute(&json!({
                "sentinel": sentinel,
                "action": {"kind": "click", "index": 0},
            }))
            .await;
        assert!(!output.is_error, "{}", output.content);
        // Editor (issued at index 0) moves to index 1 before execution.
        accessibility.set_windows(vec![
            window("Terminal", bounds(800, 0, 800, 600)),
            window("Editor", bounds(0, 0, 800, 600)),
        ]);
        settle().await;

        // The click lands on the bound Editor center (400, 300), not on the
        // Terminal now sitting at index 0 (1200, 300).
        assert_eq!(
            driver.performed().first(),
            Some(&Primitive::PointerMove { x: 400, y: 300 })
        );
        assert_eq!(
            driver.performed().len(),
            3,
            "one move plus press and release"
        );
        Ok(())
    }

    #[test]
    fn every_tool_spec_has_a_unique_name() -> Result<(), Box<dyn std::error::Error>> {
        let names = [
            computer_observe_spec().name,
            computer_act_spec().name,
            computer_session_status_spec().name,
            computer_session_stop_spec().name,
            computer_session_resume_spec().name,
            desktop_annotate_spec().name,
        ];
        let unique: std::collections::BTreeSet<&String> = names.iter().collect();
        if unique.len() != names.len() {
            return Err(format!("duplicate tool names: {names:?}").into());
        }
        Ok(())
    }
}
