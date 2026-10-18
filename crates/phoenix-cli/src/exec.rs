//! `phoenix exec` — one non-interactive agent turn with Codex-style behavior.
//!
//! Prompt intake, JSONL event names, and the `<stdin>` block follow the Codex CLI semantics;
//! persistence, policy, and provider routing reuse Phoenix's persisted run lifecycle.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use phoenix_agent::{AgentRunner, AgentStreamEvent};
use phoenix_config::{Config, ConfigLoadOptions};
use phoenix_core::{ContentPart, RunId, ThreadId};
use phoenix_storage::{MessageRow, Store, UsageTotals};
use serde::Serialize;

use crate::cli::{ColorChoice, ExecArgs, SandboxMode};
use crate::setup;
use crate::usage::StoreUsageSink;

/// Run one non-interactive turn. Returns the process exit code.
pub async fn run(args: ExecArgs) -> Result<i32> {
    reject_unsupported(&args)?;
    if let Some(dir) = &args.cd {
        let canonical = std::fs::canonicalize(dir)
            .with_context(|| format!("--cd `{}` cannot be resolved", dir.display()))?;
        if !canonical.is_dir() {
            bail!("--cd `{}` is not a directory", canonical.display());
        }
        std::env::set_current_dir(&canonical).with_context(|| {
            format!(
                "cannot change the working directory to `{}`",
                canonical.display()
            )
        })?;
    }

    let mut config = if args.ignore_user_config {
        Config::default()
    } else {
        Config::load_with_options(ConfigLoadOptions {
            ignore_user_config: false,
            strict: args.strict_config,
        })?
    };
    if let Some(model) = args
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        config.default_model = Some(model.to_string());
    }
    apply_security_flags(&mut config, &args);
    let errors = config.validate();
    if !errors.is_empty() {
        let details = errors
            .iter()
            .map(|error| format!("{}: {}", error.path, error.message))
            .collect::<Vec<_>>()
            .join("; ");
        bail!("configuration is invalid after command-line overrides: {details}");
    }

    let prompt = resolve_prompt(args.prompt.as_deref())?;
    let (store, ephemeral_path) = open_store(&config, args.ephemeral)?;
    let result = execute(&args, &config, store, prompt).await;
    if let Some(path) = ephemeral_path {
        remove_database_files(&path);
    }
    result
}

/// Flags that Phoenix parses for CLI compatibility but cannot honor yet must fail loudly instead
/// of silently changing the requested behavior.
fn reject_unsupported(args: &ExecArgs) -> Result<()> {
    if !args.images.is_empty() {
        bail!("image attachments are not supported yet; remove -i/--image");
    }
    if !args.config_overrides.is_empty() {
        bail!("-c/--config overrides are not supported yet");
    }
    if args.output_schema.is_some() {
        bail!("--output-schema is not supported yet");
    }
    Ok(())
}

/// Map Codex-style sandbox/bypass flags onto Phoenix security settings. Phoenix only ever
/// *tightens* here: `read_only` stays authoritative and tool policy, path jails and executable
/// allowlists are never bypassed by a command-line flag.
fn apply_security_flags(config: &mut Config, args: &ExecArgs) {
    if args.bypass_approvals_and_sandbox {
        eprintln!(
            "WARNING: --dangerously-bypass-approvals-and-sandbox disables approval prompts. \
             Tool policy, path jails, executable allowlists and read-only mode still apply."
        );
        config.security.max_auto_risk = "privileged".into();
    }
    match args.sandbox {
        None => {}
        Some(SandboxMode::ReadOnly) => {
            if !config.security.read_only {
                eprintln!("note: read-only sandbox mode hides every write tool for this run");
            }
            config.security.read_only = true;
        }
        Some(SandboxMode::WorkspaceWrite) => {
            if config.security.read_only {
                eprintln!(
                    "warning: --sandbox workspace-write cannot widen `[security] read_only = true`; \
                     writes remain disabled"
                );
            }
        }
        Some(SandboxMode::DangerFullAccess) => {
            eprintln!(
                "warning: --sandbox danger-full-access requested; Phoenix has no OS sandbox to \
                 disable and configured tool policy still applies"
            );
            if !args.bypass_approvals_and_sandbox {
                eprintln!(
                    "warning: use --dangerously-bypass-approvals-and-sandbox to also disable \
                     approval prompts"
                );
            }
        }
    }
}

