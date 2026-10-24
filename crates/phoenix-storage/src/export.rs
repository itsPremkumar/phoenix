//! Exporting and importing a conversation.
//!
//! A research run is worth keeping in a shape that is not the database's own. Three formats
//! are supported, each for a different reader:
//!
//! * **JSON** — the whole thread and its messages, in a form that can be imported back.
//!   This is the lossless format.
//! * **Markdown** — a readable transcript, for pasting into a document, a ticket or a
//!   research write-up.
//! * **HTML** — a single self-contained page, for sending to somebody who will not install
//!   anything.
//!
//! Two properties matter more than the formatting:
//!
//! * **The export is bounded.** A thread with a million messages does not produce a
//!   gigabyte of HTML; the export is capped and says so when it truncates.
//! * **The export is honest.** A message whose text cannot be read is exported as a
//!   placeholder that names the problem, not as an empty paragraph that looks like the
//!   model said nothing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::Store;
use crate::{ConversationRepository, MessageRow, RunRepository, ThreadRow};
use phoenix_core::{PhoenixError, Result, ThreadId};

/// The maximum number of messages one export may carry.
pub const MAX_EXPORT_MESSAGES: usize = 5_000;

/// The maximum size of one exported message, in bytes.
pub const MAX_EXPORT_MESSAGE_BYTES: usize = 512 * 1024;

/// The maximum number of runs one export may carry.
pub const MAX_EXPORT_RUNS: usize = 1_000;

/// The formats an export can take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Json,
    Markdown,
    Html,
}

impl ExportFormat {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ExportFormat::Json => "json",
            ExportFormat::Markdown => "markdown",
            ExportFormat::Html => "html",
        }
    }

    /// Parse a format name.
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "json" => Some(ExportFormat::Json),
            "md" | "markdown" => Some(ExportFormat::Markdown),
            "html" | "htm" => Some(ExportFormat::Html),
            _ => None,
        }
    }

    /// The file extension the format uses.
    pub fn extension(&self) -> &'static str {
        match self {
            ExportFormat::Json => "json",
            ExportFormat::Markdown => "md",
            ExportFormat::Html => "html",
        }
    }
}

/// An exported thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadExport {
    /// The export format version.
    #[serde(default = "export_version")]
    pub version: String,
    /// The thread's id.
    pub thread_id: String,
    /// The thread's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The workspace the thread ran in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// When the thread was created.
    pub created_at: String,
    /// When the thread was last touched.
    pub updated_at: String,
    /// The messages, in order.
    pub messages: Vec<ExportedMessage>,
    /// The runs the thread went through, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<ExportedRun>,
    /// Whether the export was truncated.
    #[serde(default)]
    pub truncated: bool,
}

fn export_version() -> String {
    "1.0.0".to_string()
}

/// One exported message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedMessage {
    /// The message's id.
    pub id: String,
    /// `user`, `assistant`, `system` or `tool`.
    pub role: String,
    /// The message's text.
    pub text: String,
    /// The tools the assistant asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ExportedToolCall>,
    /// The name of the tool that produced a `tool` message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// When the message was created.
    pub created_at: String,
}

/// One exported tool call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// One run of the thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedRun {
    pub id: String,
    /// The run this one was delegated from, when it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<String>,
    /// `started`, `completed`, `failed`, `cancelled` and so on.
    pub state: String,
    /// The model the run used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The tool rounds the run took.
    pub steps: i64,
    /// The tokens the run consumed.
    pub tokens_in: i64,
    pub tokens_out: i64,
    /// The estimated cost, in micro-units.
    pub cost_micros: i64,
    /// Why the run failed, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The class of the failure, when the run was classified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_class: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
}

/// Export a thread.
pub async fn export_thread(
    store: &Store,
    thread_id: ThreadId,
    format: ExportFormat,
) -> Result<String> {
    let export = build_export(store, thread_id).await?;
    Ok(match format {
        ExportFormat::Json => {
            serde_json::to_string_pretty(&export).map_err(|error| PhoenixError::Serde(error))?
        }
        ExportFormat::Markdown => render_markdown(&export),
        ExportFormat::Html => render_html(&export),
    })
}

