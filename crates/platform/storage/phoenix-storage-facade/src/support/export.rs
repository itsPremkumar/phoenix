use crate::Store;
use crate::{ConversationRepository, MessageRow, RunRepository, ThreadRow};
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub async fn export_thread(
    store: &Store,
    thread_id: ThreadId,
    format: ExportFormat,
) -> Result<String> {
    export_thread_from_repositories(
        store.repositories().conversations.as_ref(),
        store.repositories().runs.as_ref(),
        thread_id,
        format,
    )
    .await
}

pub async fn build_export(store: &Store, thread_id: ThreadId) -> Result<ThreadExport> {
    build_export_from_repositories(
        store.repositories().conversations.as_ref(),
        store.repositories().runs.as_ref(),
        thread_id,
    )
    .await
}

pub async fn import_thread(store: &Store, export: &ThreadExport) -> Result<ThreadImportReport> {
    import_thread_from_repository(
        store.repositories().conversations.as_ref(),
        store.repositories().runs.as_ref(),
        export,
    )
    .await
}

pub const MAX_EXPORT_MESSAGES: usize = 5_000;

pub const MAX_EXPORT_MESSAGE_BYTES: usize = 512 * 1024;

pub const MAX_EXPORT_RUNS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Json,
    Markdown,
    Html,
}

