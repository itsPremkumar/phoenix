//! Recovered backend-neutral contracts; no database implementation.

pub const ASSISTANT_PREFIX: &str = "asst";

pub const THREAD_PREFIX: &str = "thread";

pub const RUN_PREFIX: &str = "run";

pub const MESSAGE_PREFIX: &str = "msg";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantCompatRow {
    pub id: String,
    pub bot_id: String,
    pub name: String,
    pub model: String,
    pub instructions: String,
    pub state: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatThreadRow {
    pub compat_id: String,
    pub thread_id: String,
    pub assistant_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatRunRow {
    pub compat_id: String,
    pub run_id: String,
    pub thread_id: Option<String>,
    pub assistant_id: Option<String>,
    pub created_at: String,
}

pub fn text_parts(text: &str) -> Option<String> {
    Some(
        serde_json::to_string(&serde_json :: json ! ([{ "type" : "text" , "text" : text }]))
            .unwrap_or_else(|_| "[]".into()),
    )
}

pub fn parts_text(parts: &str) -> String {
    let Ok(parts) = serde_json::from_str::<serde_json::Value>(parts) else {
        return String::new();
    };
    let Some(items) = parts.as_array() else {
        return String::new();
    };
    let mut text = String::new();
    for item in items {
        if item.get("type").and_then(serde_json::Value::as_str) == Some("text") {
            if let Some(chunk) = item.get("text").and_then(serde_json::Value::as_str) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(chunk);
            }
        }
    }
    text
}

pub fn compat_status(native: &str) -> &'static str {
    match native.trim() {
        "created" | "queued" | "pending" => "queued",
        "running" | "in_progress" | "executing" => "in_progress",
        "completed" | "succeeded" | "done" => "completed",
        "failed" => "failed",
        "cancelled" | "canceled" => "cancelled",
        _ => "queued",
    }
}
