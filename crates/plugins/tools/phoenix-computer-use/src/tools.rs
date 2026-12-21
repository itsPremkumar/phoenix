//! The `computer_observe` / `computer_act` tool specs and tools.
//!
//! These are the only surface the model sees. `computer_observe` accepts
//! `app`/`window`/`include_screenshot`; `computer_act` accepts the typed
//! [`ComputerAction`] verbs and nothing else.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolCapability, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::PhoenixTool;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::backend::{DesktopBackend, Observation};
use crate::plugin::PLUGIN_ID;
use crate::policy::{ComputerAction, Target};
use crate::ComputerUseSettings;

/// The `computer_observe` arguments: exactly app, window and screenshot.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObserveArguments {
    pub app: String,
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub include_screenshot: bool,
}

/// The tool deadline: the backend deadline plus room for the process round
/// trip, kept inside the host's accepted range.
fn tool_timeout_ms(settings: &ComputerUseSettings) -> u64 {
    settings
        .per_action_deadline_ms
        .saturating_add(1_000)
        .clamp(1, 600_000)
}

/// The tool output bound: one screenshot worth of base64 plus tree room,
/// clamped to the host's accepted maximum.
fn tool_output_bytes(settings: &ComputerUseSettings) -> usize {
    settings
        .max_screenshot_bytes
        .saturating_mul(4)
        .div_ceil(3)
        .saturating_add(64 * 1024)
        .clamp(1, 4 * 1024 * 1024)
}

