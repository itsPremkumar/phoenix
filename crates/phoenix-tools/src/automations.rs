//! The `automation_manage` tool: the agent's own view of the scheduler.
//!
//! OpenClaw 2.0 gives the agent an `automations` tool so a repeated request can be promoted
//! into a schedule. This is the Phoenix equivalent: the agent can list, create, show, enable,
//! disable and remove automations, and every action goes through the same
//! [`phoenix_automations::AutomationService`] the CLI and the API use.
//!
//! The tool cannot widen anything. A job's tool allowlist is what the creator stored, and the
//! service validates the payload bounds on every path, so a model cannot create a job that
//! reaches further than the operator's configuration allows.

use std::sync::Arc;

use phoenix_automations::{
    AutomationService, CreateAutomation, DeliveryMode, Payload, Schedule, SessionTarget,
};
use phoenix_plugins::{PhoenixTool, PluginContext};
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

/// Linked extension: the persisted automation scheduler.
pub struct AutomationManageTool {
    service: AutomationService,
}

impl AutomationManageTool {
    pub const ID: &'static str = "phoenix.tools.automations";

    /// Build the tool over the shared store.
    pub fn new(store: phoenix_storage::Store) -> Self {
        Self {
            service: AutomationService::new(Arc::new(store)),
        }
    }
}

/// The tool's schema.
fn automation_manage_spec() -> ToolSpec {
    ToolSpec::new(
        "automation_manage",
        "Manage scheduled automations. Create a recurring or one-shot job that runs a prompt, \
         enqueues a system event, or runs a command; list, show, enable, disable and remove \
         existing jobs. A job is only stored after its schedule and payload validate, and a \
         job that keeps failing is disabled automatically.",
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "create", "show", "enable", "disable", "remove", "runs", "next_check"]
                },
                "id": { "type": "string" },
                "in": {
                    "type": "string",
                    "description": "How long until the next check, as a duration such as 30m"
                },
                "name": { "type": "string" },
                "schedule_kind": {
                    "type": "string",
                    "enum": ["cron", "every", "at"]
                },
                "cron": { "type": "string" },
                "every_seconds": { "type": "integer", "minimum": 1 },
                "at": { "type": "string" },
                "payload_kind": {
                    "type": "string",
                    "enum": ["agent_message", "system_event", "command"]
                },
                "message": { "type": "string" },
                "text": { "type": "string" },
                "argv": { "type": "array", "items": { "type": "string" } },
                "tools": { "type": "array", "items": { "type": "string" } },
                "model": { "type": "string" },
                "session_target": {
                    "type": "string",
                    "enum": ["main", "isolated", "custom"]
                },
                "thread_id": { "type": "string" },
                "keep_after_run": { "type": "boolean" }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
        RiskLevel::Mutating,
    )
    .with_timeout_ms(15_000)
    .with_max_output_bytes(32 * 1024)
    .with_categories(&["automation", "scheduling"])
}

#[async_trait::async_trait]
impl PhoenixTool for AutomationManageTool {
    fn plugin_id(&self) -> &str {
        Self::ID
    }

    fn spec(&self) -> ToolSpec {
        automation_manage_spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let result: Result<Value, String> = match action {
            "list" => self.list().await,
            "create" => self.create(arguments).await,
            "show" => self.show(arguments).await,
            "enable" => self.set_enabled(arguments, true).await,
            "disable" => self.set_enabled(arguments, false).await,
            "remove" => self.remove(arguments).await,
            "runs" => self.runs(arguments).await,
            "next_check" => self.next_check(arguments).await,
            "" => Err("action is required".into()),
            other => Err(format!(
                "unknown action `{other}`; use list, create, show, enable, disable, remove or runs"
            )),
        };
        match result {
            Ok(value) => ToolOutput::ok(value.to_string()).with_structured(value),
            Err(error) => ToolOutput::error(error),
        }
    }
}

impl AutomationManageTool {
    async fn list(&self) -> Result<Value, String> {
        let jobs = self
            .service
            .list(None, true)
            .await
            .map_err(|error| error.to_string())?;
        Ok(json!({
            "data": jobs
                .iter()
                .map(|job| json!({
                    "id": job.id,
                    "name": job.name,
                    "schedule": job.describe_schedule(),
                    "payload_kind": job.payload.kind(),
                    "enabled": job.enabled,
                    "next_run_at": job.state.next_run_at,
                    "last_status": job.state.last_status.map(|status| status.as_str()),
                }))
                .collect::<Vec<_>>()
        }))
    }