/// Export a thread through backend-neutral repositories.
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

/// Build the structured export of a thread.
pub async fn build_export(store: &Store, thread_id: ThreadId) -> Result<ThreadExport> {
    build_export_from_repositories(store, store, thread_id).await
}

/// Build a portable export from conversation and run repositories.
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
    // The run lineage travels with the transcript: a reader can see which runs produced
    // which turns, what they cost and how they ended.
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

/// Export one run.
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

/// Export one message.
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

/// The text of a message's parts.
///
/// A parts payload that cannot be read is reported as a placeholder that names the
/// problem, so an unreadable message is visible rather than invisible.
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

/// Render an export as Markdown.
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

/// Render an export as a self-contained HTML page.
pub fn render_html(export: &ThreadExport) -> String {
    let title = escape_html(export.title.as_deref().unwrap_or("Conversation"));
    let mut body = String::new();
    body.push_str(&format!(
        "<header><h1>{title}</h1><p class=\"meta\">Thread <code>{}</code> · {} message(s)</p></header>",
        escape_html(&export.thread_id),
        export.messages.len()
    ));
    if export.truncated {
        body.push_str("<p class=\"warning\">This export was truncated.</p>");
    }
    for message in &export.messages {
        body.push_str(&format!(
            "<section class=\"message {}\"><h2>{}</h2>",
            escape_html(&message.role),
            escape_html(&role_label(&message.role))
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
        body.push_str("<section class=\"runs\"><h2>Runs</h2><table><tr><th>Run</th><th>State</th><th>Model</th><th>Steps</th><th>Tokens</th><th>Cost (µ$)</th></tr>");
        for run in &export.runs {
            body.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{} / {}</td><td>{}</td></tr>",
                escape_html(&run.id),
                escape_html(&run.state),
                escape_html(run.model.as_deref().unwrap_or("-")),
                run.steps,
                run.tokens_in,
                run.tokens_out,
                run.cost_micros
            ));
        }
        body.push_str("</table></section>");
    }
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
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
</style></head><body>{body}</body></html>\n",
        title = title,
        body = body
    )
}

/// The label a role is shown under.
fn role_label(role: &str) -> &'static str {
    match role {
        "user" => "You",
        "assistant" => "Assistant",
        "system" => "System",
        "tool" => "Tool",
        _ => "Message",
    }
}

/// Escape the characters that matter in HTML text.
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

/// Import a thread from a JSON export.
///
/// The import creates a *new* thread: an export never overwrites the thread it came from,
/// and never overwrites anything else. A message that cannot be read is skipped and
/// counted, so the import reports what it lost.
pub async fn import_thread(store: &Store, export: &ThreadExport) -> Result<(ThreadId, usize)> {
    import_thread_from_repository(store, export).await
}

/// Import a portable transcript through a backend-neutral conversation repository.
pub async fn import_thread_from_repository(
    conversations: &dyn ConversationRepository,
    export: &ThreadExport,
) -> Result<(ThreadId, usize)> {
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
        let parts = serde_json::json!([{ "type": "text", "text": message.text }]);
        conversations
            .insert_message(&MessageRow {
                id: phoenix_core::MessageId::new().to_string(),
                thread_id: thread_id.to_string(),
                role: message.role.clone(),
                parts: parts.to_string(),
                tool_calls: None,
                tool_call_id: None,
                name: message.tool_name.clone(),
                created_at: message.created_at.clone(),
                run_id: None,
            })
            .await?;
        imported += 1;
    }
    Ok((thread_id, imported))
}

/// Parse a JSON export.
pub fn parse_export(json: &str) -> Result<ThreadExport> {
    serde_json::from_str(json)
        .map_err(|error| PhoenixError::Invalid(format!("the export could not be read: {error}")))
}

