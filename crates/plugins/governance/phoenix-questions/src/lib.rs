//! Structured user questions (phoenix.interaction.questions).
//!
//! A tool that needs a human decision calls [QuestionBroker::ask] and awaits the
//! answer. A UI surface resolves the same broker through the service registry,
//! lists pending questions, and answers one by id. Approval prompts are a
//! different seam: this one asks about work, not about permission.
//!
//! Failing closed is deliberate. With no surface connected, or no answer inside
//! the wait budget, the call fails with a message the model can act on instead
//! of blocking forever.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PhoenixToolContext, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::sync::oneshot;

/// The tool name.
pub const ASK_TOOL: &str = "ask_user_question";
/// The broker service name.
pub const QUESTIONS_SERVICE: &str = "questions.broker";
/// Default wait budget.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
/// Smallest and largest option lists a question may offer.
pub const MIN_OPTIONS: usize = 2;
/// Largest option list.
pub const MAX_OPTIONS: usize = 8;

/// One selectable answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    /// User-facing label; also the value the model receives back.
    pub label: String,
    /// Optional help text rendered under the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One question awaiting an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskQuestionRequest {
    /// The question text.
    pub question: String,
    /// Short heading for the card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// The offered choices.
    pub options: Vec<QuestionOption>,
    /// Whether more than one option may be selected.
    #[serde(default)]
    pub multi_select: bool,
    /// Whether the answerer may type an answer that is not one of the options.
    #[serde(default)]
    pub allow_custom: bool,
}

/// What the human decided.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// Selected option labels, in the order the human chose them.
    #[serde(default)]
    pub selected: Vec<String>,
    /// Free-text answer, when the surface accepted one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
}

/// One question as a UI surface sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingQuestion {
    /// Broker id the surface answers with.
    pub id: String,
    /// The question.
    pub request: AskQuestionRequest,
    /// Seconds already spent waiting.
    pub waited_seconds: u64,
}

/// Why a question could not be answered.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QuestionError {
    /// The question was malformed.
    #[error("invalid question: {0}")]
    Invalid(String),
    /// Nobody answered inside the wait budget.
    #[error("no answer within {seconds}s; the user surface may not be connected. Ask again later or continue with an explicit assumption.")]
    Timeout {
        /// The wait budget in seconds.
        seconds: u64,
    },
    /// The question id is unknown, already answered, or was cancelled.
    #[error("question {0} is not pending")]
    Unknown(String),
}

struct Pending {
    request: AskQuestionRequest,
    responder: oneshot::Sender<Answer>,
    opened_at: std::time::Instant,
}

/// The answer broker.
#[derive(Default)]
pub struct QuestionBroker {
    pending: Mutex<HashMap<String, Pending>>,
}

impl std::fmt::Debug for QuestionBroker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("QuestionBroker")
    }
}

impl QuestionBroker {
    /// Build an empty broker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask and wait for an answer.
    pub async fn ask(
        &self,
        request: AskQuestionRequest,
        timeout: Duration,
    ) -> Result<Answer, QuestionError> {
        validate(&request)?;
        let id = uuid::Uuid::new_v4().to_string();
        let (responder, receiver) = oneshot::channel();
        {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            pending.insert(
                id.clone(),
                Pending {
                    request,
                    responder,
                    opened_at: std::time::Instant::now(),
                },
            );
        }
        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(_recv_error)) => {
                self.remove(&id);
                Err(QuestionError::Unknown(id))
            }
            Err(_elapsed) => {
                self.remove(&id);
                Err(QuestionError::Timeout {
                    seconds: timeout.as_secs(),
                })
            }
        }
    }

    /// Answer a pending question.
    pub fn answer(&self, id: &str, answer: Answer) -> Result<(), QuestionError> {
        let pending = {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            pending
                .remove(id)
                .ok_or_else(|| QuestionError::Unknown(id.to_string()))?
        };
        pending
            .responder
            .send(answer)
            .map_err(|_| QuestionError::Unknown(id.to_string()))
    }

    /// Drop a pending question without answering it.
    pub fn cancel(&self, id: &str) -> bool {
        self.remove(id).is_some()
    }

    /// Every question still waiting, oldest first.
    pub fn pending(&self) -> Vec<PendingQuestion> {
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut views: Vec<PendingQuestion> = pending
            .iter()
            .map(|(id, entry)| PendingQuestion {
                id: id.clone(),
                request: entry.request.clone(),
                waited_seconds: entry.opened_at.elapsed().as_secs(),
            })
            .collect();
        views.sort_by_key(|view| std::cmp::Reverse(view.waited_seconds));
        views
    }

    fn remove(&self, id: &str) -> Option<Pending> {
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(id)
    }
}

