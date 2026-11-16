use serde::{Deserialize, Serialize};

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
    User {
        content: String,
        #[serde(default)]
        attachments: Vec<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
    },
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
    ToolResult {
        tool_call_id: String,
        tool_name: String,
        task_id: String,
        output: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        structured: Option<serde_json::Value>,
        #[serde(default)]
        is_error: bool,
        #[serde(default)]
        interrupted: bool,
    },
    System {
        about: String,
        detail: serde_json::Value,
    },
    Reset {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    Compaction {
        summary: String,
        covers: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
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
                    Some(format!("{content}\n[{} attachment(s)]", attachments.len()))
                }
            }
            EntryData::Assistant {
                content,
                tool_calls,
                ..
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
            EntryData::System { .. } => None,
            EntryData::Reset { .. } => None,
            EntryData::Compaction { summary, .. } => Some(summary.clone()),
            EntryData::Custom { model_content, .. } => model_content.clone(),
        }
    }
}