fn open_store(config: &Config, ephemeral: bool) -> Result<(Store, Option<PathBuf>)> {
    if ephemeral {
        let path = std::env::temp_dir().join(format!("phoenix-exec-{}.db", RunId::new().simple()));
        let store = Store::new(&path)
            .with_context(|| format!("cannot open temporary database `{}`", path.display()))?;
        return Ok((store, Some(path)));
    }
    let database = PathBuf::from(&config.database.url);
    if let Some(parent) = database.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create `{}`", parent.display()))?;
    }
    let store = Store::new(&database)
        .with_context(|| format!("cannot open database `{}`", database.display()))?;
    Ok((store, None))
}

/// Best-effort removal of an ephemeral database. The agent's spawned stream task may still hold
/// the last connection for a moment, so retry briefly before giving up.
fn remove_database_files(path: &Path) {
    let candidates = [
        path.to_path_buf(),
        PathBuf::from(format!("{}-wal", path.display())),
        PathBuf::from(format!("{}-shm", path.display())),
    ];
    for _ in 0..20 {
        if candidates.iter().all(|candidate| !candidate.exists()) {
            return;
        }
        for candidate in &candidates {
            if candidate.exists() {
                let _ = std::fs::remove_file(candidate);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

async fn execute(args: &ExecArgs, config: &Config, store: Store, prompt: String) -> Result<i32> {
    let usage_sink = Arc::new(StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let (tools, _plugin_host, _statuses) = setup::build_tooling(config, store.clone())
        .await
        .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    let agent = AgentRunner::new(store.clone(), config.clone(), models, tools);

    let thread_id = ThreadId::new();
    let title = thread_title(&prompt);
    let workspace = std::env::current_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());
    store
        .create_thread(thread_id, Some(&title), workspace.as_deref())
        .await?;

    let mut output = ExecOutput::new(args);
    output.thread_started(&thread_id.to_string());
    output.turn_started();

    let mut receiver = agent.execute_turn_stream(thread_id, prompt);
    let mut item_id: Option<String> = None;
    let mut streamed = String::new();
    let mut streamed_any = false;
    let mut final_text: Option<String> = None;

    while let Some(event) = receiver.recv().await {
        match event {
            AgentStreamEvent::Started { run_id } => {
                item_id = Some(format!("msg_{run_id}_0"));
            }
            AgentStreamEvent::TextDelta { text, .. } => {
                if text.is_empty() {
                    continue;
                }
                output.stream_text(&text);
                let first_delta = !streamed_any;
                streamed_any = true;
                streamed.push_str(&text);
                if let Some(id) = &item_id {
                    if first_delta {
                        output.item_started(id);
                    }
                    output.item_updated(id, &streamed);
                }
            }
            AgentStreamEvent::Completed { message_id, run_id } => {
                // The final assistant message is the source of truth; streamed deltas can span
                // intermediate tool-call steps and are only a live approximation.
                let text = match final_message_text(&store, thread_id, &message_id).await {
                    Some(text) if !text.is_empty() => text,
                    _ => std::mem::take(&mut streamed),
                };
                let id = item_id.clone().unwrap_or_else(|| format!("msg_{run_id}_0"));
                if !streamed_any {
                    output.item_started(&id);
                }
                output.item_completed(&id, &text);
                let usage = store
                    .usage_totals(Some(run_id.clone()))
                    .await
                    .unwrap_or_default();
                output.turn_completed(usage);
                final_text = Some(text);
            }
            AgentStreamEvent::Error { message } => {
                output.failure(&message);
                return Ok(1);
            }
        }
    }

    match final_text {
        Some(text) => {
            output.finish();
            if let Some(path) = &args.output_last_message {
                std::fs::write(path, text.as_bytes())
                    .with_context(|| format!("cannot write `{}`", path.display()))?;
            }
            Ok(0)
        }
        None => {
            output.stream_error("the run ended without a terminal event");
            Ok(1)
        }
    }
}

fn thread_title(prompt: &str) -> String {
    let first_line = prompt.lines().next().unwrap_or("").trim();
    let title: String = first_line.chars().take(80).collect();
    if title.is_empty() {
        "exec session".into()
    } else {
        title
    }
}

async fn final_message_text(
    store: &Store,
    thread_id: ThreadId,
    message_id: &str,
) -> Option<String> {
    let rows = store.list_messages(thread_id, 500).await.ok()?;
    let row = rows.into_iter().find(|row| row.id == message_id)?;
    Some(message_text(&row))
}

fn message_text(row: &MessageRow) -> String {
    let parts: Vec<ContentPart> = serde_json::from_str(&row.parts).unwrap_or_default();
    let mut out = String::new();
    for part in parts {
        if let ContentPart::Text { text } = part {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&text);
        }
    }
    out
}

// Prompt intake (Codex-compatible): a positional prompt, `-` for forced stdin, or piped stdin
// appended to the prompt as a `<stdin>` block.

fn resolve_prompt(prompt_arg: Option<&str>) -> Result<String> {
    match prompt_arg {
        Some(prompt) if prompt != "-" => {
            if let Some(stdin_text) = read_stdin_optional()? {
                Ok(prompt_with_stdin_context(prompt, &stdin_text))
            } else {
                Ok(prompt.to_string())
            }
        }
        Some(_) => {
            let text = read_stdin_text()?;
            if text.trim().is_empty() {
                bail!("No prompt provided via stdin.");
            }
            Ok(text)
        }
        None => {
            if std::io::stdin().is_terminal() {
                bail!(
                    "No prompt provided. Either specify one as an argument or pipe the prompt into stdin."
                );
            }
            eprintln!("Reading prompt from stdin...");
            let text = read_stdin_text()?;
            if text.trim().is_empty() {
                bail!("No prompt provided via stdin.");
            }
            Ok(text)
        }
    }
}

fn read_stdin_optional() -> Result<Option<String>> {
    if std::io::stdin().is_terminal() {
        return Ok(None);
    }
    eprintln!("Reading additional input from stdin...");
    let text = read_stdin_text()?;
    if text.trim().is_empty() {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

fn read_stdin_text() -> Result<String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .context("Failed to read prompt from stdin")?;
    decode_prompt_bytes(&bytes).map_err(anyhow::Error::msg)
}

fn prompt_with_stdin_context(prompt: &str, stdin_text: &str) -> String {
    let mut combined = format!("{prompt}\n\n<stdin>\n{stdin_text}");
    if !stdin_text.ends_with('\n') {
        combined.push('\n');
    }
    combined.push_str("</stdin>");
    combined
}

/// Decode piped prompt bytes. Windows shells can emit BOM-prefixed UTF-16; mirror Codex's
/// handling so `Get-Content | phoenix exec` works, and reject encodings Phoenix cannot trust.
fn decode_prompt_bytes(input: &[u8]) -> Result<String, String> {
    if input.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        return Err("prompt uses unsupported UTF-32LE encoding".into());
    }
    if input.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return Err("prompt uses unsupported UTF-32BE encoding".into());
    }
    if let Some(rest) = input.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, "UTF-16LE", u16::from_le_bytes);
    }
    if let Some(rest) = input.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, "UTF-16BE", u16::from_be_bytes);
    }
    std::str::from_utf8(input)
        .map(str::to_string)
        .map_err(|error| {
            format!(
                "prompt is not valid UTF-8 (valid up to byte {})",
                error.valid_up_to()
            )
        })
}