/// The `computer_observe` spec.
#[must_use]
pub fn observe_spec(settings: &ComputerUseSettings) -> ToolSpec {
    ToolSpec::new(
        "computer_observe",
        "Observe one desktop window: its accessibility tree and, when asked, a bounded screenshot. \
         Use the element indices in the tree with computer_act.",
        json!({
            "type": "object",
            "properties": {
                "app": {
                    "type": "string",
                    "description": "App name, executable name, or path to observe."
                },
                "window": {
                    "type": "string",
                    "description": "Window title, z-order index, or id:<number>. Defaults to the app's key window."
                },
                "include_screenshot": {
                    "type": "boolean",
                    "default": false,
                    "description": "Attach a screenshot bounded by the configured byte limit."
                }
            },
            "required": ["app"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(tool_timeout_ms(settings))
    .with_max_output_bytes(tool_output_bytes(settings))
    .with_categories(&["computer_use", "desktop"])
    .with_capabilities(&[ToolCapability::new("computer_observe")])
    .with_source(ToolSource::Plugin {
        plugin: PLUGIN_ID.to_owned(),
    })
    .with_idempotent(true)
}

/// The `computer_act` spec.
#[must_use]
pub fn act_spec(settings: &ComputerUseSettings) -> ToolSpec {
    ToolSpec::new(
        "computer_act",
        "Perform one typed action on a desktop window. Target elements by the index from \
         computer_observe; password fields are refused.",
        json!({
            "type": "object",
            "properties": {
                "app": {"type": "string", "description": "App name, executable name, or path."},
                "window": {"type": "string", "description": "Window title, z-order index, or id:<number>."},
                "action": {
                    "type": "string",
                    "enum": ["click", "type", "key", "scroll", "drag", "set_value", "invoke_action", "focus"],
                    "description": "The typed verb to perform."
                },
                "element": {"type": "integer", "minimum": 0, "description": "Element index from computer_observe."},
                "x": {"type": "integer", "description": "Logical screen x for a point click."},
                "y": {"type": "integer", "description": "Logical screen y for a point click."},
                "button": {"type": "string", "enum": ["left", "right", "middle", "back", "forward"], "default": "left"},
                "count": {"type": "integer", "minimum": 1, "maximum": 3, "default": 1},
                "text": {"type": "string", "description": "Text to type."},
                "keys": {"type": "string", "description": "Key combination such as ctrl+s."},
                "dx": {"type": "integer", "description": "Horizontal wheel steps."},
                "dy": {"type": "integer", "description": "Vertical wheel steps."},
                "direction": {"type": "string", "enum": ["up", "down", "left", "right"]},
                "amount": {"type": "integer", "minimum": 1, "description": "Wheel steps with direction."},
                "path": {
                    "type": "array",
                    "minItems": 2,
                    "items": {
                        "type": "object",
                        "properties": {"x": {"type": "integer"}, "y": {"type": "integer"}},
                        "required": ["x", "y"],
                        "additionalProperties": false
                    },
                    "description": "Drag points in order."
                },
                "value": {"type": "string", "description": "New value for set_value."},
                "name": {"type": "string", "description": "Accessibility action name for invoke_action."}
            },
            "required": ["app", "action"],
            "additionalProperties": false
        }),
        RiskLevel::Mutating,
    )
    .with_timeout_ms(tool_timeout_ms(settings))
    .with_max_output_bytes(tool_output_bytes(settings))
    .with_categories(&["computer_use", "desktop"])
    .with_capabilities(&[ToolCapability::new("computer_act")])
    .with_source(ToolSource::Plugin {
        plugin: PLUGIN_ID.to_owned(),
    })
}

fn window_suffix(window: Option<&str>) -> String {
    window.map_or_else(String::new, |window| format!(" window `{window}`"))
}

fn observation_summary(observation: &Observation) -> String {
    let screenshot = match (&observation.screenshot, &observation.screenshot_note) {
        (Some(shot), _) => format!(
            "; screenshot {}x{}",
            shot.width.unwrap_or(0),
            shot.height.unwrap_or(0)
        ),
        (None, Some(note)) => format!("; {note}"),
        (None, None) => String::new(),
    };
    format!(
        "Observed `{}`{}: {} tree nodes kept{}.\n{}",
        observation.app,
        window_suffix(observation.window.as_deref()),
        observation.tree.nodes,
        screenshot,
        observation.tree.text,
    )
}

/// The `computer_observe` tool.
#[derive(Debug)]
pub struct ComputerObserveTool {
    backend: Arc<dyn DesktopBackend>,
    spec: ToolSpec,
}

impl ComputerObserveTool {
    #[must_use]
    pub fn new(backend: Arc<dyn DesktopBackend>, settings: &ComputerUseSettings) -> Self {
        Self {
            backend,
            spec: observe_spec(settings),
        }
    }
}

#[async_trait]
impl PhoenixTool for ComputerObserveTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let arguments: ObserveArguments = match serde_json::from_value(arguments.clone()) {
            Ok(arguments) => arguments,
            Err(error) => return ToolOutput::error(format!("invalid_arguments: {error}")),
        };
        let target = Target {
            app: arguments.app,
            window: arguments.window,
            include_screenshot: arguments.include_screenshot,
        };
        let backend = Arc::clone(&self.backend);
        let outcome = tokio::task::spawn_blocking(move || backend.observe(&target)).await;
        match outcome {
            Ok(Ok(observation)) => match serde_json::to_value(&observation) {
                Ok(structured) => ToolOutput::ok(observation_summary(&observation))
                    .with_structured(structured)
                    .truncate_to(self.spec.max_output_bytes),
                Err(error) => ToolOutput::error(format!("internal_error: {error}")),
            },
            Ok(Err(error)) => ToolOutput::error(format!("{}: {error}", error.code())),
            Err(join) => ToolOutput::error(format!("internal_error: observe task failed: {join}")),
        }
    }
}

/// The `computer_act` tool.
#[derive(Debug)]
pub struct ComputerActTool {
    backend: Arc<dyn DesktopBackend>,
    spec: ToolSpec,
}

impl ComputerActTool {
    #[must_use]
    pub fn new(backend: Arc<dyn DesktopBackend>, settings: &ComputerUseSettings) -> Self {
        Self {
            backend,
            spec: act_spec(settings),
        }
    }
}

#[async_trait]
impl PhoenixTool for ComputerActTool {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action: ComputerAction = match serde_json::from_value(arguments.clone()) {
            Ok(action) => action,
            Err(error) => return ToolOutput::error(format!("invalid_arguments: {error}")),
        };
        let backend = Arc::clone(&self.backend);
        let outcome = tokio::task::spawn_blocking(move || backend.act(&action)).await;
        match outcome {
            Ok(Ok(result)) => match serde_json::to_value(&result) {
                Ok(structured) => {
                    ToolOutput::ok(format!("`{}` on `{}` succeeded", result.action, result.app))
                        .with_structured(structured)
                        .truncate_to(self.spec.max_output_bytes)
                }
                Err(error) => ToolOutput::error(format!("internal_error: {error}")),
            },
            Ok(Err(error)) => ToolOutput::error(format!("{}: {error}", error.code())),
            Err(join) => ToolOutput::error(format!("internal_error: act task failed: {join}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::fake::FakeBackend;
    use crate::policy::ActionPolicy;
    use crate::session::Limits;
    use phoenix_plugin_sdk::PhoenixTool;

    fn settings() -> ComputerUseSettings {
        ComputerUseSettings {
            enabled: true,
            allowlist: vec!["notepad.exe".into()],
            ..ComputerUseSettings::default()
        }
    }

    fn fake_backend() -> Arc<dyn DesktopBackend> {
        Arc::new(FakeBackend::new(
            ActionPolicy::new(vec!["notepad.exe".into()], 10),
            Limits::default(),
        ))
    }

    #[test]
    fn the_observe_spec_has_only_app_window_and_screenshot() {
        let spec = observe_spec(&settings());
        assert_eq!(spec.name, "computer_observe");
        let properties = spec.input_schema["properties"].as_object().unwrap();
        let mut names: Vec<&str> = properties.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["app", "include_screenshot", "window"]);
        assert!(properties.get("action").is_none());
        assert_eq!(spec.input_schema["required"], json!(["app"]));
        assert_eq!(spec.input_schema["additionalProperties"], json!(false));
    }

    #[test]
    fn the_act_spec_accepts_only_the_typed_verbs() {
        let spec = act_spec(&settings());
        assert_eq!(spec.name, "computer_act");
        assert_eq!(
            spec.input_schema["properties"]["action"]["enum"],
            json!([
                "click",
                "type",
                "key",
                "scroll",
                "drag",
                "set_value",
                "invoke_action",
                "focus"
            ])
        );
    }

    #[test]
    fn the_specs_are_plugin_sourced_and_carry_the_configured_limits() {
        let settings = ComputerUseSettings {
            per_action_deadline_ms: 2_000,
            max_screenshot_bytes: 1_000,
            ..settings()
        };
        let observe = observe_spec(&settings);
        assert_eq!(observe.timeout_ms, 3_000);
        assert_eq!(
            observe.source,
            ToolSource::Plugin {
                plugin: PLUGIN_ID.to_owned()
            }
        );
        assert!(observe.max_output_bytes >= 1_000);
        assert_eq!(act_spec(&settings).timeout_ms, 3_000);
    }

    #[tokio::test]
    async fn the_observe_tool_returns_the_bounded_observation() {
        let tool = ComputerObserveTool::new(fake_backend(), &settings());
        let output = tool
            .execute(&json!({"app": "notepad.exe", "include_screenshot": false}))
            .await;
        assert!(!output.is_error, "{}", output.content);
        assert!(output.content.contains("Observed `notepad.exe`"));
        assert!(output.structured.is_some());
    }

    #[tokio::test]
    async fn the_observe_tool_refuses_an_unknown_argument() {
        let tool = ComputerObserveTool::new(fake_backend(), &settings());
        let output = tool
            .execute(&json!({"app": "notepad.exe", "action": "click"}))
            .await;
        assert!(output.is_error);
        assert!(output.content.starts_with("invalid_arguments"));
    }

    #[tokio::test]
    async fn the_act_tool_reports_policy_denials_typed() {
        let tool = ComputerActTool::new(fake_backend(), &settings());
        let output = tool
            .execute(&json!({"app": "explorer.exe", "action": "focus", "element": 1}))
            .await;
        assert!(output.is_error);
        assert!(output.content.starts_with("policy_denied"));
    }

    #[tokio::test]
    async fn the_act_tool_refuses_an_unknown_verb() {
        let tool = ComputerActTool::new(fake_backend(), &settings());
        let output = tool
            .execute(&json!({"app": "notepad.exe", "action": "launch_missiles"}))
            .await;
        assert!(output.is_error);
        assert!(output.content.starts_with("invalid_arguments"));
    }
}