impl ExportFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            ExportFormat::Json => "json",
            ExportFormat::Markdown => "markdown",
            ExportFormat::Html => "html",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "json" => Some(ExportFormat::Json),
            "md" | "markdown" => Some(ExportFormat::Markdown),
            "html" | "htm" => Some(ExportFormat::Html),
            _ => None,
        }
    }
    pub fn extension(&self) -> &'static str {
        match self {
            ExportFormat::Json => "json",
            ExportFormat::Markdown => "md",
            ExportFormat::Html => "html",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadExport {
    #[serde(default = "export_version")]
    pub version: String,
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<ExportedMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<ExportedRun>,
    #[serde(default)]
    pub truncated: bool,
}

fn export_version() -> String {
    "1.0.0".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedMessage {
    pub id: String,
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ExportedToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedRun {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<String>,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub steps: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micros: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_class: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
}

pub async fn export_thread_from_repositories(
    conversations: &dyn ConversationRepository,
    runs: &dyn RunRepository,
    thread_id: ThreadId,
    format: ExportFormat,
) -> Result<String> {
    let export = build_export_from_repositories(conversations, runs, thread_id).await?;
    Ok(match format {
        ExportFormat::Json => serde_json::to_string_pretty(&export).map_err(PhoenixError::Serde)?,
        ExportFormat::Markdown => render_markdown(&export),
        ExportFormat::Html => render_html(&export),
    })
}

pub async fn build_export_from_repositories(
    conversations: &dyn ConversationRepository,
    runs_repository: &dyn RunRepository,
    thread_id: ThreadId,
) -> Result<ThreadExport> {
    let thread =
        conversations
            .get_thread(thread_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            })?;
    let rows = conversations
        .list_messages(thread_id, MAX_EXPORT_MESSAGES + 1)
        .await?;
    let truncated = rows.len() > MAX_EXPORT_MESSAGES;
    let rows: Vec<MessageRow> = rows.into_iter().take(MAX_EXPORT_MESSAGES).collect();
    let messages = rows.iter().map(export_message).collect();
    let runs = runs_repository
        .list_runs_for_thread(thread_id, MAX_EXPORT_RUNS)
        .await?
        .iter()
        .map(export_run)
        .collect();
    Ok(ThreadExport {
        version: export_version(),
        thread_id: thread.id.clone(),
        title: thread.title.clone(),
        workspace: thread.workspace.clone(),
        created_at: thread.created_at.clone(),
        updated_at: thread.updated_at.clone(),
        messages,
        runs,
        truncated,
    })
}

fn export_run(row: &crate::store::RunRow) -> ExportedRun {
    ExportedRun {
        id: row.id.clone(),
        parent_run_id: row.parent_run_id.clone(),
        state: row.state.clone(),
        model: row.model.clone(),
        steps: row.steps,
        tokens_in: row.tokens_in,
        tokens_out: row.tokens_out,
        cost_micros: row.cost_micros,
        error: row.error.clone(),
        failure_class: row.failure_class.clone(),
        created_at: row.created_at.clone(),
        ended_at: row.ended_at.clone(),
    }
}

fn export_message(row: &MessageRow) -> ExportedMessage {
    ExportedMessage {
        id: row.id.clone(),
        role: row.role.clone(),
        text: message_text(&row.parts),
        tool_calls: row
            .tool_calls
            .as_deref()
            .and_then(|calls| serde_json::from_str::<Value>(calls).ok())
            .and_then(|value| value.as_array().cloned())
            .map(|calls| {
                calls
                    .iter()
                    .map(|call| ExportedToolCall {
                        id: call
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        name: call
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        arguments: call.get("arguments").cloned().unwrap_or(Value::Null),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        tool_name: row.name.clone(),
        created_at: row.created_at.clone(),
    }
}

fn message_text(parts_json: &str) -> String {
    let Ok(parts) = serde_json::from_str::<Value>(parts_json) else {
        return format!("[the message's content could not be read: {parts_json}]");
    };
    let Some(items) = parts.as_array() else {
        return "[the message's content was not a list of parts]".to_string();
    };
    let mut text = String::new();
    for part in items {
        let chunk = match part.get("type").and_then(Value::as_str) {
            Some("text") => part
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            Some("image") => "[image]".to_string(),
            Some("file") => format!(
                "[file: {}]",
                part.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("unnamed")
            ),
            other => format!("[{}]", other.unwrap_or("part")),
        };
        if chunk.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&chunk);
    }
    if text.len() > MAX_EXPORT_MESSAGE_BYTES {
        text.truncate(MAX_EXPORT_MESSAGE_BYTES);
        text.push_str("\n[the message was truncated]");
    }
    text
}

pub fn render_markdown(export: &ThreadExport) -> String {
    let mut out = String::new();
    let title = export.title.as_deref().unwrap_or("Conversation");
    out.push_str(&format!("# {title}\n\n"));
    out.push_str(&format!("- Thread: `{}`\n", export.thread_id));
    if let Some(workspace) = &export.workspace {
        out.push_str(&format!("- Workspace: `{workspace}`\n"));
    }
    out.push_str(&format!("- Created: {}\n", export.created_at));
    out.push_str(&format!("- Messages: {}\n", export.messages.len()));
    if export.truncated {
        out.push_str("- **The export was truncated.**\n");
    }
    out.push('\n');
    for message in &export.messages {
        out.push_str(&format!("## {}\n\n", role_label(&message.role)));
        if !message.text.trim().is_empty() {
            out.push_str(&message.text);
            out.push_str("\n\n");
        }
        for call in &message.tool_calls {
            out.push_str(&format!(
                "- Tool call `{}` with `{}`\n",
                call.name,
                serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".into())
            ));
        }
        if !message.tool_calls.is_empty() {
            out.push('\n');
        }
    }
    if !export.runs.is_empty() {
        out.push_str("## Runs\n\n");
        out.push_str("| Run | State | Model | Steps | Tokens | Cost (µ$) |\n");
        out.push_str("|---|---|---|---|---|---|\n");
        for run in &export.runs {
            out.push_str(&format!(
                "| `{}` | {} | {} | {} | {} in / {} out | {} |\n",
                run.id,
                run.state,
                run.model.as_deref().unwrap_or("-"),
                run.steps,
                run.tokens_in,
                run.tokens_out,
                run.cost_micros
            ));
        }
    }
    out
}

pub fn render_html(export: &ThreadExport) -> String {
    let title = escape_html(export.title.as_deref().unwrap_or("Conversation"));
    let mut body = String::new();
    body . push_str (& format ! ("<header><h1>{title}</h1><p class=\"meta\">Thread <code>{}</code> · {} message(s)</p></header>" , escape_html (& export . thread_id) , export . messages . len ())) ;
    if export.truncated {
        body.push_str("<p class=\"warning\">This export was truncated.</p>");
    }
    for message in &export.messages {
        body.push_str(&format!(
            "<section class=\"message {}\"><h2>{}</h2>",
            escape_html(&message.role),
            escape_html(role_label(&message.role))
        ));
        if !message.text.trim().is_empty() {
            body.push_str(&format!("<pre>{}</pre>", escape_html(&message.text)));
        }
        for call in &message.tool_calls {
            body.push_str(&format!(
                "<p class=\"tool\">Tool <code>{}</code></p>",
                escape_html(&call.name)
            ));
        }
        body.push_str("</section>");
    }
    if !export.runs.is_empty() {
        body . push_str ("<section class=\"runs\"><h2>Runs</h2><table><tr><th>Run</th><th>State</th><th>Model</th><th>Steps</th><th>Tokens</th><th>Cost (µ$)</th></tr>") ;
        for run in &export.runs {
            body . push_str (& format ! ("<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{} / {}</td><td>{}</td></tr>" , escape_html (& run . id) , escape_html (& run . state) , escape_html (run . model . as_deref () . unwrap_or ("-")) , run . steps , run . tokens_in , run . tokens_out , run . cost_micros)) ;
        }
        body.push_str("</table></section>");
    }
    format ! ("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
<title>{title}</title><style>\
body{{font-family:ui-sans-serif,system-ui,sans-serif;margin:0 auto;max-width:52rem;padding:2rem 1rem;line-height:1.6;color:#1a1a1a;background:#fff}}\
header{{border-bottom:1px solid #e5e5e5;padding-bottom:1rem;margin-bottom:1.5rem}}\
h1{{margin:0 0 .25rem;font-size:1.6rem}}\
.meta{{color:#666;font-size:.9rem;margin:0}}\
.warning{{background:#fff4e5;border:1px solid #f0c07a;padding:.75rem;border-radius:6px}}\
.message{{margin:0 0 1.5rem;padding:1rem;border:1px solid #e5e5e5;border-radius:8px}}\
.message.user{{background:#f7f9fc}}\
.message.assistant{{background:#fbfbfd}}\
.message h2{{margin:0 0 .5rem;font-size:.85rem;text-transform:uppercase;letter-spacing:.04em;color:#666}}\
pre{{white-space:pre-wrap;word-wrap:break-word;margin:0;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.9rem}}\
.tool{{color:#555;font-size:.85rem;margin:.5rem 0 0}}\
.runs table{{border-collapse:collapse;width:100%;font-size:.85rem}}\
.runs th,.runs td{{border-bottom:1px solid #e5e5e5;padding:.35rem .5rem;text-align:left}}\
</style></head><body>{body}</body></html>\n" , title = title , body = body)
}

fn role_label(role: &str) -> &'static str {
    match role {
        "user" => "You",
        "assistant" => "Assistant",
        "system" => "System",
        "tool" => "Tool",
        _ => "Message",
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadImportReport {
    pub thread_id: ThreadId,
    pub messages_restored: usize,
    pub runs_restored: usize,
    /// Fields the export carries but the repository API cannot write, plus
    /// per-record failures. Callers must surface these instead of claiming a
    /// fully faithful restore.
    pub degraded: Vec<String>,
}

/// Rebuild the two message columns from an exported message. Tool calls are
/// kept both as parts (so `message_text` can still read the transcript) and in
/// the dedicated `tool_calls` column (so downstream tool-call accounting sees
/// them).
fn imported_message_parts(message: &ExportedMessage) -> (String, Option<String>) {
    let mut parts = Vec::with_capacity(message.tool_calls.len() + 1);
    parts.push(serde_json::json!({ "type": "text", "text": message.text }));
    for call in &message.tool_calls {
        parts.push(serde_json::json!({
            "type": "tool_call",
            "id": call.id,
            "name": call.name,
            "arguments": call.arguments,
        }));
    }
    let parts = serde_json::Value::Array(parts).to_string();
    let tool_calls = (!message.tool_calls.is_empty())
        .then(|| serde_json::to_string(&message.tool_calls).unwrap_or_else(|_| "[]".into()));
    (parts, tool_calls)
}

/// Losses inherent to the export/import format, independent of any particular
/// run's write result. Per-run failures are appended by the import itself.
pub fn import_degraded_notes(export: &ThreadExport) -> Vec<String> {
    let mut notes = Vec::new();
    if export.truncated {
        notes
            .push("source export was truncated; only the recorded messages can be restored".into());
    }
    if !export.runs.is_empty() {
        notes.push(format!(
            "{} exported run(s): id, thread, parent and model were re-created; state, steps, \
             token/cost counters, error/failure class, input/output and timestamps are not \
             restorable through the run repository API, and message-to-run links are not restored",
            export.runs.len()
        ));
    }
    notes
}

pub async fn import_thread_from_repository(
    conversations: &dyn ConversationRepository,
    runs: &dyn RunRepository,
    export: &ThreadExport,
) -> Result<ThreadImportReport> {
    let thread_id = ThreadId::new();
    let title = export
        .title
        .clone()
        .map(|title| format!("{title} (imported)"));
    conversations
        .create_thread(thread_id, title.as_deref(), export.workspace.as_deref())
        .await?;
    let mut imported = 0usize;
    for message in &export.messages {
        let (parts, tool_calls) = imported_message_parts(message);
        conversations
            .insert_message(&MessageRow {
                id: phoenix_core::MessageId::new().to_string(),
                thread_id: thread_id.to_string(),
                role: message.role.clone(),
                parts,
                tool_calls,
                tool_call_id: None,
                name: message.tool_name.clone(),
                created_at: message.created_at.clone(),
                run_id: None,
            })
            .await?;
        imported += 1;
    }

    let mut degraded = import_degraded_notes(export);
    let mut runs_restored = 0usize;
    for exported_run in &export.runs {
        let id: RunId = match exported_run.id.parse() {
            Ok(id) => id,
            Err(_) => {
                degraded.push(format!(
                    "run `{}` was not re-created: its id is not a run id",
                    exported_run.id
                ));
                continue;
            }
        };
        let parent = match exported_run.parent_run_id.as_deref() {
            Some(raw) => match raw.parse::<RunId>() {
                Ok(parent) => Some(parent),
                Err(_) => {
                    degraded.push(format!(
                        "run `{}` was re-created without its parent: `{}` is not a run id",
                        exported_run.id, raw
                    ));
                    None
                }
            },
            None => None,
        };
        if let Err(error) = runs.create_run_with_parent(id, thread_id, "", parent).await {
            degraded.push(format!(
                "run `{}` was not re-created: {error}",
                exported_run.id
            ));
            continue;
        }
        runs_restored += 1;
        if let Some(model) = &exported_run.model {
            if let Err(error) = runs.set_run_model(id, model).await {
                degraded.push(format!(
                    "run `{}` was re-created without its model: {error}",
                    exported_run.id
                ));
            }
        }
    }
    Ok(ThreadImportReport {
        thread_id,
        messages_restored: imported,
        runs_restored,
        degraded,
    })
}

pub fn parse_export(json: &str) -> Result<ThreadExport> {
    serde_json::from_str(json)
        .map_err(|error| PhoenixError::Invalid(format!("the export could not be read: {error}")))
}

pub fn export_thread_id(export: &ThreadExport) -> Option<ThreadId> {
    export.thread_id.parse().ok()
}

pub fn summarize(thread: &ThreadRow, message_count: usize) -> String {
    let title = thread.title.as_deref().unwrap_or("(untitled)");
    format!(
        "{title} — {message_count} message(s) — {}",
        thread.updated_at
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message() -> ExportedMessage {
        ExportedMessage {
            id: "msg1".into(),
            role: "assistant".into(),
            text: "here".into(),
            tool_calls: vec![ExportedToolCall {
                id: "call1".into(),
                name: "search".into(),
                arguments: serde_json::json!({ "q": "phoenix" }),
            }],
            tool_name: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn imported_messages_keep_tool_calls_in_parts_and_column() {
        let (parts, tool_calls) = imported_message_parts(&message());
        let parts: Value = serde_json::from_str(&parts).expect("parts are JSON");
        let items = parts.as_array().expect("parts are a list");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["type"], "text");
        assert_eq!(items[1]["type"], "tool_call");
        assert_eq!(items[1]["name"], "search");
        let calls: Value =
            serde_json::from_str(&tool_calls.expect("tool calls column")).expect("calls are JSON");
        assert_eq!(calls[0]["id"], "call1");
        assert_eq!(calls[0]["arguments"]["q"], "phoenix");
    }

    #[test]
    fn messages_without_tool_calls_have_no_tool_call_column() {
        let mut plain = message();
        plain.tool_calls.clear();
        let (parts, tool_calls) = imported_message_parts(&plain);
        assert_eq!(parts, r#"[{"type":"text","text":"here"}]"#);
        assert!(tool_calls.is_none());
    }

    #[test]
    fn run_loss_is_reported_in_degraded_notes() {
        let export = ThreadExport {
            version: export_version(),
            thread_id: "th_test".into(),
            title: None,
            workspace: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            messages: Vec::new(),
            runs: vec![ExportedRun {
                id: "run_test".into(),
                parent_run_id: None,
                state: "completed".into(),
                model: None,
                steps: 1,
                tokens_in: 1,
                tokens_out: 1,
                cost_micros: 0,
                error: None,
                failure_class: None,
                created_at: "2026-01-01T00:00:00Z".into(),
                ended_at: None,
            }],
            truncated: true,
        };
        let notes = import_degraded_notes(&export);
        assert!(notes.iter().any(|note| note.contains("truncated")));
        assert!(notes.iter().any(|note| note.contains("1 exported run(s)")));
    }
}