fn decode_utf16(
    input: &[u8],
    encoding: &str,
    decode: fn([u8; 2]) -> u16,
) -> Result<String, String> {
    if input.len() % 2 != 0 {
        return Err(format!("prompt is not valid {encoding}"));
    }
    let units: Vec<u16> = input
        .chunks_exact(2)
        .map(|chunk| decode([chunk[0], chunk[1]]))
        .collect();
    String::from_utf16(&units).map_err(|_| format!("prompt is not valid {encoding}"))
}

// JSONL event model. Names and field shapes follow Codex's `codex exec --json` stream so that
// existing parsers can adopt Phoenix with minimal changes.

#[derive(Debug, Serialize)]
#[serde(tag = "type")]
enum ExecEvent {
    #[serde(rename = "thread.started")]
    ThreadStarted { thread_id: String },
    #[serde(rename = "turn.started")]
    TurnStarted {},
    #[serde(rename = "item.started")]
    ItemStarted { item: ExecItem },
    #[serde(rename = "item.updated")]
    ItemUpdated { item: ExecItem },
    #[serde(rename = "item.completed")]
    ItemCompleted { item: ExecItem },
    #[serde(rename = "turn.completed")]
    TurnCompleted { usage: ExecUsage },
    #[serde(rename = "turn.failed")]
    TurnFailed { error: ExecErrorBody },
    #[serde(rename = "error")]
    Error { message: String },
}