    async fn show(&self, arguments: &Value) -> Result<Value, String> {
        let id = required_id(arguments)?;
        let job = self
            .service
            .get(&id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("automation `{id}` was not found"))?;
        Ok(serde_json::to_value(&job).map_err(|error| error.to_string())?)
    }

    async fn create(&self, arguments: &Value) -> Result<Value, String> {
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() {
            return Err("name is required".into());
        }
        let schedule = parse_schedule(arguments)?;
        let payload = parse_payload(arguments)?;
        let session_target = match arguments
            .get("session_target")
            .and_then(Value::as_str)
            .unwrap_or("isolated")
        {
            "main" => SessionTarget::Main,
            "custom" => SessionTarget::Custom {
                name: arguments
                    .get("thread_id")
                    .and_then(Value::as_str)
                    .unwrap_or("automation")
                    .to_string(),
            },
            _ => SessionTarget::Isolated,
        };
        let tools: Vec<String> = arguments
            .get("tools")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let job = self
            .service
            .create(CreateAutomation {
                name,
                schedule,
                payload,
                session_target,
                thread_id: arguments
                    .get("thread_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                tools,
                model: arguments
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                delivery: DeliveryMode::None,
                delivery_url: None,
                keep_after_run: arguments
                    .get("keep_after_run")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                owner_id: None,
                 spec: None,
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(json!({
            "id": job.id,
            "name": job.name,
            "schedule": job.describe_schedule(),
            "next_run_at": job.state.next_run_at,
            "enabled": job.enabled,
        }))
    }

    async fn set_enabled(&self, arguments: &Value, enabled: bool) -> Result<Value, String> {
        let id = required_id(arguments)?;
        let job = self
            .service
            .set_enabled(&id, enabled)
            .await
            .map_err(|error| error.to_string())?;
        Ok(json!({"id": job.id, "enabled": job.enabled}))
    }

    async fn remove(&self, arguments: &Value) -> Result<Value, String> {
        let id = required_id(arguments)?;
        let removed = self
            .service
            .remove(&id)
            .await
            .map_err(|error| error.to_string())?;
        if !removed {
            return Err(format!("automation `{id}` was not found"));
        }
        Ok(json!({"id": id, "removed": true}))
    }

    async fn runs(&self, arguments: &Value) -> Result<Value, String> {
        let id = required_id(arguments)?;
        let runs = self
            .service
            .runs(&id, 20)
            .await
            .map_err(|error| error.to_string())?;
        Ok(json!({
            "data": runs
                .iter()
                .map(|run| json!({
                    "id": run.id,
                    "status": run.status.as_str(),
                    "trigger": run.trigger,
                    "started_at": run.started_at,
                    "duration_ms": run.duration_ms,
                    "error": run.error,
                }))
                .collect::<Vec<_>>()
        }))
    }

    /// Record a proposal for when the running automation should next check.
    ///
    /// The proposal applies to the automation whose turn is running now, and to no other:
    /// a turn that is not an automation cannot pace anything.
    async fn next_check(&self, arguments: &Value) -> Result<Value, String> {
        let Some(current) = phoenix_automations::current_automation() else {
            return Err(
                "a next check can only be proposed from inside an automation's own turn".into(),
            );
        };
        // A named id must be the running automation. A turn may not pace somebody else's job.
        if let Some(id) = arguments.get("id").and_then(Value::as_str) {
            if !id.trim().is_empty() && id.trim() != current {
                return Err(format!(
                    "the running automation is `{current}`; a next check cannot be proposed for another job"
                ));
            }
        }
        let raw = arguments
            .get("in")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let seconds = parse_duration_seconds(raw)
            .ok_or("`in` must be a duration such as 30m, 2h or 1d")?;
        let job = self
            .service
            .propose_next_check(&current, seconds)
            .await
            .map_err(|error| error.to_string())?;
        Ok(json!({
            "id": job.id,
            "next_check_seconds": job.state.next_check_seconds,
            "pacing": job.pacing,
        }))
    }
}

/// Parse a duration such as `30m`, `2h` or `1d` into seconds.
fn parse_duration_seconds(value: &str) -> Option<u64> {
    let trimmed = value.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    let split = trimmed
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(trimmed.len());
    let (number, unit) = trimmed.split_at(split);
    let amount: u64 = number.parse().ok()?;
    if amount == 0 {
        return None;
    }
    match unit {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(amount),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(amount.saturating_mul(60)),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(amount.saturating_mul(3600)),
        "d" | "day" | "days" => Some(amount.saturating_mul(86_400)),
        _ => None,
    }
}

fn required_id(arguments: &Value) -> Result<String, String> {
    let id = arguments
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if id.is_empty() {
        return Err("id is required".into());
    }
    Ok(id)
}

fn parse_schedule(arguments: &Value) -> Result<Schedule, String> {
    let kind = arguments
        .get("schedule_kind")
        .and_then(Value::as_str)
        .unwrap_or("cron");
    let schedule = match kind {
        "cron" => {
            let expr = arguments
                .get("cron")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if expr.is_empty() {
                return Err("cron is required for a cron schedule".into());
            }
            Schedule::cron(&expr)
        }
        "every" => {
            let seconds = arguments
                .get("every_seconds")
                .and_then(Value::as_i64)
                .ok_or("every_seconds is required for an interval schedule")?;
            Schedule::every(
                chrono::Duration::seconds(seconds),
                chrono::Utc::now(),
            )
        }
        "at" => {
            let at = arguments
                .get("at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if at.is_empty() {
                return Err("at is required for a one-shot schedule".into());
            }
            let instant = chrono::DateTime::parse_from_rfc3339(&at)
                .map_err(|_| "at must be an RFC 3339 timestamp".to_string())?
                .with_timezone(&chrono::Utc);
            Schedule::at(instant)
        }
        other => return Err(format!("unknown schedule kind `{other}`")),
    };
    schedule.validate().map_err(|error| error.to_string())?;
    Ok(schedule)
}

fn parse_payload(arguments: &Value) -> Result<Payload, String> {
    let kind = arguments
        .get("payload_kind")
        .and_then(Value::as_str)
        .unwrap_or("agent_message");
    match kind {
        "agent_message" => {
            let message = arguments
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if message.is_empty() {
                return Err("message is required for an agent message payload".into());
            }
            Ok(Payload::AgentMessage {
                message,
                model: arguments
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                timeout_seconds: None,
            })
        }
        "system_event" => {
            let text = arguments
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if text.is_empty() {
                return Err("text is required for a system event payload".into());
            }
            Ok(Payload::SystemEvent { text })
        }
        "command" => {
            let argv: Vec<String> = arguments
                .get("argv")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if argv.is_empty() {
                return Err("argv is required for a command payload".into());
            }
            Ok(Payload::Command {
                argv,
                cwd: None,
                env: Default::default(),
                timeout_seconds: None,
                max_output_bytes: None,
            })
        }
        other => Err(format!("unknown payload kind `{other}`")),
    }
}

/// Register the tool with a plugin host.
pub async fn register(
    context: &PluginContext,
    store: phoenix_storage::Store,
) -> Result<(), String> {
    context
        .register_tool(Arc::new(AutomationManageTool::new(store)))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn tool(dir: &tempfile::TempDir) -> AutomationManageTool {
        let store = phoenix_storage::Store::new(&dir.path().join("automations.db")).unwrap();
        AutomationManageTool::new(store)
    }

    #[tokio::test]
    async fn the_tool_creates_lists_and_removes_an_automation() {
        let dir = tempdir().unwrap();
        let tool = tool(&dir);
        let created = tool
            .execute(&json!({
                "action": "create",
                "name": "Morning brief",
                "schedule_kind": "cron",
                "cron": "0 7 * * *",
                "payload_kind": "agent_message",
                "message": "Summarize the night"
            }))
            .await;
        assert!(!created.is_error, "{}", created.content);
        let id = created
            .structured
            .as_ref()
            .and_then(|value| value.get("id"))
            .and_then(Value::as_str)
            .unwrap()
            .to_string();

        let listed = tool.execute(&json!({"action": "list"})).await;
        assert!(!listed.is_error);
        let items = listed
            .structured
            .as_ref()
            .and_then(|value| value.get("data"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        assert_eq!(items.len(), 1);

        let removed = tool
            .execute(&json!({"action": "remove", "id": id.clone()}))
            .await;
        assert!(!removed.is_error);
        let listed = tool.execute(&json!({"action": "list"})).await;
        let items = listed
            .structured
            .as_ref()
            .and_then(|value| value.get("data"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        assert!(items.is_empty());
    }

    #[tokio::test]
    async fn the_tool_refuses_an_invalid_schedule() {
        let dir = tempdir().unwrap();
        let tool = tool(&dir);
        let result = tool
            .execute(&json!({
                "action": "create",
                "name": "Broken",
                "schedule_kind": "cron",
                "cron": "not a cron",
                "payload_kind": "agent_message",
                "message": "hello"
            }))
            .await;
        assert!(result.is_error);
    }

    #[tokio::test]
    async fn the_tool_refuses_an_unknown_action() {
        let dir = tempdir().unwrap();
        let tool = tool(&dir);
        let result = tool.execute(&json!({"action": "explode"})).await;
        assert!(result.is_error);
    }
}
