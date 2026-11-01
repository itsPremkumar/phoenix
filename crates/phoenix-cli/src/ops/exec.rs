//! `phoenix exec` — one non-interactive agent turn with Codex-style behavior.
//!
//! Prompt intake, JSONL event names, and the `<stdin>` block follow the Codex CLI semantics;
//! persistence, policy, and provider routing reuse Phoenix's persisted run lifecycle. Sessions
//! can be continued (`exec resume`) or branched (`exec fork`) through the thread store, and
//! `--output-schema` validates the final message against a bounded JSON Schema subset.

use std::collections::HashMap;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use phoenix_agent::{AgentRunner, AgentStreamEvent, ToolCallStatus};
use phoenix_config::{Config, ConfigLoadOptions, DatabaseEngine};
use phoenix_core::{
    ContentPart, EventId, MessageId, ProcessSandboxMode, RunId, Severity, ThreadId,
};
use phoenix_runtime::review::ReviewTarget;
use phoenix_storage_surrealdb::{EventRow, MessageRow, Store, ThreadRow, UsageTotals};
use serde::Serialize;
use serde_json::{json, Value};

use crate::cli::{
    ColorChoice, ExecArgs, ExecSubcommand, ForkArgs, ResumeArgs, ReviewArgs, SandboxMode,
};
use crate::setup;
use crate::usage::StoreUsageSink;

/// Run one non-interactive turn. Returns the process exit code.
pub async fn run(args: ExecArgs) -> Result<i32> {
    reject_unsupported(&args)?;
    // `--worktree` runs the turn in a dedicated checkout, isolated from the main tree.
    let mut created_worktree: Option<PathBuf> = None;
    if let Some(name) = args.worktree.as_deref() {
        let path = crate::worktree::create_for_run(name)?;
        created_worktree = Some(path);
        std::env::set_current_dir(created_worktree.as_ref().expect("worktree path"))?;
    }
    let result = run_in_current_dir(&args).await;
    if let Some(path) = &created_worktree {
        let _ = std::fs::remove_dir_all(path);
    }
    result
}

async fn run_in_current_dir(args: &ExecArgs) -> Result<i32> {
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
        if args.profile.is_some() || !args.config_overrides.is_empty() {
            // `--ignore-user-config` means "defaults only"; layering a profile or overrides
            // on built-in defaults would silently invent a configuration document.
            bail!("--profile and -c/--config need a configuration file; drop --ignore-user-config");
        }
        Config::default()
    } else {
        Config::load_with_options(ConfigLoadOptions {
            ignore_user_config: false,
            strict: args.strict_config,
            profile: args.profile.clone(),
            overrides: args.config_overrides.clone(),
        })?
    };
    // Local OSS providers (`--oss`, `--local-provider`) synthesize a keyless provider preset
    // (and its default model) before model selection runs.
    let local_provider = if let Some(provider) = args.local_provider {
        Some(provider.as_str())
    } else if args.oss {
        Some("ollama")
    } else {
        None
    };
    if let Some(provider) = local_provider {
        config.apply_local_provider(provider)?;
    }
    if let Some(model) = args
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        let resolved = match (local_provider, config.resolve_model_id(model)) {
            (_, Some(id)) => id,
            (Some(provider), None) => config.ensure_local_model(provider, model)?,
            // Unknown names are reported by `validate()` with the configured model list.
            (None, None) => model.to_string(),
        };
        config.default_model = Some(resolved);
    }
    if !args.add_dirs.is_empty() {
        for dir in &args.add_dirs {
            let canonical = std::fs::canonicalize(dir)
                .with_context(|| format!("--add-dir `{}` cannot be resolved", dir.display()))?;
            if !canonical.is_dir() {
                bail!("--add-dir `{}` is not a directory", canonical.display());
            }
            if !config.security.workspace_roots.contains(&canonical) {
                config.security.workspace_roots.push(canonical);
            }
        }
    }
    if let Some(effort) = args.reasoning_effort.as_deref() {
        let effort = effort.trim().to_ascii_lowercase();
        if phoenix_models::ReasoningEffort::parse(&effort).is_none() {
            bail!(
                "`--reasoning-effort {effort}` is not valid; expected minimal, low, medium or high"
            );
        }
        config.agent.reasoning_effort = Some(effort);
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

    // Fail fast on a broken schema before any session state changes.
    let output_schema = load_output_schema(args.output_schema.as_deref())?;
    let audit = security_overrides(&args);

    let (store, ephemeral_path) = open_store(&config, args.ephemeral)?;
    let result = dispatch(&args, &config, store, output_schema, audit).await;
    if let Some(path) = ephemeral_path {
        remove_database_files(&path);
    }
    result
}

async fn dispatch(
    args: &ExecArgs,
    config: &Config,
    store: Store,
    output_schema: Option<Value>,
    audit: Vec<String>,
) -> Result<i32> {
    match &args.command {
        None => {
            let prompt = resolve_prompt(args.prompt.as_deref())?;
            let thread_id = ThreadId::new();
            let title = thread_title(&prompt);
            store
                .create_thread(thread_id, Some(&title), current_workspace().as_deref())
                .await?;
            apply_configured_posture(config, &store, thread_id).await?;
            execute_turn(args, config, store, thread_id, prompt, output_schema, audit).await
        }
        Some(ExecSubcommand::Resume(resume)) => {
            resume_session(args, config, store, resume, output_schema, audit).await
        }
        Some(ExecSubcommand::Fork(fork)) => {
            fork_session(args, config, store, fork, output_schema, audit).await
        }
        Some(ExecSubcommand::Review(review)) => {
            review_session(args, config, store, review, output_schema, audit).await
        }
    }
}

/// Flags that Phoenix parses for CLI compatibility but cannot honor yet must fail loudly instead
/// of silently changing the requested behavior.
fn reject_unsupported(args: &ExecArgs) -> Result<()> {
    Ok(())
}

/// Load the `-i/--image` attachments as inline image parts.
///
/// Only image media types are accepted and each file is bounded; a non-image or an oversized
/// file is an error rather than a silent drop.
fn load_images(paths: &[PathBuf]) -> Result<Vec<phoenix_core::ContentPart>> {
    const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
    let mut parts = Vec::new();
    for path in paths {
        let bytes = std::fs::read(path)
            .with_context(|| format!("cannot read the image `{}`", path.display()))?;
        if bytes.len() > MAX_IMAGE_BYTES {
            bail!("the image `{}` is larger than 8 MiB", path.display());
        }
        let media_type = match path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref()
        {
            Some("png") => "image/png",
            Some("jpg") | Some("jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            other => bail!(
                "`{}` is not a supported image type{}",
                path.display(),
                other
                    .map(|kind| format!(" (`.{kind}`)"))
                    .unwrap_or_default()
            ),
        };
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        parts.push(phoenix_core::ContentPart::Image {
            media_type: media_type.to_string(),
            url: None,
            data_base64: Some(encoded),
        });
    }
    Ok(parts)
}