#[derive(Debug, Serialize)]
struct ExecItem {
    id: String,
    #[serde(flatten)]
    details: ExecItemDetails,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ExecItemDetails {
    AgentMessage { text: String },
}

#[derive(Debug, Serialize)]
struct ExecUsage {
    input_tokens: i64,
    cached_input_tokens: i64,
    cache_write_input_tokens: i64,
    output_tokens: i64,
    reasoning_output_tokens: i64,
}

impl From<UsageTotals> for ExecUsage {
    fn from(totals: UsageTotals) -> Self {
        Self {
            input_tokens: totals.input_tokens,
            cached_input_tokens: totals.cached_input_tokens,
            cache_write_input_tokens: 0,
            output_tokens: totals.output_tokens,
            reasoning_output_tokens: totals.reasoning_output_tokens,
        }
    }
}

#[derive(Debug, Serialize)]
struct ExecErrorBody {
    message: String,
}

/// Human-readable vs JSONL output for one exec run.
struct ExecOutput {
    json: bool,
    color: bool,
    streamed_any: bool,
    trailing_newline: bool,
}

impl ExecOutput {
    fn new(args: &ExecArgs) -> Self {
        let color = match args.color {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto => std::io::stdout().is_terminal(),
        };
        Self {
            json: args.json,
            color,
            streamed_any: false,
            trailing_newline: true,
        }
    }

    fn thread_started(&mut self, thread_id: &str) {
        if self.json {
            emit_json(&ExecEvent::ThreadStarted {
                thread_id: thread_id.to_string(),
            });
        } else if self.color {
            eprintln!("\x1b[2mthread: {thread_id}\x1b[0m");
        } else {
            eprintln!("thread: {thread_id}");
        }
    }

    fn turn_started(&mut self) {
        if self.json {
            emit_json(&ExecEvent::TurnStarted {});
        }
    }

    fn item_started(&mut self, id: &str) {
        if self.json {
            emit_json(&ExecEvent::ItemStarted {
                item: agent_message_item(id, ""),
            });
        }
    }

    fn item_updated(&mut self, id: &str, text: &str) {
        if self.json {
            emit_json(&ExecEvent::ItemUpdated {
                item: agent_message_item(id, text),
            });
        }
    }