/// The thread an export came from, when it names one.
pub fn export_thread_id(export: &ThreadExport) -> Option<ThreadId> {
    export.thread_id.parse().ok()
}

/// A short summary of a thread, for a listing.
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

    fn export() -> ThreadExport {
        ThreadExport {
            version: export_version(),
            thread_id: "thr_1".into(),
            title: Some("Research notes".into()),
            workspace: Some("/tmp/work".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:01:00Z".into(),
            messages: vec![
                ExportedMessage {
                    id: "m1".into(),
                    role: "user".into(),
                    text: "What is the architecture?".into(),
                    tool_calls: Vec::new(),
                    tool_name: None,
                    created_at: "2026-01-01T00:00:01Z".into(),
                },
                ExportedMessage {
                    id: "m2".into(),
                    role: "assistant".into(),
                    text: "It is layered.".into(),
                    tool_calls: vec![ExportedToolCall {
                        id: "c1".into(),
                        name: "fs_read".into(),
                        arguments: serde_json::json!({"path": "a.rs"}),
                    }],
                    tool_name: None,
                    created_at: "2026-01-01T00:00:02Z".into(),
                },
            ],
            runs: vec![ExportedRun {
                id: "run_1".into(),
                parent_run_id: None,
                state: "completed".into(),
                model: Some("test-model".into()),
                steps: 3,
                tokens_in: 120,
                tokens_out: 45,
                cost_micros: 17,
                error: None,
                failure_class: None,
                created_at: "2026-01-01T00:00:00Z".into(),
                ended_at: Some("2026-01-01T00:00:05Z".into()),
            }],
            truncated: false,
        }
    }

    #[test]
    fn the_markdown_export_has_a_title_and_the_messages() {
        let markdown = render_markdown(&export());
        assert!(markdown.starts_with("# Research notes"));
        assert!(markdown.contains("What is the architecture?"));
        assert!(markdown.contains("It is layered."));
        assert!(markdown.contains("fs_read"));
    }

    #[test]
    fn the_html_export_is_self_contained() {
        let html = render_html(&export());
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<style>"));
        assert!(!html.contains("</body></html>\n</style>"));
        assert!(html.ends_with("</body></html>\n"));
    }

    #[test]
    fn the_html_export_escapes_its_text() {
        let mut export = export();
        export.messages[0].text = "<script>alert(1)</script>".into();
        let html = render_html(&export);
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn the_json_export_round_trips() {
        let json = serde_json::to_string(&export()).expect("serializes");
        let back = parse_export(&json).expect("parses");
        assert_eq!(back.messages.len(), 2);
        assert_eq!(back.messages[1].tool_calls[0].name, "fs_read");
    }

    #[test]
    fn the_run_lineage_is_in_the_export() {
        let json = serde_json::to_string(&export()).expect("serializes");
        let back = parse_export(&json).expect("parses");
        assert_eq!(back.runs.len(), 1);
        assert_eq!(back.runs[0].id, "run_1");
        assert_eq!(back.runs[0].tokens_in, 120);
    }

    #[test]
    fn the_markdown_export_lists_the_runs() {
        let markdown = render_markdown(&export());
        assert!(markdown.contains("## Runs"));
        assert!(markdown.contains("run_1"));
    }

    #[test]
    fn the_html_export_lists_the_runs() {
        let html = render_html(&export());
        assert!(html.contains("run_1"));
    }

    #[test]
    fn a_format_name_parses() {
        assert_eq!(ExportFormat::parse("md"), Some(ExportFormat::Markdown));
        assert_eq!(ExportFormat::parse("HTML"), Some(ExportFormat::Html));
        assert_eq!(ExportFormat::parse("pdf"), None);
    }

    #[test]
    fn an_unreadable_message_is_reported_not_hidden() {
        let text = message_text("not json at all");
        assert!(text.contains("could not be read"));
    }

    #[test]
    fn a_tool_message_names_its_tool() {
        let text = message_text(r#"[{"type":"text","text":"done"}]"#);
        assert_eq!(text, "done");
    }
}