/// Map Codex-style sandbox/bypass flags onto Phoenix security settings. Phoenix only ever
/// *tightens* here: `read_only` stays authoritative and tool policy, path jails and executable
/// allowlists are never bypassed by a command-line flag.
///
/// `read-only` and `workspace-write` select the OS-enforced backend (`os_enforced`) with the
/// matching scope; a host without a backend rejects the configuration instead of running the
/// command unsandboxed. `danger-full-access` is the one flag that explicitly asks for *less*
/// containment: it falls back to `trusted_local` and is recorded in the run audit trail.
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
            config.security.sandbox_mode = crate::sandbox::scope_of(SandboxMode::ReadOnly);
            config.security.process_sandbox = ProcessSandboxMode::OsEnforced;
        }
        Some(SandboxMode::WorkspaceWrite) => {
            if config.security.read_only {
                eprintln!(
                    "warning: --sandbox workspace-write cannot widen `[security] read_only = true`; \
                     writes remain disabled"
                );
            }
            config.security.sandbox_mode = crate::sandbox::scope_of(SandboxMode::WorkspaceWrite);
            config.security.process_sandbox = ProcessSandboxMode::OsEnforced;
        }
        Some(SandboxMode::DangerFullAccess) => {
            eprintln!(
                "warning: --sandbox danger-full-access disables OS-enforced containment for this \
                 run; configured tool policy still applies"
            );
            if config.security.process_sandbox == ProcessSandboxMode::OsEnforced {
                config.security.process_sandbox = ProcessSandboxMode::TrustedLocal;
            }
            config.security.sandbox_mode = crate::sandbox::scope_of(SandboxMode::DangerFullAccess);
            if !args.bypass_approvals_and_sandbox {
                eprintln!(
                    "warning: use --dangerously-bypass-approvals-and-sandbox to also disable \
                     approval prompts"
                );
            }
        }
    }
}

/// Security-relevant CLI overrides that must leave a per-run audit trail.
fn security_overrides(args: &ExecArgs) -> Vec<String> {
    let mut overrides = Vec::new();
    if matches!(args.sandbox, Some(SandboxMode::DangerFullAccess)) {
        overrides.push("sandbox=danger-full-access".to_string());
    }
    if args.bypass_approvals_and_sandbox {
        overrides.push("dangerously-bypass-approvals-and-sandbox".to_string());
    }
    if let Some(mode) = args.permission_mode {
        overrides.push(format!("permission-mode={}", mode.as_str()));
    }
    overrides
}

/// Apply the session posture a run asked for.
///
/// The mode is written to the session rather than held in the process, so it survives
/// the turn and applies to the next one too. A resumed session keeps the posture it
/// already had; a flag overrides it.
async fn apply_session_posture(args: &ExecArgs, store: &Store, thread_id: ThreadId) -> Result<()> {
    if let Some(mode) = args.permission_mode {
        store
            .set_thread_mode(&thread_id.to_string(), mode.as_str())
            .await?;
    }
    if let Some(name) = args.session_name.as_deref() {
        store
            .set_thread_session_name(&thread_id.to_string(), name)
            .await
            .map_err(|error| anyhow::anyhow!("the session name was refused: {error}"))?;
    }
    Ok(())
}

/// Apply the posture a *new* session starts with.
///
/// A configuration file that names a mode the session may not start in is reported
/// rather than ignored: an operator who wrote `bypassPermissions` in a settings file
/// and got `default` would have no way to tell.
async fn apply_configured_posture(
    config: &Config,
    store: &Store,
    thread_id: ThreadId,
) -> Result<()> {
    if let Some(requested) = config.permissions_default_mode_request() {
        if let Some(mode) = config.permissions_default_mode() {
            store
                .set_thread_mode(&thread_id.to_string(), mode.as_str())
                .await?;
        } else {
            eprintln!(
                "warning: `permissions.default_mode = \"{}\"` is ignored; that mode widens what \
                 the operator's rules allow, so it needs an explicit --permission-mode flag",
                requested.as_str()
            );
        }
    }
    Ok(())
}