    fn item_completed(&mut self, id: &str, text: &str) {
        if self.json {
            emit_json(&ExecEvent::ItemCompleted {
                item: agent_message_item(id, text),
            });
        }
    }

    fn turn_completed(&mut self, usage: UsageTotals) {
        if self.json {
            emit_json(&ExecEvent::TurnCompleted {
                usage: ExecUsage::from(usage),
            });
        }
    }

    fn stream_text(&mut self, text: &str) {
        if self.json {
            return;
        }
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
        self.streamed_any = true;
        self.trailing_newline = text.ends_with('\n');
    }

    fn failure(&mut self, message: &str) {
        if self.json {
            emit_json(&ExecEvent::TurnFailed {
                error: ExecErrorBody {
                    message: message.to_string(),
                },
            });
            return;
        }
        self.human_error(message);
    }

    /// Stream-level unrecoverable error (no turn context), matching Codex's `error` event.
    fn stream_error(&mut self, message: &str) {
        if self.json {
            emit_json(&ExecEvent::Error {
                message: message.to_string(),
            });
            return;
        }
        self.human_error(message);
    }

    fn human_error(&mut self, message: &str) {
        if self.streamed_any && !self.trailing_newline {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout);
            let _ = stdout.flush();
            self.trailing_newline = true;
        }
        eprintln!("error: {message}");
    }

    fn finish(&mut self) {
        if !self.json && self.streamed_any && !self.trailing_newline {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout);
            let _ = stdout.flush();
            self.trailing_newline = true;
        }
    }
}

fn agent_message_item(id: &str, text: &str) -> ExecItem {
    ExecItem {
        id: id.to_string(),
        details: ExecItemDetails::AgentMessage {
            text: text.to_string(),
        },
    }
}

