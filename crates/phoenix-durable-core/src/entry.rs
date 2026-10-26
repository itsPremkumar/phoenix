//! Transcript entries — immutable records appended only by commits.

use serde::{Deserialize, Serialize};

/// One immutable transcript record.
///
/// `kind` is `"px.user"`, `"px.assistant"`, `"px.tool_result"`, `"px.system"`,
/// `"px.reset"`, `"px.compaction"`, or a custom kind (which must not start
/// with `px.`). Custom display kinds may carry `model_content` so the model
/// still sees meaningful text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub created_at: i64,
    pub kind: String,
    #[serde(flatten)]
    pub data: EntryData,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EntryData {
    /// An admitted input (or a write that carries model-visible content).
    User {
        content: String,
        #[serde(default)]
        attachments: Vec<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
    },
    /// A model response, possibly with tool calls. `aborted` marks partial
    /// answers retained from interrupted requests.
    Assistant {
        content: String,
        #[serde(default)]
        tool_calls: Vec<ToolCallRecord>,
        #[serde(default)]
        aborted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<serde_json::Value>,
    },
    /// A committed tool outcome.
    ToolResult {
        tool_call_id: String,
        tool_name: String,
        task_id: String,
        /// The model-facing output text.
        output: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        structured: Option<serde_json::Value>,
        #[serde(default)]
        is_error: bool,
        #[serde(default)]
        interrupted: bool,
    },
    /// Positional prompt/tools delta — only the change is re-sent, keeping
    /// provider prompt caches warm.
    System {
        /// What changed: e.g. `tools`, `sections`, `instructions`.
        about: String,
        detail: serde_json::Value,
    },
    /// Context reset marker; older entries are retained but invisible.
    Reset {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// Compaction summary replacing the covered older entries.
    Compaction {
        summary: String,
        covers: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// Free-form display entry. `kind` on the Entry must not start with `px.`;
    /// `model_content` is what the model sees instead (optional).
    Custom {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model_content: Option<String>,
        data: serde_json::Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolCallRecord {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
    /// The `px.tool` task that owns the execution, once spawned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

impl Entry {
    pub fn new(kind: impl Into<String>, data: EntryData, now_ms: i64) -> Self {
        Self {
            id: crate::new_id(),
            created_at: now_ms,
            kind: kind.into(),
            data,
        }
    }

    pub const USER: &str = "px.user";
    pub const ASSISTANT: &str = "px.assistant";
    pub const TOOL_RESULT: &str = "px.tool_result";
    pub const SYSTEM: &str = "px.system";
    pub const RESET: &str = "px.reset";
    pub const COMPACTION: &str = "px.compaction";

    /// The text the model should see for this entry (None = skip entirely).
    pub fn model_text(&self) -> Option<String> {
        match &self.data {
            EntryData::User {
                content,
                attachments,
                ..
            } => {
                if attachments.is_empty() {
                    Some(content.clone())
                } else {
                    Some(format!(
                        "{content}\n[{} attachment(s)]",
                        attachments.len()
                    ))
                }
            }
            EntryData::Assistant {
                content, tool_calls, ..
            } => Some(if tool_calls.is_empty() {
                content.clone()
            } else {
                let calls: Vec<String> = tool_calls
                    .iter()
                    .map(|c| format!("[tool call {}]", c.name))
                    .collect();
                if content.is_empty() {
                    calls.join("\n")
                } else {
                    format!("{content}\n{}", calls.join("\n"))
                }
            }),
            EntryData::ToolResult {
                output,
                is_error,
                interrupted,
                ..
            } => Some(if *interrupted {
                format!("[interrupted] {output}")
            } else if *is_error {
                format!("[error] {output}")
            } else {
                output.clone()
            }),
            EntryData::System { .. } => None, // positional; handled by prompt assembly
            EntryData::Reset { .. } => None,
            EntryData::Compaction { summary, .. } => Some(summary.clone()),
            EntryData::Custom {
                model_content, ..
            } => model_content.clone(),
        }
    }
}