pub(crate) fn open_store(config: &Config, ephemeral: bool) -> Result<(Store, Option<PathBuf>)> {
    ensure_sqlite_engine(config)?;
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

/// Refuse SQLite-backed commands when the operator selected SurrealDB.
///
/// This keeps every command using the shared Store constructor from silently writing
/// SQLite after a SurrealDB selection. SurrealDB-backed commands opt in explicitly.
pub(crate) fn ensure_sqlite_engine(config: &Config) -> Result<()> {
    if config.database.engine == DatabaseEngine::Surreal {
        bail!(
            "this Phoenix command still requires the SQLite-backed runtime; SurrealDB command coverage is partial and no silent SQLite fallback is allowed"
        );
    }
    Ok(())
}

/// Export the run's usage as OTLP metrics when an endpoint is configured.
///
/// The export is best-effort: a failure is logged and the run continues.
async fn export_metrics(config: &Config, run_id: &str, usage: &UsageTotals) {
    let endpoint = config.observability.otlp_endpoint.trim();
    if endpoint.is_empty() {
        return;
    }
    let exporter = phoenix_observability::Exporter::new(endpoint);
    let records = vec![
        phoenix_observability::ExportRecord::new(
            "phoenix.turn.input_tokens",
            usage.input_tokens as f64,
        )
        .with_attribute("run", run_id),
        phoenix_observability::ExportRecord::new(
            "phoenix.turn.output_tokens",
            usage.output_tokens as f64,
        )
        .with_attribute("run", run_id),
        phoenix_observability::ExportRecord::new(
            "phoenix.turn.cached_input_tokens",
            usage.cached_input_tokens as f64,
        )
        .with_attribute("run", run_id),
    ];
    if let Err(error) = exporter.export(&records).await {
        eprintln!("warning: {error}");
    }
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

fn current_workspace() -> Option<String> {
    std::env::current_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

async fn resume_session(
    args: &ExecArgs,
    config: &Config,
    store: Store,
    resume: &ResumeArgs,
    output_schema: Option<Value>,
    audit: Vec<String>,
) -> Result<i32> {
    let (session, prompt_arg) = split_resume_positionals(resume);
    let thread = resolve_thread(&store, session.as_deref(), resume.last, resume.all).await?;
    let prompt = match prompt_arg {
        Some(prompt) => Some(resolve_prompt(Some(&prompt))?),
        None if !std::io::stdin().is_terminal() => Some(resolve_prompt(None)?),
        None => None,
    };
    let thread_id = parse_thread_id(&thread)?;
    match prompt {
        Some(prompt) => {
            execute_turn(args, config, store, thread_id, prompt, output_schema, audit).await
        }
        None => {
            print_session_summary(args, &store, &thread).await?;
            Ok(0)
        }
    }
}

async fn fork_session(
    args: &ExecArgs,
    config: &Config,
    store: Store,
    fork: &ForkArgs,
    output_schema: Option<Value>,
    audit: Vec<String>,
) -> Result<i32> {
    let source = resolve_thread(&store, Some(&fork.session_id), false, true).await?;
    let source_id = parse_thread_id(&source)?;
    let prompt = match &fork.prompt {
        Some(prompt) => Some(resolve_prompt(Some(prompt))?),
        None if !std::io::stdin().is_terminal() => Some(resolve_prompt(None)?),
        None => None,
    };
    let title = fork_title(source.title.as_deref());
    let new_id = ThreadId::new();
    store
        .create_thread(new_id, Some(&title), current_workspace().as_deref())
        .await?;
    let copied = copy_thread_messages(&store, source_id, new_id).await?;
    match prompt {
        Some(prompt) => {
            execute_turn(args, config, store, new_id, prompt, output_schema, audit).await
        }
        None => {
            let mut output = ExecOutput::new(args);
            output.thread_started(&new_id.to_string());
            if !args.json {
                eprintln!("forked {copied} message(s) from {}", source.id);
            }
            Ok(0)
        }
    }
}

/// Run `exec review`: collect a bounded review context with git, then run one review turn on a
/// fresh thread. Resolving the target and building the prompt is shared with nothing else; the
/// turn itself is the ordinary exec pipeline so `--json`, sandboxing and output flags all apply.
async fn review_session(
    args: &ExecArgs,
    config: &Config,
    store: Store,
    review: &ReviewArgs,
    output_schema: Option<Value>,
    audit: Vec<String>,
) -> Result<i32> {
    let target = review_target(review)?;
    let target = match target {
        // Custom instructions follow the shared prompt intake: `-` reads stdin, and piped
        // stdin is appended as a `<stdin>` block.
        ReviewTarget::Custom { instructions } => ReviewTarget::Custom {
            instructions: resolve_prompt(Some(&instructions))?,
        },
        other => other,
    };
    let cwd = std::env::current_dir().context("cannot determine the working directory")?;
    let context = phoenix_runtime::review::resolve_review(&cwd, target)
        .map_err(|error| anyhow!("{error}"))?;
    let thread_id = ThreadId::new();
    let title = thread_title(&format!("review: {}", context.hint));
    store
        .create_thread(thread_id, Some(&title), current_workspace().as_deref())
        .await?;
    execute_turn(
        args,
        config,
        store,
        thread_id,
        context.prompt,
        output_schema,
        audit,
    )
    .await
}

/// Map review flags onto a target. clap enforces the flag conflicts; this selects the mode and
/// reproduces Codex's guidance when none was given.
fn review_target(review: &ReviewArgs) -> Result<ReviewTarget> {
    if review.uncommitted {
        Ok(ReviewTarget::Uncommitted)
    } else if let Some(branch) = review.base.clone() {
        Ok(ReviewTarget::Base { branch })
    } else if let Some(sha) = review.commit.clone() {
        Ok(ReviewTarget::Commit {
            sha,
            title: review.commit_title.clone(),
        })
    } else if let Some(prompt) = &review.prompt {
        Ok(ReviewTarget::Custom {
            instructions: prompt.clone(),
        })
    } else {
        bail!("Specify --uncommitted, --base, --commit, or provide custom review instructions")
    }
}

/// Codex interprets the first positional of `resume` as the prompt when `--last` is present and
/// no second positional was given. clap cannot express that conditional meaning, so it is
/// reinterpreted here.
fn split_resume_positionals(resume: &ResumeArgs) -> (Option<String>, Option<String>) {
    if resume.last && resume.prompt.is_none() {
        (None, resume.session_id.clone())
    } else {
        (resume.session_id.clone(), resume.prompt.clone())
    }
}

async fn resolve_thread(
    store: &Store,
    reference: Option<&str>,
    last: bool,
    all: bool,
) -> Result<ThreadRow> {
    let workspace = current_workspace();
    match reference {
        Some(reference) => {
            if let Ok(id) = reference.parse::<ThreadId>() {
                if let Some(thread) = store.get_thread(id).await? {
                    return Ok(thread);
                }
                bail!("no recorded session with id `{reference}`");
            }
            let threads = store.list_threads(500).await?;
            let mut named: Vec<ThreadRow> = threads
                .into_iter()
                .filter(|thread| all || workspace_matches(thread, workspace.as_deref()))
                .filter(|thread| thread.title.as_deref() == Some(reference))
                .collect();
            if named.is_empty() {
                bail!(
                    "no recorded session named `{reference}` in this workspace; \
                     pass --all to search every workspace"
                );
            }
            Ok(named.remove(0))
        }
        None => {
            if !last {
                bail!(
                    "provide a session id or title, or use --last to pick the most recent session"
                );
            }
            let threads = store.list_threads(500).await?;
            threads
                .into_iter()
                .find(|thread| all || workspace_matches(thread, workspace.as_deref()))
                .ok_or_else(|| {
                    anyhow!("no recorded sessions for this workspace; pass --all to search every workspace")
                })
        }
    }
}

fn workspace_matches(thread: &ThreadRow, workspace: Option<&str>) -> bool {
    let (Some(stored), Some(current)) = (thread.workspace.as_deref(), workspace) else {
        // Sessions without a recorded workspace stay visible everywhere.
        return true;
    };
    let stored = normalize_workspace(stored);
    let current = normalize_workspace(current);
    #[cfg(windows)]
    {
        stored.to_lowercase() == current.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        stored == current
    }
}

fn normalize_workspace(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|canonical| canonical.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

fn parse_thread_id(thread: &ThreadRow) -> Result<ThreadId> {
    thread
        .id
        .parse()
        .with_context(|| format!("stored thread id `{}` is invalid", thread.id))
}

/// Copy every persisted message into a fresh thread. Copies receive new ids and drop the run
/// link; the source thread is never touched.
pub(crate) async fn copy_thread_messages(
    store: &Store,
    source: ThreadId,
    target: ThreadId,
) -> Result<usize> {
    let rows = store.list_messages(source, 500).await?;
    let count = rows.len();
    for row in rows {
        store
            .insert_message(&MessageRow {
                id: MessageId::new().to_string(),
                thread_id: target.to_string(),
                role: row.role,
                parts: row.parts,
                tool_calls: row.tool_calls,
                tool_call_id: row.tool_call_id,
                name: row.name,
                created_at: row.created_at,
                run_id: None,
            })
            .await?;
    }
    Ok(count)
}

async fn print_session_summary(args: &ExecArgs, store: &Store, thread: &ThreadRow) -> Result<()> {
    let mut output = ExecOutput::new(args);
    output.thread_started(&thread.id);
    if args.json {
        return Ok(());
    }
    if let Some(title) = thread.title.as_deref() {
        eprintln!("title: {title}");
    }
    if let Some(workspace) = thread.workspace.as_deref() {
        eprintln!("workspace: {workspace}");
    }
    let messages = store.list_messages(parse_thread_id(thread)?, 500).await?;
    if let Some(text) = messages
        .iter()
        .rev()
        .find(|message| message.role == "assistant")
        .map(message_text)
    {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        if !text.ends_with('\n') {
            let _ = stdout.write_all(b"\n");
        }
        let _ = stdout.flush();
    }
    Ok(())
}

async fn execute_turn(
    args: &ExecArgs,
    config: &Config,
    store: Store,
    thread_id: ThreadId,
    prompt: String,
    output_schema: Option<Value>,
    audit: Vec<String>,
) -> Result<i32> {
    let usage_sink = Arc::new(StoreUsageSink::new(store.clone()));
    // The posture the run asked for is written to the session before the turn starts,
    // so the very first decision of the turn is made under it.
    apply_session_posture(args, &store, thread_id).await?;
    // The provider capture is opt-in and always redacted.
    let capture = phoenix_models::build_capture(config);
    let models = match capture.as_ref() {
        Some((sink, redactor)) => phoenix_models::ModelRouter::build_with_capture(
            config,
            Some(usage_sink),
            None,
            Some((sink.clone(), redactor.clone())),
        )
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?,
        None => phoenix_models::build_router(config, Some(usage_sink), None)
            .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?,
    };
    let cognition_enabled = config.memory.cognition.enabled
        && config
            .plugins
            .get(phoenix_cognition::CognitionPlugin::ID)
            .is_none_or(|activation| activation.enabled);
    let (cognition_plugins, cognition_unavailable) = if cognition_enabled {
        match phoenix_cognition::service_from_config(config, "local", "default").await {
            Ok(Some(service)) => (Some(phoenix_cognition::CognitionPlugin::builtin_plugins(service)?), None),
            Ok(None) => (None, None),
            Err(error) => {
                let reason = format!("cognition service could not be opened: {error}");
                tracing::warn!(%error, "the cognition layer could not be opened; it stays unavailable");
                (None, Some(reason))
            }
        }
    } else {
        (None, None)
    };
    let extra_plugins = cognition_plugins.unwrap_or_default();
    let (mut tools, _plugin_host, _statuses) =
        setup::build_tooling_with(config, store.clone(), args.ignore_rules, extra_plugins)
            .await
            .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    if let Some(reason) = cognition_unavailable {
        tools = tools
            .with_unavailable_plugin(phoenix_cognition::CognitionPlugin::ID, reason)
            .map_err(|error| anyhow::anyhow!("cannot record cognition plugin failure: {error}"))?;
    }
    let reviewer = setup::guardian_approval_reviewer(config, &models);
    let mut agent = AgentRunner::new(store.clone(), config.clone(), models, tools)
        .with_auto_review(args.approve_for_me);
    // `AgentRunner::new` resolves the stateful-agent service from the plugin-host runtime
    // services installed by `build_tooling`; do not open a second database connection here.
    // The cognition service is resolved from the same plugin host as the tool registry;
    // an explicit plugin disable or failed service construction is never bypassed here.
    if let Some(reviewer) = reviewer {
        agent = agent.with_approval_reviewer(reviewer);
    }
    // The editor's context is optional and untrusted; a missing or broken file is an
    // error the operator sees, not a silent omission.
    if let Some(path) = &args.ide_context {
        let context =
            crate::ide_context::read_file(path).map_err(|error| anyhow::anyhow!("{error}"))?;
        agent = agent.with_ide_context(crate::ide_context::render(&context));
    }

    let prompt = match &output_schema {
        Some(schema) => prompt_with_output_schema(prompt, schema),
        None => prompt,
    };

    let mut output = ExecOutput::new(args);
    output.thread_started(&thread_id.to_string());
    output.turn_started();

    let attachments = load_images(&args.images)?;
    let mut receiver = if attachments.is_empty() {
        agent.execute_turn_stream(thread_id, prompt)
    } else {
        agent.execute_turn_stream_with_attachments(thread_id, prompt, attachments)
    };
    let mut item_id: Option<String> = None;
    let mut streamed = String::new();
    let mut streamed_any = false;
    let mut final_text: Option<String> = None;
    let mut tool_arguments: HashMap<String, Value> = HashMap::new();

    // Codex parity: Ctrl-C interrupts the active turn (repeated signals are idempotent), and
    // background exec sessions survive the interruption.
    let (interrupt_tx, mut interrupt_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = interrupt_tx.send(());
        }
    });
    let mut interrupt_open = true;
    let mut interrupt_pending = false;
    let mut active_run: Option<String> = None;

    loop {
        let event = tokio::select! {
            maybe_interrupt = interrupt_rx.recv(), if interrupt_open => {
                if maybe_interrupt.is_some() {
                    match active_run.as_deref().map(str::parse::<RunId>) {
                        Some(Ok(run_id)) => {
                            let _ = agent.request_run_cancellation(run_id).await;
                        }
                        // The run has not started yet; cancel it as soon as it does.
                        _ => interrupt_pending = true,
                    }
                } else {
                    interrupt_open = false;
                }
                continue;
            }
            event = receiver.recv() => match event {
                Some(event) => event,
                None => break,
            },
        };
        match event {
            AgentStreamEvent::Started { run_id } => {
                item_id = Some(format!("msg_{run_id}_0"));
                active_run = Some(run_id.clone());
                if interrupt_pending {
                    interrupt_pending = false;
                    if let Ok(run_id) = run_id.parse::<RunId>() {
                        let _ = agent.request_run_cancellation(run_id).await;
                    }
                }
                if !audit.is_empty() {
                    append_audit_event(&store, &run_id, &audit).await?;
                }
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
            AgentStreamEvent::ToolCallStarted {
                call_id,
                tool,
                arguments,
                ..
            } => {
                // Codex emits file changes only once they complete.
                if !matches!(tool.as_str(), "fs_write" | "fs_mkdir" | "fs_copy") {
                    let item = tool_item(&call_id, &tool, &arguments, None);
                    output.tool_started(&item);
                }
                tool_arguments.insert(call_id, arguments);
            }
            AgentStreamEvent::ToolCallCompleted {
                call_id,
                tool,
                is_error,
                status,
                output: tool_output,
                structured,
                ..
            } => {
                let completion = ToolCompletion {
                    is_error,
                    status,
                    output: tool_output,
                    structured,
                };
                let arguments = tool_arguments
                    .remove(&call_id)
                    .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
                let item = tool_item(&call_id, &tool, &arguments, Some(&completion));
                output.tool_completed(&item);
            }
            AgentStreamEvent::TurnDiff { unified_diff, .. } => {
                output.turn_diff(&unified_diff);
            }
            AgentStreamEvent::ContextFragments { .. } => {}
            AgentStreamEvent::Completed { message_id, run_id } => {
                // The final assistant message is the source of truth; streamed deltas can span
                // intermediate tool-call steps and are only a live approximation.
                let text = match final_message_text(&store, thread_id, &message_id).await {
                    Some(text) if !text.is_empty() => text,
                    _ => std::mem::take(&mut streamed),
                };
                if let Some(schema) = &output_schema {
                    if let Err(message) = validate_final_json(&text, schema) {
                        output.failure(&message);
                        return Ok(1);
                    }
                }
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
                export_metrics(config, &run_id, &usage).await;
                final_text = Some(text);
            }
            AgentStreamEvent::Error { message, cancelled } => {
                if cancelled {
                    // Codex parity: an interrupted turn prints `turn interrupted`, emits no
                    // turn event, and exits 0.
                    output.cancelled();
                    return Ok(0);
                }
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

/// Persist the CLI overrides that shaped this run. Audit failures abort the turn: a security
/// override without its record must not silently pass.
async fn append_audit_event(store: &Store, run_id: &str, overrides: &[String]) -> Result<()> {
    store
        .append_event(&EventRow {
            id: EventId::new().to_string(),
            run_id: run_id.to_string(),
            seq: 0,
            kind: "security.override".into(),
            severity: Severity::Warn.as_str().into(),
            message: format!(
                "CLI security overrides active for this run: {}",
                overrides.join(", ")
            ),
            payload: json!({"overrides": overrides}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await?;
    Ok(())
}

const MAX_OUTPUT_SCHEMA_BYTES: u64 = 256 * 1024;

fn load_output_schema(path: Option<&Path>) -> Result<Option<Value>> {
    let Some(path) = path else {
        return Ok(None);
    };
    let metadata = std::fs::metadata(path)
        .with_context(|| format!("cannot read output schema `{}`", path.display()))?;
    if metadata.len() > MAX_OUTPUT_SCHEMA_BYTES {
        bail!(
            "output schema `{}` exceeds the {MAX_OUTPUT_SCHEMA_BYTES}-byte limit",
            path.display()
        );
    }
    let bytes = std::fs::read(path)
        .with_context(|| format!("cannot read output schema `{}`", path.display()))?;
    let schema: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("output schema `{}` is not valid JSON", path.display()))?;
    if !schema.is_object() {
        bail!(
            "output schema `{}` must be a JSON object (a schema document)",
            path.display()
        );
    }
    Ok(Some(schema))
}

fn prompt_with_output_schema(prompt: String, schema: &Value) -> String {
    let schema_text = serde_json::to_string_pretty(schema).unwrap_or_else(|_| schema.to_string());
    format!(
        "{prompt}\n\n<output_schema>\n{schema_text}\n</output_schema>\n\
         Your final response must be a single JSON value that conforms to this schema. \
         Respond with JSON only."
    )
}

fn validate_final_json(text: &str, schema: &Value) -> Result<(), String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("final response is not valid JSON: {error}"))?;
    phoenix_tools::validate_json_schema(schema, &value)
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

fn fork_title(source: Option<&str>) -> String {
    let base = source.unwrap_or("exec session");
    let title: String = format!("{base} (fork)").chars().take(80).collect();
    title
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

#[derive(Debug, Clone, Serialize)]
struct ExecItem {
    id: String,
    #[serde(flatten)]
    details: ExecItemDetails,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ExecItemDetails {
    AgentMessage {
        text: String,
    },
    CommandExecution {
        command: String,
        aggregated_output: String,
        exit_code: Option<i64>,
        status: CommandExecutionStatus,
    },
    FileChange {
        changes: Vec<FileUpdateChange>,
        status: PatchApplyStatus,
    },
    McpToolCall {
        server: String,
        tool: String,
        arguments: Value,
        result: Option<McpToolCallResult>,
        error: Option<ExecErrorBody>,
        status: McpToolCallStatus,
    },
    /// Codex's web-search item: the query and the results the model will read.
    WebSearch {
        query: String,
        results: Vec<WebSearchResult>,
        status: WebSearchStatus,
    },
}

#[derive(Debug, Clone, Serialize)]
struct WebSearchResult {
    title: String,
    url: String,
    snippet: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
enum WebSearchStatus {
    InProgress,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
enum CommandExecutionStatus {
    InProgress,
    Completed,
    Failed,
    /// The call was rejected before running (policy or operator denial), matching Codex.
    Declined,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
enum PatchApplyStatus {
    InProgress,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
enum McpToolCallStatus {
    InProgress,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
struct FileUpdateChange {
    path: String,
    kind: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct McpToolCallResult {
    content: Vec<Value>,
    structured_content: Option<Value>,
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

#[derive(Debug, Serialize, Clone)]
struct ExecErrorBody {
    message: String,
}

/// One tool completion, carrying the machine-readable payload when the tool produced one.
struct ToolCompletion {
    is_error: bool,
    status: ToolCallStatus,
    output: String,
    structured: Option<Value>,
}

/// Codex's command-execution item statuses: a call rejected before running is `declined`, and
/// the item schema has no aborted state, so an interrupted call reports failed with its aborted
/// output.
fn command_execution_status(status: ToolCallStatus) -> CommandExecutionStatus {
    match status {
        ToolCallStatus::Completed => CommandExecutionStatus::Completed,
        ToolCallStatus::Declined => CommandExecutionStatus::Declined,
        ToolCallStatus::Failed | ToolCallStatus::Aborted => CommandExecutionStatus::Failed,
    }
}

/// Patch items follow Codex's `PatchApplyStatus`, which only has completed/failed.
fn patch_apply_status(status: ToolCallStatus) -> PatchApplyStatus {
    match status {
        ToolCallStatus::Completed => PatchApplyStatus::Completed,
        ToolCallStatus::Failed | ToolCallStatus::Declined | ToolCallStatus::Aborted => {
            PatchApplyStatus::Failed
        }
    }
}

fn tool_item(
    call_id: &str,
    tool: &str,
    arguments: &Value,
    completion: Option<&ToolCompletion>,
) -> ExecItem {
    let id = if call_id.is_empty() {
        format!("tool_{tool}")
    } else {
        call_id.to_string()
    };
    let details = match tool {
        "shell_exec" | "exec_command" => ExecItemDetails::CommandExecution {
            command: shell_command_display(arguments, completion),
            aggregated_output: completion.map(command_output_text).unwrap_or_default(),
            exit_code: completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("exit_code"))
                .and_then(Value::as_i64),
            status: completion.map_or(CommandExecutionStatus::InProgress, |completion| {
                command_execution_status(completion.status)
            }),
        },
        "write_stdin" => ExecItemDetails::CommandExecution {
            command: write_stdin_display(arguments),
            aggregated_output: completion.map(command_output_text).unwrap_or_default(),
            exit_code: completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("exit_code"))
                .and_then(Value::as_i64),
            status: completion.map_or(CommandExecutionStatus::InProgress, |completion| {
                command_execution_status(completion.status)
            }),
        },
        "fs_write" => {
            let path = completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("path"))
                .and_then(Value::as_str)
                .or_else(|| arguments.get("path").and_then(Value::as_str))
                .unwrap_or("(unknown)")
                .to_string();
            let kind = completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("created"))
                .and_then(Value::as_bool)
                .map(|created| if created { "add" } else { "update" })
                .unwrap_or("update");
            ExecItemDetails::FileChange {
                changes: vec![FileUpdateChange { path, kind }],
                status: completion.map_or(PatchApplyStatus::InProgress, |completion| {
                    patch_apply_status(completion.status)
                }),
            }
        }
        "fs_mkdir" => {
            // A directory creation is a workspace change, so it is published as a file
            // change rather than a generic tool call.
            let path = completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("path"))
                .and_then(Value::as_str)
                .or_else(|| arguments.get("path").and_then(Value::as_str))
                .unwrap_or("(unknown)")
                .to_string();
            ExecItemDetails::FileChange {
                changes: vec![FileUpdateChange { path, kind: "add" }],
                status: completion.map_or(PatchApplyStatus::InProgress, |completion| {
                    patch_apply_status(completion.status)
                }),
            }
        }
        "fs_copy" => {
            // A copy creates a new tree at the destination; the destination is the path
            // the change is reported under.
            let path = completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("destination"))
                .and_then(Value::as_str)
                .or_else(|| arguments.get("destination").and_then(Value::as_str))
                .unwrap_or("(unknown)")
                .to_string();
            ExecItemDetails::FileChange {
                changes: vec![FileUpdateChange { path, kind: "add" }],
                status: completion.map_or(PatchApplyStatus::InProgress, |completion| {
                    patch_apply_status(completion.status)
                }),
            }
        }
        "apply_patch" => {
            // Codex publishes the parsed patch as the file-change list when the item starts
            // and keeps it for the completed item, so a failed apply still lists the
            // attempt. Phoenix follows that for the start event and prefers the committed
            // delta reported by the tool when a later hunk failed, which keeps the
            // completed list confined to changes that actually landed. Moves map onto a
            // plain `update` entry carrying the source path; the exec item shape is the
            // shared Codex one, so no extra fields are exposed here.
            let planned = apply_patch_changes(arguments);
            let changes = completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("changes"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            let path = item.get("path").and_then(Value::as_str)?.to_string();
                            let kind = match item.get("kind").and_then(Value::as_str) {
                                Some("add") => "add",
                                Some("delete") => "delete",
                                _ => "update",
                            };
                            Some(FileUpdateChange { path, kind })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or(planned);
            ExecItemDetails::FileChange {
                changes,
                status: completion.map_or(PatchApplyStatus::InProgress, |completion| {
                    patch_apply_status(completion.status)
                }),
            }
        }
        "web_search" => {
            let query = arguments
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let results = completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("results"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| WebSearchResult {
                            title: item
                                .get("title")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            url: item
                                .get("url")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            snippet: item
                                .get("snippet")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let status = match completion {
                None => WebSearchStatus::InProgress,
                Some(completion) if completion.is_error => WebSearchStatus::Failed,
                Some(_) => WebSearchStatus::Completed,
            };
            ExecItemDetails::WebSearch {
                query,
                results,
                status,
            }
        }
        _ => {
            let (result, error, status) = match completion {
                None => (None, None, McpToolCallStatus::InProgress),
                Some(completion) if completion.is_error => (
                    None,
                    Some(ExecErrorBody {
                        message: completion.output.clone(),
                    }),
                    McpToolCallStatus::Failed,
                ),
                Some(completion) => (
                    Some(McpToolCallResult {
                        content: vec![json!({"type": "text", "text": completion.output})],
                        structured_content: completion.structured.clone(),
                    }),
                    None,
                    McpToolCallStatus::Completed,
                ),
            };
            ExecItemDetails::McpToolCall {
                server: "phoenix".into(),
                tool: tool.to_string(),
                arguments: arguments.clone(),
                result,
                error,
                status,
            }
        }
    };
    ExecItem { id, details }
}

/// Planned file-change list for an `apply_patch` invocation, parsed from the patch text so
/// the started and completed exec items carry the same Codex-shaped catalogue even before
/// the tool reports back. Unparseable patches yield an empty list.
fn apply_patch_changes(arguments: &Value) -> Vec<FileUpdateChange> {
    arguments
        .get("patch")
        .and_then(Value::as_str)
        .and_then(|patch| phoenix_apply_patch::parse_patch(patch).ok())
        .map(|parsed| {
            parsed
                .hunks
                .iter()
                .map(|hunk| {
                    let kind = match hunk {
                        phoenix_apply_patch::parser::Hunk::AddFile { .. } => "add",
                        phoenix_apply_patch::parser::Hunk::DeleteFile { .. } => "delete",
                        phoenix_apply_patch::parser::Hunk::UpdateFile { .. } => "update",
                    };
                    FileUpdateChange {
                        path: hunk.path().to_string(),
                        kind,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn shell_command_display(arguments: &Value, completion: Option<&ToolCompletion>) -> String {
    let program = arguments
        .get("program")
        .and_then(Value::as_str)
        .or_else(|| {
            completion
                .and_then(|completion| completion.structured.as_ref())
                .and_then(|structured| structured.get("program"))
                .and_then(Value::as_str)
        })
        .unwrap_or("");
    let empty = Vec::new();
    let args = arguments
        .get("args")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let mut parts = vec![program.to_string()];
    for argument in args {
        if let Some(argument) = argument.as_str() {
            parts.push(quote_argument(argument));
        }
    }
    parts.join(" ").trim().to_string()
}

fn quote_argument(argument: &str) -> String {
    if argument.chars().any(char::is_whitespace) {
        format!("\"{argument}\"")
    } else {
        argument.to_string()
    }
}

fn write_stdin_display(arguments: &Value) -> String {
    let session_id = arguments
        .get("session_id")
        .and_then(Value::as_u64)
        .map(|session_id| session_id.to_string())
        .unwrap_or_else(|| "?".to_string());
    match arguments.get("chars").and_then(Value::as_str) {
        Some(chars) if !chars.is_empty() => {
            format!("write_stdin session {session_id} ({} bytes)", chars.len())
        }
        _ => format!("write_stdin session {session_id} (poll)"),
    }
}

fn command_output_text(completion: &ToolCompletion) -> String {
    let Some(structured) = &completion.structured else {
        return completion.output.clone();
    };
    let stdout = structured
        .get("stdout")
        .and_then(Value::as_str)
        .unwrap_or("");
    let stderr = structured
        .get("stderr")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut text = stdout.to_string();
    if !stderr.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(stderr);
    }
    if text.is_empty() {
        completion.output.clone()
    } else {
        text
    }
}

/// Human-readable vs JSONL output for one exec run.
struct ExecOutput {
    json: bool,
    color: bool,
    streamed_any: bool,
    trailing_newline: bool,
    last_turn_diff: String,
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
            last_turn_diff: String::new(),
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

    fn tool_started(&mut self, item: &ExecItem) {
        if self.json {
            emit_json(&ExecEvent::ItemStarted { item: item.clone() });
        } else {
            self.human_tool(item, false);
        }
    }

    fn tool_completed(&mut self, item: &ExecItem) {
        if self.json {
            emit_json(&ExecEvent::ItemCompleted { item: item.clone() });
        } else {
            self.human_tool(item, true);
        }
    }

    fn human_tool(&mut self, item: &ExecItem, completed: bool) {
        match &item.details {
            ExecItemDetails::AgentMessage { .. } => {}
            ExecItemDetails::CommandExecution {
                command,
                aggregated_output,
                exit_code,
                status,
            } => {
                if !completed {
                    self.dim_line(&format!("tool: shell_exec {command}"));
                    return;
                }
                if !aggregated_output.is_empty() {
                    let mut stdout = std::io::stdout().lock();
                    let _ = stdout.write_all(aggregated_output.as_bytes());
                    if !aggregated_output.ends_with('\n') {
                        let _ = stdout.write_all(b"\n");
                    }
                    let _ = stdout.flush();
                    self.trailing_newline = true;
                }
                let detail = exit_code
                    .map(|code| format!("exit code {code}"))
                    .unwrap_or_else(|| "signal or timeout".to_string());
                let failed = matches!(status, CommandExecutionStatus::Failed);
                self.dim_line(&format!(
                    "tool: shell_exec finished ({detail}){}",
                    if failed { " [failed]" } else { "" }
                ));
            }
            ExecItemDetails::FileChange { changes, status } => {
                let failed = matches!(status, PatchApplyStatus::Failed);
                let list = changes
                    .iter()
                    .map(|change| format!("{} ({})", change.path, change.kind))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.dim_line(&format!(
                    "tool: write {list}{}",
                    if failed { " [failed]" } else { "" }
                ));
            }
            ExecItemDetails::McpToolCall {
                tool,
                status,
                error,
                ..
            } => match (completed, error) {
                (false, _) => self.dim_line(&format!("tool: {tool}")),
                (true, Some(error)) => {
                    self.dim_line(&format!("tool: {tool} failed: {}", error.message))
                }
                (true, None) => {
                    let _ = status;
                    self.dim_line(&format!("tool: {tool} finished"));
                }
            },
            ExecItemDetails::WebSearch {
                query,
                results,
                status,
            } => {
                let failed = matches!(status, WebSearchStatus::Failed);
                if !completed {
                    self.dim_line(&format!("tool: web_search {query}"));
                    return;
                }
                self.dim_line(&format!(
                    "tool: web_search returned {} result(s){}",
                    results.len(),
                    if failed { " [failed]" } else { "" }
                ));
            }
        }
    }

    fn dim_line(&self, text: &str) {
        if self.color {
            eprintln!("\x1b[2m{text}\x1b[0m");
        } else {
            eprintln!("{text}");
        }
    }

    fn turn_completed(&mut self, usage: UsageTotals) {
        if self.json {
            emit_json(&ExecEvent::TurnCompleted {
                usage: ExecUsage::from(usage),
            });
        }
    }

    /// Print the accumulated turn diff to stderr when it changed and is non-empty, like Codex.
    /// Empty updates (an inexact patch invalidated tracking) only update the remembered text,
    /// so a later restored diff renders again. JSONL output carries no turn-diff item.
    fn turn_diff(&mut self, unified_diff: &str) {
        if self.json {
            return;
        }
        if unified_diff != self.last_turn_diff && !unified_diff.trim().is_empty() {
            eprintln!("{unified_diff}");
        }
        self.last_turn_diff = unified_diff.to_string();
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

    /// An interrupted turn: Codex prints `turn interrupted`, emits no turn event, and exits 0.
    fn cancelled(&mut self) {
        if self.json {
            return;
        }
        if self.streamed_any && !self.trailing_newline {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout);
            let _ = stdout.flush();
            self.trailing_newline = true;
        }
        self.dim_line("turn interrupted");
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
        assert_eq!(fork_title(Some("fix the build")), "fix the build (fork)");
        assert_eq!(fork_title(None), "exec session (fork)");
        assert!(fork_title(Some(&long)).chars().count() <= 80);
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
    fn tool_items_follow_codex_shapes() {
        let arguments = json!({"program": "cargo", "args": ["test", "--workspace"]});
        let started = tool_item("call_1", "shell_exec", &arguments, None);
        let json = serde_json::to_string(&ExecEvent::ItemStarted { item: started }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.started","item":{"id":"call_1","type":"command_execution","command":"cargo test --workspace","aggregated_output":"","exit_code":null,"status":"in_progress"}}"#
        );

        let completion = ToolCompletion {
            is_error: false,
            status: ToolCallStatus::Completed,
            output: "`cargo` exited with code 0".into(),
            structured: Some(
                json!({"program": "cargo", "exit_code": 0, "stdout": "ok\n", "stderr": ""}),
            ),
        };
        let completed = tool_item("call_1", "shell_exec", &arguments, Some(&completion));
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item: completed }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_1","type":"command_execution","command":"cargo test --workspace","aggregated_output":"ok\n","exit_code":0,"status":"completed"}}"#
        );

        let failed = ToolCompletion {
            is_error: true,
            status: ToolCallStatus::Failed,
            output: "no such file".into(),
            structured: None,
        };
        let item = tool_item("call_2", "fs_read", &json!({"path": "x"}), Some(&failed));
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_2","type":"mcp_tool_call","server":"phoenix","tool":"fs_read","arguments":{"path":"x"},"result":null,"error":{"message":"no such file"},"status":"failed"}}"#
        );

        let written = ToolCompletion {
            is_error: false,
            status: ToolCallStatus::Completed,
            output: "created sub/a.txt".into(),
            structured: Some(json!({"path": "sub/a.txt", "created": true})),
        };
        let item = tool_item(
            "call_3",
            "fs_write",
            &json!({"path": "sub/a.txt", "content": "x"}),
            Some(&written),
        );
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_3","type":"file_change","changes":[{"path":"sub/a.txt","kind":"add"}],"status":"completed"}}"#
        );

        // A directory creation and a copy are workspace changes too, so they are published
        // as file-change items rather than generic tool calls.
        let made = ToolCompletion {
            is_error: false,
            status: ToolCallStatus::Completed,
            output: "created directory sub".into(),
            structured: Some(json!({"path": "sub", "created": true})),
        };
        let item = tool_item("call_5", "fs_mkdir", &json!({"path": "sub"}), Some(&made));
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_5","type":"file_change","changes":[{"path":"sub","kind":"add"}],"status":"completed"}}"#
        );

        let copied = ToolCompletion {
            is_error: false,
            status: ToolCallStatus::Completed,
            output: "copied a to b".into(),
            structured: Some(json!({
                "source": "a",
                "destination": "b",
                "files": 1,
                "directories": 0,
                "bytes": 3
            })),
        };
        let item = tool_item(
            "call_6",
            "fs_copy",
            &json!({"source": "a", "destination": "b"}),
            Some(&copied),
        );
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_6","type":"file_change","changes":[{"path":"b","kind":"add"}],"status":"completed"}}"#
        );

        // apply_patch publishes the parsed patch as its file-change list at start, matching
        // Codex; moves map onto the source path, so the `move_to` addition stays internal.
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: sub/new.txt\n",
            "+hi\n",
            "*** Update File: moved-from.txt\n",
            "*** Move to: moved-to.txt\n",
            "@@\n",
            "-old\n",
            "+new\n",
            "*** Delete File: gone.txt\n",
            "*** End Patch"
        );
        let arguments = json!({ "patch": patch });
        let started = tool_item("call_4", "apply_patch", &arguments, None);
        let json = serde_json::to_string(&ExecEvent::ItemStarted { item: started }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.started","item":{"id":"call_4","type":"file_change","changes":[{"path":"sub/new.txt","kind":"add"},{"path":"moved-from.txt","kind":"update"},{"path":"gone.txt","kind":"delete"}],"status":"in_progress"}}"#
        );

        let patched = ToolCompletion {
            is_error: false,
            status: ToolCallStatus::Completed,
            output: "Success. Updated the following files:\nA sub/new.txt\nM moved-from.txt\nD gone.txt\n"
                .into(),
            structured: Some(json!({
                "changes": [
                    {"path": "sub/new.txt", "kind": "add"},
                    {"path": "moved-from.txt", "kind": "update", "move_to": "moved-to.txt"},
                    {"path": "gone.txt", "kind": "delete"}
                ],
                "added": ["sub/new.txt"],
                "modified": ["moved-from.txt"],
                "deleted": ["gone.txt"],
                "exact": true,
                "partial": false
            })),
        };
        let item = tool_item("call_4", "apply_patch", &arguments, Some(&patched));
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_4","type":"file_change","changes":[{"path":"sub/new.txt","kind":"add"},{"path":"moved-from.txt","kind":"update"},{"path":"gone.txt","kind":"delete"}],"status":"completed"}}"#
        );

        // A failing apply with no committed delta keeps the planned list and fails the item.
        let failed_patch =
            "*** Begin Patch\n*** Update File: note.txt\n@@\n-missing\n+never\n*** End Patch";
        let patch_failed = ToolCompletion {
            is_error: true,
            status: ToolCallStatus::Failed,
            output: "Failed to find expected lines in note.txt:\nmissing".into(),
            structured: None,
        };
        let item = tool_item(
            "call_5",
            "apply_patch",
            &json!({ "patch": failed_patch }),
            Some(&patch_failed),
        );
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_5","type":"file_change","changes":[{"path":"note.txt","kind":"update"}],"status":"failed"}}"#
        );

        // A partially applied patch reports only the changes that landed.
        let partial = ToolCompletion {
            is_error: true,
            status: ToolCallStatus::Failed,
            output: "Failed to find expected lines in note.txt:\nmissing\n\nPartially applied changes:\nA sub/new.txt\n".into(),
            structured: Some(json!({
                "changes": [{"path": "sub/new.txt", "kind": "add"}],
                "added": ["sub/new.txt"],
                "modified": [],
                "deleted": [],
                "exact": true,
                "partial": true
            })),
        };
        let item = tool_item("call_6", "apply_patch", &arguments, Some(&partial));
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_6","type":"file_change","changes":[{"path":"sub/new.txt","kind":"add"}],"status":"failed"}}"#
        );

        // An unparseable patch has no planned changes to publish.
        let started = tool_item(
            "call_7",
            "apply_patch",
            &json!({"patch": "not a patch"}),
            None,
        );
        let json = serde_json::to_string(&ExecEvent::ItemStarted { item: started }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.started","item":{"id":"call_7","type":"file_change","changes":[],"status":"in_progress"}}"#
        );

        // A command rejected before running reports Codex's `declined` status.
        let command_args = json!({"program": "cargo", "args": ["test", "--workspace"]});
        let denied = ToolCompletion {
            is_error: true,
            status: ToolCallStatus::Declined,
            output: "tool call was denied by the operator".into(),
            structured: None,
        };
        let item = tool_item("call_8", "exec_command", &command_args, Some(&denied));
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_8","type":"command_execution","command":"cargo test --workspace","aggregated_output":"tool call was denied by the operator","exit_code":null,"status":"declined"}}"#
        );

        // Codex's item schema has no aborted state: an interrupted call reports failed with the
        // Codex abort output.
        let aborted = ToolCompletion {
            is_error: true,
            status: ToolCallStatus::Aborted,
            output: "Wall time: 1.2 seconds\naborted by user".into(),
            structured: None,
        };
        let item = tool_item("call_9", "exec_command", &command_args, Some(&aborted));
        let json = serde_json::to_string(&ExecEvent::ItemCompleted { item }).unwrap();
        assert_eq!(
            json,
            r#"{"type":"item.completed","item":{"id":"call_9","type":"command_execution","command":"cargo test --workspace","aggregated_output":"Wall time: 1.2 seconds\naborted by user","exit_code":null,"status":"failed"}}"#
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
            command: None,
            prompt: Some("hi".into()),
            json: false,
            color: ColorChoice::Never,
            output_last_message: None,
            ephemeral: false,
            skip_git_repo_check: false,
            model: None,
            reasoning_effort: None,
            ide_context: None,
            cd: None,
            add_dirs: Vec::new(),
            profile: None,
            oss: false,
            local_provider: None,
            ignore_user_config: false,
            strict_config: false,
            ignore_rules: false,
            sandbox,
            bypass_approvals_and_sandbox: bypass,
            approve_for_me: false,
            permission_mode: None,
            session_name: None,
            images: Vec::new(),
            config_overrides: Vec::new(),
            worktree: None,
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
    fn security_overrides_are_listed_for_audit() {
        assert!(security_overrides(&exec_args(None, false)).is_empty());
        assert_eq!(
            security_overrides(&exec_args(None, true)),
            vec!["dangerously-bypass-approvals-and-sandbox"]
        );
        assert_eq!(
            security_overrides(&exec_args(Some(SandboxMode::DangerFullAccess), true)),
            vec![
                "sandbox=danger-full-access",
                "dangerously-bypass-approvals-and-sandbox"
            ]
        );
        assert!(
            security_overrides(&exec_args(Some(SandboxMode::WorkspaceWrite), false)).is_empty()
        );
    }

    #[test]
    fn resume_positionals_follow_codex_reinterpretation() {
        let resume = |session_id: Option<&str>, last: bool, prompt: Option<&str>| ResumeArgs {
            session_id: session_id.map(str::to_string),
            last,
            all: false,
            prompt: prompt.map(str::to_string),
        };

        // `resume --last "fix this"` treats the positional as the prompt.
        let (session, prompt) = split_resume_positionals(&resume(Some("fix this"), true, None));
        assert_eq!(session, None);
        assert_eq!(prompt.as_deref(), Some("fix this"));

        // `resume --last` alone has neither.
        let (session, prompt) = split_resume_positionals(&resume(None, true, None));
        assert_eq!(session, None);
        assert_eq!(prompt, None);

        // Explicit session id plus prompt is untouched.
        let (session, prompt) = split_resume_positionals(&resume(Some("thr_1"), false, Some("go")));
        assert_eq!(session.as_deref(), Some("thr_1"));
        assert_eq!(prompt.as_deref(), Some("go"));

        // `resume --last thr_1` keeps the id when a second positional follows.
        let (session, prompt) = split_resume_positionals(&resume(Some("thr_1"), true, Some("go")));
        assert_eq!(session.as_deref(), Some("thr_1"));
        assert_eq!(prompt.as_deref(), Some("go"));
    }

    #[test]
    fn review_targets_follow_the_cli_modes() {
        let review = |uncommitted: bool,
                      base: Option<&str>,
                      commit: Option<&str>,
                      title: Option<&str>,
                      prompt: Option<&str>| ReviewArgs {
            uncommitted,
            base: base.map(str::to_string),
            commit: commit.map(str::to_string),
            commit_title: title.map(str::to_string),
            prompt: prompt.map(str::to_string),
        };

        assert!(matches!(
            review_target(&review(true, None, None, None, None)).unwrap(),
            ReviewTarget::Uncommitted
        ));
        let target = review_target(&review(false, Some("main"), None, None, None)).unwrap();
        assert_eq!(
            target,
            ReviewTarget::Base {
                branch: "main".into()
            }
        );
        let target =
            review_target(&review(false, None, Some("abc123"), Some("Fix"), None)).unwrap();
        assert_eq!(
            target,
            ReviewTarget::Commit {
                sha: "abc123".into(),
                title: Some("Fix".into())
            }
        );
        let target = review_target(&review(false, None, None, None, Some("look here"))).unwrap();
        assert_eq!(
            target,
            ReviewTarget::Custom {
                instructions: "look here".into()
            }
        );

        // No mode at all: Codex's guidance message.
        let error = review_target(&review(false, None, None, None, None)).unwrap_err();
        assert!(
            error.to_string().contains("Specify --uncommitted"),
            "{error}"
        );
    }

    #[test]
    fn unsupported_flags_fail_loudly() {
        // `--image` and `-c/--config` are implemented now, so nothing is rejected outright.
        let mut args = exec_args(None, false);
        args.images.push(PathBuf::from("shot.png"));
        assert!(reject_unsupported(&args).is_ok());
        let mut args = exec_args(None, false);
        args.config_overrides.push("model=x".into());
        assert!(reject_unsupported(&args).is_ok());
        // --output-schema is implemented and must no longer be rejected.
        assert!(reject_unsupported(&exec_args(None, false)).is_ok());
    }

    #[test]
    fn image_attachments_are_loaded_and_validated() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("shot.png");
        std::fs::write(&image, [0x89, b'P', b'N', b'G']).unwrap();
        let parts = load_images(&[image.clone()]).unwrap();
        assert_eq!(parts.len(), 1);
        match &parts[0] {
            phoenix_core::ContentPart::Image {
                media_type,
                data_base64,
                ..
            } => {
                assert_eq!(media_type, "image/png");
                assert!(data_base64.is_some());
            }
            other => panic!("expected an image part, got {other:?}"),
        }

        // A non-image file is rejected instead of being dropped.
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "hello").unwrap();
        assert!(load_images(&[text]).is_err());
        // A missing file is an error too.
        assert!(load_images(&[dir.path().join("missing.png")]).is_err());
    }

    #[test]
    fn output_schema_validation_and_prompt_annotation() {
        let schema = json!({
            "type": "object",
            "properties": {"summary": {"type": "string"}},
            "required": ["summary"],
            "additionalProperties": false,
        });
        assert!(validate_final_json(r#"{"summary":"ok"}"#, &schema).is_ok());
        let error = validate_final_json(r#"{"other":1}"#, &schema).unwrap_err();
        assert!(error.contains("required property `summary`"), "{error}");
        let error = validate_final_json("plain prose", &schema).unwrap_err();
        assert!(error.contains("not valid JSON"), "{error}");

        let prompt = prompt_with_output_schema("summarize the file".into(), &schema);
        assert!(prompt.starts_with("summarize the file\n\n<output_schema>\n"));
        assert!(prompt.contains("\"summary\""));
        assert!(prompt.contains("Respond with JSON only."));
    }

    fn message_row(thread: ThreadId, role: &str, text: &str) -> MessageRow {
        MessageRow {
            id: MessageId::new().to_string(),
            thread_id: thread.to_string(),
            role: role.into(),
            parts: serde_json::to_string(&vec![ContentPart::Text { text: text.into() }]).unwrap(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            run_id: None,
        }
    }

    #[tokio::test]
    async fn forked_threads_copy_messages_without_mutating_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let source = ThreadId::new();
        store
            .create_thread(source, Some("original"), None)
            .await
            .unwrap();
        store
            .insert_message(&message_row(source, "user", "hello"))
            .await
            .unwrap();
        store
            .insert_message(&message_row(source, "assistant", "hi"))
            .await
            .unwrap();

        let target = ThreadId::new();
        store
            .create_thread(target, Some("original (fork)"), None)
            .await
            .unwrap();
        let copied = copy_thread_messages(&store, source, target).await.unwrap();
        assert_eq!(copied, 2);

        let original = store.list_messages(source, 10).await.unwrap();
        let fork = store.list_messages(target, 10).await.unwrap();
        assert_eq!(original.len(), 2);
        assert_eq!(fork.len(), 2);
        assert!(fork
            .iter()
            .all(|message| original.iter().all(|original| original.id != message.id)));
        assert_eq!(message_text(&fork[0]), "hello");
        assert_eq!(message_text(&fork[1]), "hi");
        assert!(fork.iter().all(|message| message.run_id.is_none()));
    }

    #[tokio::test]
    async fn resolve_thread_supports_ids_titles_and_last() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let alpha = ThreadId::new();
        store
            .create_thread(alpha, Some("alpha work"), Some("C:\\workspace\\a"))
            .await
            .unwrap();
        // datetime('now') has second precision; separate the threads so --last is deterministic.
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        let beta = ThreadId::new();
        store
            .create_thread(beta, Some("beta work"), Some("C:\\workspace\\b"))
            .await
            .unwrap();

        // Prefixed id and bare uuid both resolve.
        let by_id = resolve_thread(&store, Some(&alpha.to_string()), false, true)
            .await
            .unwrap();
        assert_eq!(by_id.id, alpha.to_string());
        let by_uuid = resolve_thread(&store, Some(&alpha.as_uuid().to_string()), false, true)
            .await
            .unwrap();
        assert_eq!(by_uuid.id, alpha.to_string());

        // Title lookup.
        let by_title = resolve_thread(&store, Some("beta work"), false, true)
            .await
            .unwrap();
        assert_eq!(by_title.id, beta.to_string());

        // --last with --all picks the newest session.
        let last = resolve_thread(&store, None, true, true).await.unwrap();
        assert_eq!(last.id, beta.to_string());

        // Without --all, sessions are filtered to this workspace, which matches neither.
        assert!(resolve_thread(&store, None, true, false).await.is_err());

        // Unknown references fail with a clear error.
        assert!(resolve_thread(&store, Some("missing"), false, true)
            .await
            .is_err());
        assert!(resolve_thread(&store, None, false, false).await.is_err());
    }
}