fn emit_json(event: &ExecEvent) {
    if let Ok(line) = serde_json::to_string(event) {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdin_context_appends_block_and_preserves_trailing_newline() {
        let combined = prompt_with_stdin_context("explain this", "let x = 1;");
        assert_eq!(combined, "explain this\n\n<stdin>\nlet x = 1;\n</stdin>");
        let combined = prompt_with_stdin_context("explain this", "let x = 1;\n");
        assert_eq!(combined, "explain this\n\n<stdin>\nlet x = 1;\n</stdin>");
    }

    #[test]
    fn thread_titles_are_bounded_single_lines() {
        assert_eq!(thread_title("fix the build"), "fix the build");
        assert_eq!(thread_title("first line\nsecond line"), "first line");
        assert_eq!(thread_title("   "), "exec session");
        let long = "x".repeat(200);
        assert_eq!(thread_title(&long).chars().count(), 80);
    }

    #[test]
    fn prompt_bytes_follow_codex_bom_handling() {
        assert_eq!(decode_prompt_bytes(b"hello").unwrap(), "hello");
        // UTF-16LE BOM + "hi"
        let utf16le = [0xFF, 0xFE, b'h', 0x00, b'i', 0x00];
        assert_eq!(decode_prompt_bytes(&utf16le).unwrap(), "hi");
        // UTF-16BE BOM + "hi"
        let utf16be = [0xFE, 0xFF, 0x00, b'h', 0x00, b'i'];
        assert_eq!(decode_prompt_bytes(&utf16be).unwrap(), "hi");
        assert!(decode_prompt_bytes(&[0xFF, 0xFE, 0x00, 0x00, 0x00]).is_err());
        assert!(decode_prompt_bytes(&[0xFF, 0xFE, b'h']).is_err());
        assert!(decode_prompt_bytes(&[0xC3, 0x28]).is_err());
    }

    #[test]
    fn exec_events_serialize_with_codex_field_names() {
        let started = serde_json::to_string(&ExecEvent::ThreadStarted {
            thread_id: "th_1".into(),
        })
        .unwrap();
        assert_eq!(started, r#"{"type":"thread.started","thread_id":"th_1"}"#);

        let turn = serde_json::to_string(&ExecEvent::TurnStarted {}).unwrap();
        assert_eq!(turn, r#"{"type":"turn.started"}"#);

        let item = serde_json::to_string(&ExecEvent::ItemCompleted {
            item: agent_message_item("msg_1", "done"),
        })
        .unwrap();
        assert_eq!(
            item,
            r#"{"type":"item.completed","item":{"id":"msg_1","type":"agent_message","text":"done"}}"#
        );

        let completed = serde_json::to_string(&ExecEvent::TurnCompleted {
            usage: ExecUsage::from(UsageTotals {
                requests: 1,
                failures: 0,
                input_tokens: 10,
                output_tokens: 4,
                cached_input_tokens: 2,
                reasoning_output_tokens: 3,
                cost_micros: 0,
            }),
        })
        .unwrap();
        assert_eq!(
            completed,
            r#"{"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":2,"cache_write_input_tokens":0,"output_tokens":4,"reasoning_output_tokens":3}}"#
        );

        let failed = serde_json::to_string(&ExecEvent::TurnFailed {
            error: ExecErrorBody {
                message: "boom".into(),
            },
        })
        .unwrap();
        assert_eq!(
            failed,
            r#"{"type":"turn.failed","error":{"message":"boom"}}"#
        );
    }

    #[test]
    fn message_text_joins_text_parts_like_the_core_message() {
        let row = MessageRow {
            id: "msg_1".into(),
            thread_id: "th_1".into(),
            role: "assistant".into(),
            parts: r#"[{"type":"text","text":"a"},{"type":"text","text":"b"}]"#.into(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            run_id: None,
        };
        assert_eq!(message_text(&row), "a\nb");
    }

    fn exec_args(sandbox: Option<SandboxMode>, bypass: bool) -> ExecArgs {
        ExecArgs {
            prompt: Some("hi".into()),
            json: false,
            color: ColorChoice::Never,
            output_last_message: None,
            ephemeral: false,
            skip_git_repo_check: false,
            model: None,
            cd: None,
            ignore_user_config: false,
            strict_config: false,
            ignore_rules: false,
            sandbox,
            bypass_approvals_and_sandbox: bypass,
            images: Vec::new(),
            config_overrides: Vec::new(),
            output_schema: None,
        }
    }

    #[test]
    fn sandbox_flags_only_tighten_or_warn() {
        let mut config = Config {
            security: phoenix_config::SecurityConfig {
                read_only: false,
                ..Default::default()
            },
            ..Default::default()
        };
        apply_security_flags(&mut config, &exec_args(Some(SandboxMode::ReadOnly), false));
        assert!(config.security.read_only);

        // workspace-write cannot re-enable writes once read_only is set.
        apply_security_flags(
            &mut config,
            &exec_args(Some(SandboxMode::WorkspaceWrite), false),
        );
        assert!(config.security.read_only);

        // danger-full-access does not grant bypass by itself.
        apply_security_flags(
            &mut config,
            &exec_args(Some(SandboxMode::DangerFullAccess), false),
        );
        assert!(config.security.max_auto_risk.is_empty());

        apply_security_flags(
            &mut config,
            &exec_args(Some(SandboxMode::DangerFullAccess), true),
        );
        assert_eq!(config.security.max_auto_risk, "privileged");
    }

    #[test]
    fn unsupported_flags_fail_loudly() {
        let mut args = exec_args(None, false);
        args.images.push(PathBuf::from("shot.png"));
        assert!(reject_unsupported(&args).is_err());
        let mut args = exec_args(None, false);
        args.config_overrides.push("model=x".into());
        assert!(reject_unsupported(&args).is_err());
        let mut args = exec_args(None, false);
        args.output_schema = Some(PathBuf::from("schema.json"));
        assert!(reject_unsupported(&args).is_err());
        assert!(reject_unsupported(&exec_args(None, false)).is_ok());
    }
}