fn validate(request: &AskQuestionRequest) -> Result<(), QuestionError> {
    if request.question.trim().is_empty() {
        return Err(QuestionError::Invalid("question is empty".into()));
    }
    if request.options.len() < MIN_OPTIONS || request.options.len() > MAX_OPTIONS {
        return Err(QuestionError::Invalid(format!(
            "between {MIN_OPTIONS} and {MAX_OPTIONS} options are required"
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    for option in &request.options {
        let label = option.label.trim();
        if label.is_empty() {
            return Err(QuestionError::Invalid("an option label is empty".into()));
        }
        if !seen.insert(label.to_string()) {
            return Err(QuestionError::Invalid(format!(
                "duplicate option label {label}"
            )));
        }
    }
    if !request.multi_select && request.allow_custom && request.options.len() > MAX_OPTIONS {
        return Err(QuestionError::Invalid("too many options".into()));
    }
    Ok(())
}

/// The model-facing tool.
pub struct AskUserQuestionTool {
    broker: Arc<QuestionBroker>,
}

impl AskUserQuestionTool {
    /// Build the tool over the shared broker.
    pub fn new(broker: Arc<QuestionBroker>) -> Self {
        Self { broker }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            ASK_TOOL,
            "Ask the user a question with a small set of choices and wait for the answer. Use it when a decision only the user can make blocks progress. Do not use it for permission, which the approval flow owns.",
            json!({
                "type": "object",
                "properties": {
                    "question": {"type": "string", "minLength": 1, "maxLength": 1000},
                    "header": {"type": "string", "maxLength": 60},
                    "options": {
                        "type": "array",
                        "minItems": MIN_OPTIONS,
                        "maxItems": MAX_OPTIONS,
                        "items": {
                            "type": "object",
                            "properties": {
                                "label": {"type": "string", "minLength": 1, "maxLength": 120},
                                "description": {"type": "string", "maxLength": 300}
                            },
                            "required": ["label"],
                            "additionalProperties": false
                        }
                    },
                    "multi_select": {"type": "boolean"},
                    "allow_custom": {"type": "boolean"},
                    "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 3600}
                },
                "required": ["question", "options"],
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(600_000)
        .with_max_output_bytes(64 * 1024)
        .with_categories(&["interaction"])
        .with_idempotent(false)
        .with_source(ToolSource::Plugin {
            plugin: QuestionPlugin::ID.to_string(),
        })
    }
}

#[async_trait]
impl PhoenixTool for AskUserQuestionTool {
    fn plugin_id(&self) -> &str {
        QuestionPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        self.execute_with_context(arguments, &PhoenixToolContext::default())
            .await
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        _context: &PhoenixToolContext,
    ) -> ToolOutput {
        let Some(question) = arguments.get("question").and_then(Value::as_str) else {
            return ToolOutput::error("question is required");
        };
        let Some(raw_options) = arguments.get("options").and_then(Value::as_array) else {
            return ToolOutput::error("options must be an array");
        };
        let mut options = Vec::with_capacity(raw_options.len());
        for raw in raw_options {
            let Some(label) = raw.get("label").and_then(Value::as_str) else {
                return ToolOutput::error("every option needs a label");
            };
            options.push(QuestionOption {
                label: label.to_string(),
                description: raw
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            });
        }
        let request = AskQuestionRequest {
            question: question.to_string(),
            header: arguments
                .get("header")
                .and_then(Value::as_str)
                .map(str::to_string),
            options,
            multi_select: arguments
                .get("multi_select")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            allow_custom: arguments
                .get("allow_custom")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        let timeout = arguments
            .get("timeout_seconds")
            .and_then(Value::as_u64)
            .map(Duration::from_secs)
            .unwrap_or(DEFAULT_TIMEOUT);
        match self.broker.ask(request, timeout).await {
            Ok(answer) => {
                let mut content = String::from("The user answered: ");
                if answer.selected.is_empty() {
                    content.push_str("(nothing selected)");
                } else {
                    content.push_str(&answer.selected.join(", "));
                }
                if let Some(custom) = &answer.custom {
                    content.push_str("; note: ");
                    content.push_str(custom);
                }
                ToolOutput::ok(content).with_structured(json!({
                    "selected": answer.selected,
                    "custom": answer.custom,
                }))
            }
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The plugin (phoenix.interaction.questions).
pub struct QuestionPlugin {
    manifest: PluginManifest,
    broker: Arc<QuestionBroker>,
}

impl QuestionPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.interaction.questions";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("interaction", "questions"));
        manifest.capabilities.extend([
            "interaction.questions".to_string(),
            "tool.ask_user_question".to_string(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            broker: Arc::new(QuestionBroker::new()),
        }
    }

    /// The shared broker, for a host-side question surface.
    pub fn broker(&self) -> Arc<QuestionBroker> {
        self.broker.clone()
    }
}

impl Default for QuestionPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for QuestionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(QUESTIONS_SERVICE, self.broker.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(AskUserQuestionTool::new(self.broker.clone())))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn request() -> AskQuestionRequest {
        AskQuestionRequest {
            question: "Which database?".into(),
            header: Some("Storage".into()),
            options: vec![
                QuestionOption {
                    label: "SurrealDB".into(),
                    description: None,
                },
                QuestionOption {
                    label: "SQLite".into(),
                    description: Some("local only".into()),
                },
            ],
            multi_select: false,
            allow_custom: false,
        }
    }

    #[tokio::test]
    async fn an_answer_reaches_the_waiting_caller() {
        let broker = Arc::new(QuestionBroker::new());
        let waiting = {
            let broker = broker.clone();
            tokio::spawn(async move { broker.ask(request(), Duration::from_secs(5)).await })
        };
        let mut pending = Vec::new();
        for _ in 0..50 {
            pending = broker.pending();
            if !pending.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(pending.len(), 1);
        broker
            .answer(
                &pending[0].id,
                Answer {
                    selected: vec!["SurrealDB".into()],
                    custom: None,
                },
            )
            .unwrap();
        let answer = waiting.await.unwrap().unwrap();
        assert_eq!(answer.selected, vec!["SurrealDB".to_string()]);
        assert!(broker.pending().is_empty());
    }

    #[tokio::test]
    async fn an_unanswered_question_times_out_and_is_removed() {
        let broker = QuestionBroker::new();
        let error = broker
            .ask(request(), Duration::from_millis(30))
            .await
            .unwrap_err();
        assert!(matches!(error, QuestionError::Timeout { .. }));
        assert!(broker.pending().is_empty());
    }

    #[tokio::test]
    async fn malformed_questions_are_refused_before_waiting() {
        let broker = QuestionBroker::new();
        let mut bad = request();
        bad.options.truncate(1);
        assert!(matches!(
            broker.ask(bad, Duration::from_millis(10)).await,
            Err(QuestionError::Invalid(_))
        ));
        let mut duplicate = request();
        duplicate.options[1].label = "SurrealDB".into();
        assert!(matches!(
            broker.ask(duplicate, Duration::from_millis(10)).await,
            Err(QuestionError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn answering_an_unknown_question_fails() {
        let broker = QuestionBroker::new();
        assert!(matches!(
            broker.answer("missing", Answer::default()),
            Err(QuestionError::Unknown(_))
        ));
    }

    #[tokio::test]
    async fn the_tool_reports_a_connected_surface() {
        let broker = Arc::new(QuestionBroker::new());
        let tool = AskUserQuestionTool::new(broker.clone());
        let answering = {
            let broker = broker.clone();
            tokio::spawn(async move {
                for _ in 0..100 {
                    let pending = broker.pending();
                    if let Some(first) = pending.first() {
                        broker
                            .answer(
                                &first.id,
                                Answer {
                                    selected: vec!["SurrealDB".into()],
                                    custom: None,
                                },
                            )
                            .unwrap();
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
        };
        let output = tool
            .execute(&json!({
                "question": "Which database?",
                "options": [{"label": "SurrealDB"}, {"label": "SQLite"}]
            }))
            .await;
        answering.await.unwrap();
        assert!(!output.is_error, "{}", output.content);
        assert!(output.content.contains("SurrealDB"));
    }

    #[tokio::test]
    async fn the_tool_fails_closed_without_a_surface() {
        let broker = Arc::new(QuestionBroker::new());
        let tool = AskUserQuestionTool::new(broker);
        let output = tool
            .execute(&json!({
                "question": "Which database?",
                "options": [{"label": "a"}, {"label": "b"}],
                "timeout_seconds": 1
            }))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains("no answer"));
    }

    #[tokio::test]
    async fn the_plugin_registers_tool_and_service() {
        let plugin = QuestionPlugin::new();
        let mut grants = BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test(QuestionPlugin::ID, grants);
        plugin.activate(context.clone()).await.unwrap();
        assert!(context.tool_names().contains(&ASK_TOOL.to_string()));
        assert!(plugin.broker().pending().is_empty());
    }
}
