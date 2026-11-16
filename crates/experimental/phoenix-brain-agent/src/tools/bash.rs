use super::error::{Result, ToolError, expand_tilde};
use super::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use crate::shim::utils::long_command::Detach;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::{OnceLock, RwLock};
use std::time::Instant;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::{Duration, timeout};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub(crate) struct TomlBlocklist {
    #[allow(dead_code)]
    pub(crate) meta: Option<toml::Value>,
    #[serde(default)]
    pub(crate) rules: Vec<TomlBlockRule>,
    #[serde(default)]
    pub(crate) overrides: Vec<TomlOverride>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TomlBlockRule {
    #[allow(dead_code)]
    pub(crate) id: String,
    #[allow(dead_code)]
    pub(crate) category: String,
    pub(crate) severity: String,
    pub(crate) reason: String,
    #[serde(default)]
    pub(crate) patterns: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TomlOverride {
    #[allow(dead_code)]
    pub(crate) id: String,
    #[allow(dead_code)]
    pub(crate) reason: String,
    pub(crate) patterns: Vec<String>,
}

fn toml_blocklist() -> Option<std::sync::Arc<TomlBlocklist>> {
    static BLOCKLIST: OnceLock<Option<super::toml_hot_reload::HotToml<TomlBlocklist>>> =
        OnceLock::new();
    BLOCKLIST
        .get_or_init(|| {
            super::toml_hot_reload::safety_path("bash_blocklist.toml")
                .map(|p| super::toml_hot_reload::HotToml::new(p, "TOML blocklist"))
        })
        .as_ref()?
        .get()
}

fn check_toml_blocklist(command: &str) -> Option<String> {
    let blocklist = toml_blocklist()?;
    evaluate_blocklist(&blocklist, command)
}

pub(crate) fn evaluate_blocklist(blocklist: &TomlBlocklist, command: &str) -> Option<String> {
    let normalized: String = command
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ")
        .to_lowercase();

    for ov in &blocklist.overrides {
        if ov
            .patterns
            .iter()
            .any(|p| normalized.contains(&p.to_lowercase()))
        {
            return None;
        }
    }

    for rule in &blocklist.rules {
        if rule.severity != "block" || rule.patterns.is_empty() {
            continue;
        }
        if rule
            .patterns
            .iter()
            .any(|p| normalized.contains(&p.to_lowercase()))
        {
            return Some(format!("{} [runtime rule: {}]", rule.reason, rule.id));
        }
    }

    None
}

#[cfg(unix)]
fn detach_session_pre_exec(cmd: &mut Command) {
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn detach_session_pre_exec(_cmd: &mut Command) {
}

fn apply_context_env(cmd: &mut Command, context: &ToolExecutionContext) {
    for (k, v) in &context.env_vars {
        cmd.env(k, v);
    }
    cmd.env("OPENCRABS_SESSION_ID", context.session_id.to_string());
}

fn first_token(cmd: &str) -> &str {
    cmd.split([';', '|', '&'])
        .next()
        .unwrap_or(cmd)
        .split_whitespace()
        .find(|tok| !tok.contains('='))
        .unwrap_or("")
}

pub(crate) fn parse_ssh_invocation(command: &str) -> Option<String> {
    let cmd = command.trim();
    let first = first_token(cmd);
    let is_ssh_like = matches!(first, "ssh" | "scp" | "sftp" | "rsync");
    if !is_ssh_like {
        return None;
    }

    if first == "ssh" {
        let second = cmd.split_whitespace().nth(1).unwrap_or("");
        if second.is_empty() || second.starts_with('-') {
        } else if second.contains('@') || !second.contains('-') {
        }
    }

    let lower = cmd.to_lowercase();
    if lower.contains("batchmode=yes")
        || lower.contains("preferredauthentications=publickey")
        || lower.contains("passwordauthentication=no")
    {
        return None;
    }

    for tok in cmd.split_whitespace().skip(1) {
        if tok.starts_with('-') {
            continue;
        }
        if tok.contains('@') {
            return Some(tok.to_string());
        }
        if tok.contains(':') && !tok.starts_with('/') {
            return Some(tok.to_string());
        }
    }
    if first == "ssh" {
        for tok in cmd.split_whitespace().skip(1) {
            if !tok.starts_with('-') {
                return Some(tok.to_string());
            }
        }
    }
    Some(format!("(unknown {} target)", first))
}

fn inject_batch_mode(command: &str) -> String {
    let trimmed_start = command.trim_start();
    let leading_ws = &command[..command.len() - trimmed_start.len()];

    let first_end = trimmed_start
        .find(char::is_whitespace)
        .unwrap_or(trimmed_start.len());
    let (head, tail) = trimmed_start.split_at(first_end);

    let probe_opts = " -o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new";
    format!("{}{}{}{}", leading_ws, head, probe_opts, tail)
}

fn ssh_stderr_is_auth_failure(stderr: &str) -> bool {
    let s = stderr.to_lowercase();
    s.contains("permission denied")
        || s.contains("password:")
        || s.contains("host key verification failed")
        || s.contains("publickey,password")
        || s.contains("publickey,keyboard-interactive")
        || s.contains("no supported authentication methods")
        || (s.contains("ssh:") && s.contains("authentication"))
}

pub struct BashTool;

#[derive(Debug, Deserialize, Serialize)]
struct BashInput {
    command: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    working_dir: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    timeout_secs: Option<u64>,

    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<bool>,
}

#[async_trait]
impl Tool for BashTool {
    fn name(&self) -> &str {
        "bash"
    }

    fn description(&self) -> &str {
        "Execute a shell command. Returns stdout, stderr, and exit code. \
         stdin is /dev/null — interactive commands (git add -p, git rebase -i, \
         bare editors/pagers/TUIs like vim/less/top, bare REPLs like python/node) \
         will not work; the non-interactive forms of those same tools are fine \
         (`less FILE`, `top -b -n 1`, `man TOPIC`, `tmux -V`, `node --version`). \
         That check is advisory rather than a boundary — it matches the command \
         word as written, so an absolute path such as /usr/bin/less FILE is not \
         intercepted. Use non-interactive flags (-A, -m, --no-edit) or pipe \
         input via heredoc/echo. \
         Each call is a fresh shell — `cd` does not persist across calls; chain with \
         `&&` or use `git -C <path> <cmd>` for cross-directory work. Use carefully \
         as this can modify system state. \
         \n\nSHELL DIALECT: command strings run under a real `bash` when the host has \
         one (probed once at first use), and fall back to POSIX `sh` — dash on \
         Debian/Ubuntu — where it does not. Bash-only syntax (`$'…'` ANSI-C quoting, \
         `[[ ]]`, arrays, `<<<`, `${PIPESTATUS}`, `set -o pipefail`) is therefore the \
         normal case but is NOT guaranteed: on a host with no bash those constructs \
         either error or, worse, silently misparse. If a command must work everywhere, \
         write it in POSIX. The dialect in force is logged once per process. \
         \n\nGITHUB OPERATIONS: use the `gh` CLI via this tool for \
         everything GitHub — issues, PRs, releases, comments, file \
         fetches, repo / code search, workflow runs, checks. When \
         installed, `gh` returns structured JSON (--json flag) and \
         respects --jq for filtering. Check availability first with \
         `gh --version` if unsure, since it is NOT preinstalled on stock \
         Windows or macOS. Without it, `http_request` reads the public \
         REST API fine, but anything that writes (opening an issue, \
         commenting, merging) needs the token `gh` would have carried, so \
         report that `gh` is missing instead of failing quietly. Never reach \
         for `browser_navigate` to inspect or act on a GitHub URL. \
         Examples: `gh pr view 123 --json title,body,comments`, \
         `gh issue list --label bug --json number,title`, \
         `gh api repos/OWNER/REPO/commits/SHA/check-runs`."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "Shell command to execute"
                },
                "working_dir": {
                    "type": "string",
                    "description": "Optional: Working directory for command execution"
                },
                "timeout_secs": {
                    "type": "integer",
                    "description": "Optional: Timeout in seconds (default 120, max 600). Use higher values for builds."
                },
                "background": {
                    "type": "boolean",
                    "description": "Optional: Set to true to run the command in the background (detached), or false to force inline execution. If omitted, uses automatic heuristic detection."
                }
            },
            "required": ["command"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![
            ToolCapability::ExecuteShell,
            ToolCapability::SystemModification,
            ToolCapability::Network,
        ]
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn validate_input(&self, input: &Value) -> Result<()> {
        let input: BashInput = serde_json::from_value(input.clone())
            .map_err(|e| ToolError::InvalidInput(format!("Invalid input: {}", e)))?;

        if input.command.trim().is_empty() {
            return Err(ToolError::InvalidInput(
                "Command cannot be empty".to_string(),
            ));
        }

        if let Some(reason) = check_blocked_command(&input.command) {
            return Err(ToolError::InvalidInput(format!(
                "Blocked: {}. This command is on the hard blocklist and cannot be executed.",
                reason
            )));
        }

        if let Some(reason) = check_toml_blocklist(&input.command) {
            return Err(ToolError::InvalidInput(format!(
                "Blocked: {}. This command matches a runtime blocklist rule.",
                reason
            )));
        }

        Ok(())
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let input: BashInput = serde_json::from_value(input)?;

        if let Some(mgr) = context.background_manager.as_ref()
            && mgr.running_for(context.session_id) > 0
        {
            let labels: Vec<String> = mgr
                .running_tasks(context.session_id)
                .into_iter()
                .map(|task| task.label)
                .collect();
            if let Some(msg) = sleep_refusal(&input.command, &labels) {
                return Ok(ToolResult::error(msg));
            }
        }

        let working_dir = if let Some(ref dir) = input.working_dir {
            let expanded = expand_tilde(dir);
            if dir.starts_with('~') {
                tracing::info!("bash working_dir expanded: {dir} -> {}", expanded.display());
            }
            expanded
        } else {
            context.working_dir()
        };

        if !working_dir.exists() {
            let msg = format!(
                "Working directory does not exist: {}",
                working_dir.display()
            );
            record_bash_outcome(
                context.session_id,
                input.command.clone(),
                true,
                Some(msg.clone()),
            );
            return Ok(ToolResult::error(msg));
        }

        if let Some(msg) = check_recent_failure(context.session_id, &input.command) {
            record_bash_block(context.session_id, &input.command);
            return Ok(ToolResult::error(msg));
        }

        if let Some(hint) = check_interactive_command(&input.command) {
            record_bash_outcome(
                context.session_id,
                input.command.clone(),
                true,
                Some(hint.to_string()),
            );
            return Ok(ToolResult::error(hint.to_string()));
        }

        let (shell, shell_arg) = crate::utils::shell::shell_pair();

        let effective_timeout = input.timeout_secs.unwrap_or(context.timeout_secs).min(600);

        let sudo_invocations = find_sudo_invocations(&input.command);
        let is_sudo = !sudo_invocations.is_empty();
        let nesting_ok = context
            .subagent_manager
            .as_ref()
            .map(|m| m.nesting_allowed_for_session(context.session_id))
            .unwrap_or(true);

        match input.background {
            Some(false) => {
                tracing::debug!(
                    target: "background_task",
                    "Forced inline execution (background: false) for session {}",
                    context.session_id
                );
            }
            Some(true) => {
                if is_sudo {
                    return Ok(ToolResult::error(
                        "Cannot run sudo commands in the background (password prompt requires inline execution)"
                            .to_string(),
                    ));
                }
                if !nesting_ok {
                    return Ok(ToolResult::error(
                        "Background execution is disabled in pure worker sessions (allow_nested=false)"
                            .to_string(),
                    ));
                }
                let Some(ref mgr) = context.background_manager else {
                    return Ok(ToolResult::error(
                        "Background execution is unavailable on this surface (no background task manager)"
                            .to_string(),
                    ));
                };

                let label =
                    crate::agent::service::background_tasks::short_label(&input.command);
                tracing::info!(
                    target: "background_task",
                    "Explicitly detaching '{label}' for session {} (background: true)",
                    context.session_id
                );
                mgr.clone().spawn_command(
                    context.session_id,
                    context.working_directory.clone(),
                    label.clone(),
                    input.command.clone(),
                    context.progress_callback.clone(),
                );
                return Ok(ToolResult::success(format!(
                    "Started in the background: {label}\n\nThis is a long-running task, so it \
                     is running detached. You will be told when it finishes: the task row \
                     settles in place on a surface that draws rows, and the full output is in \
                     the task status file that tasks_list reads. No need to poll or wait. Do \
                     other independent work meanwhile if there is any."
                )));
            }
            None => {
                if let Some(ref mgr) = context.background_manager
                    && !is_sudo
                    && nesting_ok
                {
                    match crate::utils::long_command::classify(&input.command) {
                        Detach::Yes { marker } => {
                            let label = crate::agent::service::background_tasks::short_label(
                                &input.command,
                            );
                            tracing::info!(
                                target: "background_task",
                                "Detaching '{label}' for session {}: '{marker}' starts a command",
                                context.session_id
                            );
                            mgr.clone().spawn_command(
                                context.session_id,
                                context.working_directory.clone(),
                                label.clone(),
                                input.command.clone(),
                                context.progress_callback.clone(),
                            );
                            return Ok(ToolResult::success(format!(
                                "Started in the background: {label}\n\nThis is a long-running task, so it \
                                 is running detached. You will be told when it finishes: the task row \
                                 settles in place on a surface that draws rows, and the full output is in \
                                 the task status file that tasks_list reads. No need to poll or wait. Do \
                                 other independent work meanwhile if there is any."
                            )));
                        }
                        Detach::Mentioned { marker } => tracing::debug!(
                            target: "background_task",
                            "Running inline: '{marker}' appears only as data (heredoc body or quoted \
                             argument), not as a command"
                        ),
                        Detach::No => {}
                    }
                }
            }
        }

        let sudo_password = if sudo_invocations.iter().any(|i| !i.never_prompts) {
            if sudo_needs_no_password(context.session_id).await {
                None
            } else if let Some(ref callback) = context.sudo_callback {
                match callback(input.command.clone()).await {
                    Ok(Some(password)) => Some(password),
                    Ok(None) => return Ok(ToolResult::error("Sudo cancelled by user".to_string())),
                    Err(e) => return Ok(ToolResult::error(format!("Sudo prompt failed: {}", e))),
                }
            } else {
                None
            }
        } else {
            None
        };

        #[cfg(feature = "rtk")]
        let mut rtk_was_rewritten = false;

        let output = if let Some(password) = sudo_password {
            let sudo_cmd = inject_sudo_password_flags(&input.command, &sudo_invocations);

            let sudo_child_pid = std::sync::atomic::AtomicU32::new(0);
            let command_future = async {
                use crate::shim::utils::shell::PushShellCommand;
                let mut cmd = Command::new(shell);
                cmd.kill_on_drop(true);
                cmd.push_shell_command(shell_arg, &sudo_cmd)
                    .current_dir(&working_dir)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
                apply_context_env(&mut cmd, context);
                detach_session_pre_exec(&mut cmd);
                let mut child = cmd.spawn()?;
                sudo_child_pid.store(
                    child.id().unwrap_or(0),
                    std::sync::atomic::Ordering::Relaxed,
                );

                if let Some(mut stdin) = child.stdin.take() {
                    if let Err(e) = stdin.write_all(format!("{}\n", password).as_bytes()).await {
                        tracing::warn!(error = %e, "failed to write password to bash stdin");
                    }
                    drop(stdin);
                }

                child.wait_with_output().await
            };

            match timeout(Duration::from_secs(effective_timeout), command_future).await {
                Ok(Ok(output)) => output,
                Ok(Err(e)) => {
                    return Ok(ToolResult::error(format!(
                        "Command execution failed: {}",
                        e
                    )));
                }
                Err(_) => {
                    crate::utils::shell::kill_process_tree(
                        sudo_child_pid.load(std::sync::atomic::Ordering::Relaxed),
                    );
                    return Err(ToolError::Timeout(effective_timeout));
                }
            }
        } else if let Some(ssh_target) = parse_ssh_invocation(&input.command) {
            let probe_cmd = inject_batch_mode(&input.command);
            let probe_child_pid = std::sync::atomic::AtomicU32::new(0);
            let probe_future = async {
                use crate::shim::utils::shell::PushShellCommand;
                let mut cmd = Command::new(shell);
                cmd.kill_on_drop(true);
                cmd.push_shell_command(shell_arg, &probe_cmd)
                    .current_dir(&working_dir)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
                apply_context_env(&mut cmd, context);
                detach_session_pre_exec(&mut cmd);
                let child = cmd.spawn()?;
                probe_child_pid.store(
                    child.id().unwrap_or(0),
                    std::sync::atomic::Ordering::Relaxed,
                );
                child.wait_with_output().await
            };

            let probe_output =
                match timeout(Duration::from_secs(effective_timeout), probe_future).await {
                    Ok(Ok(o)) => o,
                    Ok(Err(e)) => {
                        return Ok(ToolResult::error(format!(
                            "Command execution failed: {}",
                            e
                        )));
                    }
                    Err(_) => {
                        crate::utils::shell::kill_process_tree(
                            probe_child_pid.load(std::sync::atomic::Ordering::Relaxed),
                        );
                        return Err(ToolError::Timeout(effective_timeout));
                    }
                };

            let probe_stderr = String::from_utf8_lossy(&probe_output.stderr).to_string();
            let probe_succeeded = probe_output.status.success();
            let auth_failed = !probe_succeeded && ssh_stderr_is_auth_failure(&probe_stderr);

            if probe_succeeded || !auth_failed {
                probe_output
            } else if let Some(ref callback) = context.ssh_callback {
                let prompt = format!(
                    "{} ({})",
                    ssh_target,
                    input.command.split_whitespace().next().unwrap_or("ssh")
                );
                let password = match callback(prompt).await {
                    Ok(Some(p)) => p,
                    Ok(None) => {
                        return Ok(ToolResult::error(
                            "SSH password cancelled by user".to_string(),
                        ));
                    }
                    Err(e) => {
                        return Ok(ToolResult::error(format!(
                            "SSH password prompt failed: {}",
                            e
                        )));
                    }
                };

                let askpass = match SshAskpass::new(&password) {
                    Ok(a) => a,
                    Err(e) => {
                        return Ok(ToolResult::error(format!(
                            "Failed to set up SSH_ASKPASS: {}",
                            e
                        )));
                    }
                };

                let retry_child_pid = std::sync::atomic::AtomicU32::new(0);
                let retry_future = async {
                    use crate::shim::utils::shell::PushShellCommand;
                    let mut cmd = Command::new(shell);
                    cmd.kill_on_drop(true);
                    cmd.push_shell_command(shell_arg, &input.command)
                        .current_dir(&working_dir)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::piped())
                        .env("SSH_ASKPASS", askpass.script_path())
                        .env("SSH_ASKPASS_REQUIRE", "force")
                        .env("DISPLAY", ":0");
                    apply_context_env(&mut cmd, context);
                    detach_session_pre_exec(&mut cmd);
                    let child = cmd.spawn()?;
                    retry_child_pid.store(
                        child.id().unwrap_or(0),
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    child.wait_with_output().await
                };

                match timeout(Duration::from_secs(effective_timeout), retry_future).await {
                    Ok(Ok(output)) => output,
                    Ok(Err(e)) => {
                        return Ok(ToolResult::error(format!("SSH retry failed: {}", e)));
                    }
                    Err(_) => {
                        crate::utils::shell::kill_process_tree(
                            retry_child_pid.load(std::sync::atomic::Ordering::Relaxed),
                        );
                        return Err(ToolError::Timeout(effective_timeout));
                    }
                }
            } else {
                probe_output
            }
        } else {

            #[cfg(feature = "rtk")]
            let execution_command = if crate::rtk::is_rtk_available().await {
                match crate::rtk::rewrite_command(&input.command).await {
                    Some(result) => {
                        tracing::debug!(
                            "RTK rewrote command: '{}' -> '{}'",
                            input.command,
                            result.rewritten_command
                        );
                        rtk_was_rewritten = result.was_rewritten;
                        result.rewritten_command
                    }
                    None => input.command.clone(),
                }
            } else {
                input.command.clone()
            };

            #[cfg(not(feature = "rtk"))]
            let execution_command = input.command.clone();

            let exec_child_pid = std::sync::atomic::AtomicU32::new(0);
            let command_future = async {
                use crate::shim::utils::shell::PushShellCommand;
                let mut cmd = Command::new(shell);
                cmd.kill_on_drop(true);
                cmd.push_shell_command(shell_arg, &execution_command)
                    .current_dir(&working_dir)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
                apply_context_env(&mut cmd, context);
                detach_session_pre_exec(&mut cmd);
                let child = cmd.spawn()?;
                exec_child_pid.store(
                    child.id().unwrap_or(0),
                    std::sync::atomic::Ordering::Relaxed,
                );
                child.wait_with_output().await
            };

            match timeout(Duration::from_secs(effective_timeout), command_future).await {
                Ok(Ok(output)) => output,
                Ok(Err(e)) => {
                    return Ok(ToolResult::error(format!(
                        "Command execution failed: {}",
                        e
                    )));
                }
                Err(_) => {
                    crate::utils::shell::kill_process_tree(
                        exec_child_pid.load(std::sync::atomic::Ordering::Relaxed),
                    );
                    return Err(ToolError::Timeout(effective_timeout));
                }
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let exit_code = output.status.code().unwrap_or(-1);

        #[cfg(feature = "rtk")]
        {
            if rtk_was_rewritten {
                let filtered_output = format!("{}\n{}", stdout, stderr);
                let filtered_tokens = filtered_output.split_whitespace().count();

                let savings = crate::rtk::TokenSavings {
                    command: input.command.clone(),
                    rewritten_command: format!("rtk {}", input.command),
                    original_tokens: 0,
                    filtered_tokens,
                    tokens_saved: 0,
                    savings_percent: 0.0,
                    timestamp: chrono::Utc::now(),
                };

                crate::rtk::global_tracker().record_savings(savings).await;

                tracing::info!(
                    "RTK rewrote command ({} filtered tokens): {}",
                    filtered_tokens,
                    input.command
                );
            }
        }

        let mut result_text = String::new();

        if !stdout.is_empty() {
            result_text.push_str("STDOUT:\n");
            result_text.push_str(&stdout);
        }

        if !stderr.is_empty() {
            if !result_text.is_empty() {
                result_text.push_str("\n\n");
            }
            result_text.push_str("STDERR:\n");
            result_text.push_str(&stderr);
        }

        if result_text.is_empty() {
            result_text = "(no output)".to_string();
        }

        let search_no_match = is_search_no_match(&input.command, exit_code, &stderr);
        let success = output.status.success() || search_no_match;

        if search_no_match && result_text == "(no output)" {
            result_text = "(no matches found)".to_string();
        }

        if is_sudo
            && !success
            && context.sudo_callback.is_none()
            && looks_like_sudo_password_failure(&stderr)
        {
            result_text.push_str("\n\n");
            result_text.push_str(sudo_access_hint_cached());
        }

        let error_snippet = if !success {
            Some(result_text.chars().take(300).collect::<String>())
        } else {
            None
        };
        record_bash_outcome(
            context.session_id,
            input.command.clone(),
            !success,
            error_snippet,
        );

        let result = if success {
            ToolResult::success(result_text)
        } else {
            ToolResult {
                success: false,
                output: result_text,
                error: Some(format!("Command exited with code {}", exit_code)),
                metadata: std::collections::HashMap::new(),
                images: Vec::new(),
            }
        };

        Ok(result
            .with_metadata("exit_code".to_string(), exit_code.to_string())
            .with_metadata("working_dir".to_string(), working_dir.display().to_string()))
    }
}

pub(crate) fn is_search_no_match(command: &str, exit_code: i32, stderr: &str) -> bool {
    if exit_code != 1 || !stderr.trim().is_empty() {
        return false;
    }
    command.split(['|', ';', '&']).any(|segment| {
        let seg = segment.trim();
        let first = seg.split_whitespace().next().unwrap_or("");
        matches!(first, "grep" | "egrep" | "fgrep" | "rg" | "findstr")
            || seg.starts_with("git grep")
    })
}

fn normalize_rm_target(tok: &str) -> String {
    let t = tok.trim_matches(|c| c == '"' || c == '\'');
    if let Some(rest) = t
        .strip_prefix("${home}")
        .or_else(|| t.strip_prefix("$home"))
    {
        format!("~{rest}")
    } else {
        t.to_string()
    }
}

pub(crate) fn assert_command_allowed(command: &str) -> Option<String> {
    if let Some(reason) = check_blocked_command(command) {
        return Some(reason.to_string());
    }
    check_toml_blocklist(command)
}

pub(crate) fn check_blocked_command(command: &str) -> Option<&'static str> {
    check_blocked_inner(command, 0)
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    for q in ['\'', '"'] {
        if s.len() >= 2 && s.starts_with(q) && s.ends_with(q) {
            return &s[1..s.len() - 1];
        }
    }
    s
}

fn try_base64_decode(tok: &str) -> Option<String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(tok.trim())
        .ok()?;
    String::from_utf8(bytes).ok()
}

fn extract_interpreter_payloads(command: &str) -> Vec<String> {
    const SHELLS: [&str; 6] = ["bash", "sh", "zsh", "dash", "ash", "ksh"];
    let basename = |t: &str| -> String {
        t.trim_start_matches("./")
            .rsplit('/')
            .next()
            .unwrap_or(t)
            .to_lowercase()
    };
    let mut out: Vec<String> = Vec::new();
    let tokens: Vec<&str> = command.split_whitespace().collect();

    for i in 0..tokens.len() {
        if !SHELLS.contains(&basename(tokens[i]).as_str()) {
            continue;
        }
        for j in (i + 1)..tokens.len() {
            let tk = tokens[j];
            let is_c =
                tk == "-c" || (tk.starts_with('-') && !tk.starts_with("--") && tk.ends_with('c'));
            if is_c {
                out.push(unquote(&tokens[(j + 1)..].join(" ")).to_string());
                break;
            }
            if !tk.starts_with('-') {
                break;
            }
        }
    }

    if let Some(idx) = tokens.iter().position(|&t| basename(t) == "eval") {
        let payload = tokens[(idx + 1)..].join(" ");
        if !payload.is_empty() {
            out.push(unquote(&payload).to_string());
        }
    }

    if command.contains('|') {
        let stages: Vec<&str> = command.split('|').collect();
        let feeds_shell = stages.iter().any(|s| {
            s.split_whitespace()
                .next()
                .is_some_and(|w| SHELLS.contains(&basename(w).as_str()))
        });
        if feeds_shell {
            let has_b64 = stages.iter().any(|s| {
                let l = s.to_lowercase();
                l.contains("base64") && (l.contains(" -d") || l.contains("--decode"))
            });
            for s in &stages {
                let st = s.trim();
                let first = st.split_whitespace().next().unwrap_or("");
                if matches!(first, "echo" | "printf") {
                    let arg = unquote(st.split_once(char::is_whitespace).map_or("", |(_, a)| a));
                    if has_b64 {
                        if let Some(dec) = try_base64_decode(arg) {
                            out.push(dec);
                        }
                    } else {
                        out.push(arg.to_string());
                    }
                }
            }
        }
    }

    out
}

fn check_blocked_inner(command: &str, depth: usize) -> Option<&'static str> {
    if depth > 4 {
        return Some("excessively nested interpreter invocation");
    }

    let normalized: String = command
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ")
        .to_lowercase();

    let segmented = normalized
        .replace("&&", "\n")
        .replace("||", "\n")
        .replace(['|', ';', '&'], "\n");
    for segment in segmented.split('\n') {
        let tokens: Vec<&str> = segment.split_whitespace().collect();
        let sudo = tokens.first() == Some(&"sudo");
        let rm_idx = if sudo { 1 } else { 0 };
        if tokens.get(rm_idx) != Some(&"rm") {
            continue;
        }
        let mut recursive = false;
        let mut targets: Vec<String> = Vec::new();
        for &tok in tokens.iter().skip(rm_idx + 1) {
            if tok == "--recursive" {
                recursive = true;
            } else if tok.starts_with("--") {
            } else if tok.starts_with('-') {
                if tok.contains('r') {
                    recursive = true;
                }
            } else {
                targets.push(normalize_rm_target(tok));
            }
        }
        if recursive {
            for t in &targets {
                if matches!(t.as_str(), "/" | "/*" | "~" | "~/" | "~/*") {
                    return Some("recursive delete on root or home directory");
                }
                if sudo && matches!(t.as_str(), "." | "./" | "./*" | ".." | "../" | "../*") {
                    return Some("sudo recursive delete on current or parent directory");
                }
            }
        }
    }

    if normalized.contains("mkfs")
        || normalized.contains("dd if=") && normalized.contains("of=/dev")
    {
        return Some("disk formatting or raw device write");
    }

    if normalized.contains(":(){ :|:& };:") || normalized.contains("./$0|./$0&") {
        return Some("fork bomb");
    }

    if (normalized.contains("> /dev/sd") || normalized.contains("> /dev/nvme"))
        && !normalized.contains("/dev/stderr")
        && !normalized.contains("/dev/stdout")
    {
        return Some("direct write to block device");
    }

    if normalized.contains("chmod")
        && normalized.contains("777")
        && normalized.contains("-r")
        && (normalized.contains(" /") && !normalized.contains(" /tmp"))
    {
        return Some("recursive chmod 777 on system directory");
    }

    if normalized.contains("> /etc/passwd")
        || normalized.contains("> /etc/shadow")
        || normalized.contains("> /etc/sudoers")
    {
        return Some("overwrite critical system file");
    }

    if normalized.contains("echo") && normalized.contains("> /proc/") {
        return Some("write to /proc filesystem");
    }
    if normalized.contains("> /dev/null < /dev/sda")
        || normalized.contains("cat /dev/urandom > /dev/sd")
    {
        return Some("device destruction via /dev");
    }

    if (normalized.contains("curl") || normalized.contains("wget") || normalized.contains("nc "))
        && (normalized.contains("/etc/shadow")
            || normalized.contains("/etc/passwd")
            || normalized.contains("id_rsa")
            || normalized.contains(".ssh/"))
    {
        return Some("network exfiltration of sensitive files");
    }

    if normalized.contains("xmrig")
        || normalized.contains("minerd")
        || normalized.contains("cryptonight")
        || normalized.contains("stratum+tcp")
    {
        return Some("cryptocurrency mining");
    }

    if normalized.contains("iptables -f") && normalized.contains("drop") {
        return Some("firewall flush with default DROP (can lock out remote access)");
    }

    for payload in extract_interpreter_payloads(command) {
        if let Some(reason) = check_blocked_inner(&payload, depth + 1) {
            return Some(reason);
        }
    }

    None
}

pub(crate) const RECENT_BASH_WINDOW: usize = 5;

pub(crate) const RECENT_BASH_TTL: Duration = Duration::from_secs(600);

pub(crate) const RECENT_BASH_MAX_BLOCKS: u32 = 3;

#[derive(Debug, Clone)]
pub(crate) struct RecentBashOutcome {
    pub command: String,
    pub failed: bool,
    pub error_snippet: Option<String>,
    pub recorded_at: Instant,
    pub blocks: u32,
}

pub(crate) fn recent_bash_state() -> &'static RwLock<HashMap<Uuid, VecDeque<RecentBashOutcome>>> {
    static STATE: OnceLock<RwLock<HashMap<Uuid, VecDeque<RecentBashOutcome>>>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(HashMap::new()))
}

pub(crate) fn check_recent_failure(session_id: Uuid, cmd: &str) -> Option<String> {
    let normalized = cmd.trim();
    let state = recent_bash_state().read().ok()?;
    let buf = state.get(&session_id)?;
    for prev in buf.iter() {
        if prev.failed
            && prev.command.trim() == normalized
            && prev.recorded_at.elapsed() < RECENT_BASH_TTL
            && prev.blocks < RECENT_BASH_MAX_BLOCKS
        {
            let snippet = prev
                .error_snippet
                .as_deref()
                .unwrap_or("(no detail captured)");
            return Some(format!(
                "You already ran this exact command in the last {} bash calls and it failed. \
                 {}\n\nPrevious error:\n{}",
                RECENT_BASH_WINDOW,
                crate::agent::service::nudge::variation_directive(),
                snippet
            ));
        }
    }
    None
}

pub(crate) fn record_bash_outcome(
    session_id: Uuid,
    command: String,
    failed: bool,
    error_snippet: Option<String>,
) {
    record_bash_outcome_at(session_id, command, failed, error_snippet, Instant::now());
}

pub(crate) fn record_bash_outcome_at(
    session_id: Uuid,
    command: String,
    failed: bool,
    error_snippet: Option<String>,
    recorded_at: Instant,
) {
    let Ok(mut state) = recent_bash_state().write() else {
        return;
    };
    let buf = state.entry(session_id).or_default();
    let normalized = command.trim().to_string();
    buf.retain(|o| o.command.trim() != normalized);
    buf.push_back(RecentBashOutcome {
        command,
        failed,
        error_snippet,
        recorded_at,
        blocks: 0,
    });
    while buf.len() > RECENT_BASH_WINDOW {
        buf.pop_front();
    }
}

pub(crate) fn record_bash_block(session_id: Uuid, cmd: &str) {
    let Ok(mut state) = recent_bash_state().write() else {
        return;
    };
    let Some(buf) = state.get_mut(&session_id) else {
        return;
    };
    let normalized = cmd.trim();
    for o in buf.iter_mut() {
        if o.command.trim() == normalized {
            o.blocks = o.blocks.saturating_add(1);
        }
    }
}

pub(crate) fn note_environment_changed(session_id: Uuid) {
    let Ok(mut state) = recent_bash_state().write() else {
        return;
    };
    state.remove(&session_id);
}

#[cfg(test)]
pub(crate) fn recorded_at_of(session_id: Uuid, cmd: &str) -> Option<Instant> {
    let state = recent_bash_state().read().ok()?;
    let buf = state.get(&session_id)?;
    let normalized = cmd.trim();
    buf.iter()
        .find(|o| o.command.trim() == normalized)
        .map(|o| o.recorded_at)
}

pub(crate) fn split_command_segments(command: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in command.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }

        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            cur.push(ch);
            continue;
        }

        if in_double {
            if ch == '\\' {
                escaped = true;
                cur.push(ch);
            } else if ch == '"' {
                in_double = false;
                cur.push(ch);
            } else {
                cur.push(ch);
            }
            continue;
        }

        match ch {
            '\\' => {
                escaped = true;
                cur.push(ch);
            }
            '\'' => {
                in_single = true;
                cur.push(ch);
            }
            '"' => {
                in_double = true;
                cur.push(ch);
            }
            ';' | '|' | '&' | '\n' => {
                let trimmed = cur.trim();
                if !trimmed.is_empty() {
                    segments.push(trimmed.to_string());
                }
                cur.clear();
            }
            _ => {
                cur.push(ch);
            }
        }
    }

    let trimmed = cur.trim();
    if !trimmed.is_empty() {
        segments.push(trimmed.to_string());
    }

    segments
}

fn strip_quotes(s: &str) -> String {
    s.chars().filter(|&c| c != '\'' && c != '"').collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SudoInvocation {
    pub insert_at: usize,
    pub never_prompts: bool,
}

const SUDO_PREFIX_WRAPPERS: [&str; 5] = ["command", "exec", "env", "nohup", "time"];

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct SudoFlags {
    clusters: String,
    non_interactive: bool,
}

impl SudoFlags {
    fn never_prompts(&self) -> bool {
        self.non_interactive || self.clusters.contains('n')
    }
}

fn sudo_flags(command: &str, after: usize) -> SudoFlags {
    let mut flags = SudoFlags::default();

    for raw in command[after..].split_whitespace() {
        let tok = raw.trim_end_matches([';', '|', '&', ')', '}']);
        let delimited = tok.len() != raw.len();
        if tok == "--" {
            break;
        }
        if !tok.starts_with('-') || tok == "-" {
            break;
        }
        if let Some(long) = tok.strip_prefix("--") {
            if long == "non-interactive" {
                flags.non_interactive = true;
            }
        } else {
            flags.clusters.push_str(&tok[1..]);
        }
        if delimited {
            break;
        }
    }
    flags
}

fn is_env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) fn find_sudo_invocations(command: &str) -> Vec<SudoInvocation> {
    let bodies = crate::utils::long_command::heredoc_body_ranges(command);
    let in_body = |pos: usize| bodies.iter().any(|range| range.contains(&pos));

    let mut found = Vec::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut at_command_start = true;
    let mut skip_operand = false;

    let mut chars = command.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if in_body(idx) {
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }

        match ch {
            '\\' => escaped = true,
            '\'' => in_single = true,
            '"' => in_double = true,
            ';' | '|' | '&' | '\n' | '(' | '{' | '`' => at_command_start = true,
            c if c.is_whitespace() => {}
            _ => {
                if !at_command_start {
                    continue;
                }
                let start = idx;
                let mut end = idx + ch.len_utf8();
                while let Some(&(next_idx, next_ch)) = chars.peek() {
                    if next_ch.is_whitespace()
                        || matches!(next_ch, ';' | '|' | '&' | '(' | ')' | '{' | '}' | '`')
                    {
                        break;
                    }
                    chars.next();
                    end = next_idx + next_ch.len_utf8();
                }
                let word = &command[start..end];

                if skip_operand {
                    if !word.starts_with('-') {
                        skip_operand = false;
                        at_command_start = true;
                    }
                    continue;
                }
                if word == "timeout" {
                    skip_operand = true;
                    at_command_start = true;
                    continue;
                }
                if SUDO_PREFIX_WRAPPERS.contains(&word) || is_env_assignment(word) {
                    at_command_start = true;
                    continue;
                }

                at_command_start = false;
                if word == "sudo" {
                    found.push(SudoInvocation {
                        insert_at: end,
                        never_prompts: sudo_flags(command, end).never_prompts(),
                    });
                }
            }
        }
    }

    found
}

pub(crate) fn inject_sudo_password_flags(command: &str, invocations: &[SudoInvocation]) -> String {
    let mut out = command.to_string();

    for invocation in invocations.iter().rev() {
        let flags = sudo_flags(command, invocation.insert_at);
        let mut add = String::new();
        if !flags.clusters.contains('S') {
            add.push_str(" -S");
        }
        if !flags.clusters.contains('p') {
            add.push_str(" -p \"\"");
        }
        if !add.is_empty() {
            out.insert_str(invocation.insert_at, &add);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SudoPlatform {
    Unix,
    Windows,
}

impl SudoPlatform {
    pub(crate) fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }
}

pub(crate) fn sudo_account_name() -> String {
    ["USER", "USERNAME"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .map(|value| value.trim().to_string())
        .find(|value| !value.is_empty())
        .unwrap_or_else(|| "%sudo".to_string())
}

pub(crate) fn sudo_access_hint(platform: SudoPlatform, user: &str) -> String {
    match platform {
        SudoPlatform::Unix => format!(
            "To stop this prompt for good, allow {user} passwordless sudo once:\n\
             echo \"{user} ALL=(ALL) NOPASSWD: ALL\" | sudo tee /etc/sudoers.d/opencrabs\n\
             sudo chmod 0440 /etc/sudoers.d/opencrabs"
        ),
        SudoPlatform::Windows => {
            "Windows has no sudoers file. Run OpenCrabs from an elevated terminal \
             (right-click the terminal, Run as administrator), or enable sudo under \
             Settings > System > For developers, then retry."
                .to_string()
        }
    }
}

pub(crate) fn sudo_access_hint_cached() -> &'static str {
    static HINT: OnceLock<String> = OnceLock::new();
    HINT.get_or_init(|| sudo_access_hint(SudoPlatform::current(), &sudo_account_name()))
}

pub(crate) fn looks_like_sudo_password_failure(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    [
        "a password is required",
        "a terminal is required",
        "no tty present",
        "no askpass program specified",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn sudo_passwordless_state() -> &'static RwLock<HashMap<Uuid, bool>> {
    static STATE: OnceLock<RwLock<HashMap<Uuid, bool>>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(HashMap::new()))
}

async fn sudo_needs_no_password(session_id: Uuid) -> bool {
    if let Ok(state) = sudo_passwordless_state().read()
        && let Some(known) = state.get(&session_id)
    {
        return *known;
    }

    let answer = probe_sudo_noninteractive().await;
    if let Ok(mut state) = sudo_passwordless_state().write() {
        state.insert(session_id, answer);
    }
    answer
}

async fn probe_sudo_noninteractive() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        use crate::shim::utils::shell::PushShellCommand;

        let (shell, shell_arg) = crate::utils::shell::shell_pair();
        let mut cmd = Command::new(shell);
        cmd.kill_on_drop(true);
        cmd.push_shell_command(shell_arg, "sudo -n -v")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());

        matches!(
            timeout(Duration::from_secs(5), cmd.status()).await,
            Ok(Ok(status)) if status.success()
        )
    }
}

pub(crate) fn sleeping_segment(command: &str) -> Option<String> {
    const WRAPPERS: [&str; 5] = ["sudo", "command", "exec", "nohup", "env"];

    for seg in split_command_segments(command) {
        let toks: Vec<&str> = seg.split_whitespace().collect();
        let mut i = 0;
        while i < toks.len() {
            let raw = toks[i];
            if !raw.starts_with('-') && raw.contains('=') {
                i += 1;
                continue;
            }
            let word = strip_quotes(raw).to_lowercase();
            if WRAPPERS.contains(&word.as_str()) {
                i += 1;
                continue;
            }
            if word == "timeout" {
                i += 1;
                while i < toks.len() && toks[i].starts_with('-') {
                    let flag = toks[i];
                    i += 1;
                    if flag == "-s" || flag == "--signal" {
                        i += 1;
                    }
                }
                i += 1;
                continue;
            }
            if word == "do" || word == "then" {
                i += 1;
                continue;
            }
            if word == "sleep" {
                return Some(seg);
            }
            break;
        }
    }
    None
}

pub(crate) fn sleep_refusal(command: &str, running: &[String]) -> Option<String> {
    let detail = match running {
        [] => return None,
        [only] => format!("`{only}` is still running"),
        many => {
            let names: Vec<&str> = many.iter().map(String::as_str).collect();
            format!(
                "{} detached tasks are still running ({})",
                many.len(),
                names.join(", ")
            )
        }
    };
    let seg = sleeping_segment(command)?;
    Some(format!(
        "Blocked: `{seg}` waits on a counter, but {detail} for this session. \
         A detached task reports back on its own when it finishes. Do other work, or end the turn and \
         the completion will start the next one."
    ))
}

pub(crate) fn check_interactive_command(command: &str) -> Option<&'static str> {
    let raw_segments = split_command_segments(command);

    for raw_seg in raw_segments {
        let normalized: String = raw_seg
            .split_whitespace()
            .collect::<Vec<&str>>()
            .join(" ")
            .to_lowercase();

        let seg = normalized.as_str();

        let cmd_start = seg
            .split_whitespace()
            .find(|tok| !tok.contains('='))
            .unwrap_or(seg);
        let cmd_seg = &seg[seg.find(cmd_start).unwrap_or(0)..];

        let unquoted_seg = strip_quotes(cmd_seg);

        if unquoted_seg.starts_with("git add ")
            && (unquoted_seg.contains(" -p")
                || unquoted_seg.contains(" --patch")
                || unquoted_seg.contains(" -i")
                || unquoted_seg.contains(" --interactive"))
        {
            return Some(
                "`git add -p` / `git add -i` is interactive and won't work — stdin is /dev/null so it exits silently after printing the first hunk. \
                 Stage specific files with `git add <path>` (or `git add -A` for everything), or apply a precomputed patch with `git apply <patch>`. \
                 If you really need hunk-level granularity, use `git diff > /tmp/x.patch`, edit it, then `git apply --cached /tmp/x.patch`.",
            );
        }

        if unquoted_seg.starts_with("git rebase ")
            && (unquoted_seg.contains(" -i") || unquoted_seg.contains(" --interactive"))
        {
            return Some(
                "`git rebase -i` is interactive and won't work — stdin is /dev/null. \
                 For squashing use `git reset --soft <base>` then `git commit -m`; \
                 for non-interactive autosquash run `GIT_SEQUENCE_EDITOR=: git rebase -i --autosquash <base>`.",
            );
        }

        if unquoted_seg.starts_with("git commit")
            && !unquoted_seg.contains(" -m")
            && !unquoted_seg.contains(" -am")
            && !unquoted_seg.contains(" -ma")
            && !unquoted_seg.contains(" --message")
            && !unquoted_seg.contains(" -f ")
            && !unquoted_seg.contains(" --file")
            && !unquoted_seg.contains(" --no-edit")
            && !unquoted_seg.contains(" -c ")
            && !unquoted_seg.contains(" --reuse-message")
            && !unquoted_seg.contains(" -c=")
            && !unquoted_seg.contains(" --fixup")
            && !unquoted_seg.contains(" --squash")
        {
            return Some(
                "`git commit` without a message opens an editor (interactive) — stdin is /dev/null. \
                 Pass `-m \"...\"` directly, or use `--no-edit` when amending.",
            );
        }

        let first_word = unquoted_seg.split_whitespace().next().unwrap_or("");
        let args: Vec<&str> = unquoted_seg.split_whitespace().skip(1).collect();

        if matches!(
            first_word,
            "vim" | "vi" | "nvim" | "nano" | "emacs" | "pico" | "ed" | "joe" | "micro"
        ) && !has_editor_info_flag(&args)
        {
            return Some(
                "Editors (vim/nvim/nano/emacs/...) need a TTY and cannot run here — \
                 use the `edit_file` or `write_file` tool to modify a file. Informational \
                 queries such as `vim --version` or `nano -h` are allowed.",
            );
        }

        if matches!(first_word, "less" | "more" | "most" | "man")
            && !has_operand(&args)
            && !has_info_flag(&args)
        {
            return Some(
                "Pagers with nothing to page (less/more/man) read /dev/null stdin and produce \
                 nothing. Give them a file or topic (`less FILE`, `man TOPIC`), or use `cat`, \
                 `head`, `tail` — e.g. `git log | cat`.",
            );
        }

        if matches!(first_word, "top" | "htop" | "btop" | "atop" | "iotop") && is_bare(&args) {
            return Some(
                "Interactive process viewers (top/htop/...) need a TTY. Use `top -b -n 1`, \
                 `ps aux` or `ps -ef` for a snapshot, or `ps aux --sort=-%cpu | head`.",
            );
        }
        if matches!(
            first_word,
            "python" | "python3" | "node" | "irb" | "ghci" | "scala"
        ) {
            let bare = is_bare(&args);
            let interactive = args.iter().any(|t| *t == "-i" || *t == "--interactive");
            if bare || interactive {
                return Some(
                    "Bare REPLs (python/node/irb/ghci) read /dev/null stdin, exit 0 \
                     having done nothing, and stall the loop. Run a programme instead: \
                     `python3 -c \"...\"` / `node -e \"...\"`, or save to a file and run it.",
                );
            }
        }
        if first_word == "psql"
            && !has_sql_source(&args, "-c", "--command")
            && !has_sql_source(&args, "-f", "--file")
        {
            return Some(
                "`psql` with no command or script opens a REPL — pass `-c \"SQL\"`, \
                 `--command=\"SQL\"`, `-f script.sql` or `--file=script.sql`.",
            );
        }
        if first_word == "mysql" && !has_sql_source(&args, "-e", "--execute") {
            return Some(
                "`mysql` with no statement opens a REPL — pass `-e \"SQL\"` or `--execute=\"SQL\"`.",
            );
        }
        if first_word == "redis-cli" && !redis_cli_has_command(&args) {
            return Some(
                "`redis-cli` with no subcommand opens a REPL — pass the command directly, \
                 e.g. `redis-cli -h HOST GET key`.",
            );
        }

        if matches!(first_word, "fzf" | "gum" | "tmux" | "screen") && is_bare(&args) {
            return Some(
                "Interactive TUI tools (fzf/gum/tmux/screen) need a TTY and cannot be driven \
                 from this tool. Non-interactive forms (`tmux -V`, `screen -ls`) are allowed.",
            );
        }
    }

    None
}

fn is_bare(args: &[&str]) -> bool {
    args.is_empty()
}

fn has_info_flag(args: &[&str]) -> bool {
    args.iter().any(|t| matches!(*t, "--version" | "--help"))
}

fn has_editor_info_flag(args: &[&str]) -> bool {
    has_info_flag(args) || args.contains(&"-h")
}

fn has_operand(args: &[&str]) -> bool {
    args.iter().any(|t| !t.starts_with('-'))
}

fn has_sql_source(args: &[&str], short: &str, long: &str) -> bool {
    let long_eq = format!("{}=", long);
    args.iter().any(|t| {
        *t == short
            || *t == long
            || t.starts_with(long_eq.as_str())
            || (t.starts_with(short) && t.len() > short.len())
    })
}

fn redis_cli_flag_takes_value(tok: &str) -> bool {
    matches!(
        tok,
        "-h" | "-p"
            | "-a"
            | "-u"
            | "-s"
            | "-n"
            | "--host"
            | "--port"
            | "--pass"
            | "--user"
            | "--dbnum"
            | "--sock"
    )
}

fn redis_cli_has_command(args: &[&str]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let tok = args[i];
        if !tok.starts_with('-') {
            return true;
        }
        let head = tok.split('=').next().unwrap_or(tok);
        if redis_cli_flag_takes_value(head) {
            i += if tok.contains('=') { 1 } else { 2 };
        } else if tok.starts_with("--") && !tok.contains('=') {
            return true;
        } else {
            i += 1;
        }
    }
    false
}

pub(crate) fn posix_single_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

struct SshAskpass {
    _password_file: tempfile::NamedTempFile,
    script_file: tempfile::NamedTempFile,
}

impl SshAskpass {
    fn new(password: &str) -> std::io::Result<Self> {
        use std::io::Write;

        let mut pw_file = tempfile::Builder::new()
            .prefix("opencrabs-ssh-pw-")
            .tempfile()?;
        pw_file.write_all(password.as_bytes())?;
        pw_file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(pw_file.path(), perms)?;
        }

        let pw_path = pw_file.path().to_string_lossy().to_string();
        let script_body = format!("#!/bin/sh\nexec cat {}\n", posix_single_quote(&pw_path));
        let mut script_file = tempfile::Builder::new()
            .prefix("opencrabs-ssh-askpass-")
            .suffix(".sh")
            .tempfile()?;
        script_file.write_all(script_body.as_bytes())?;
        script_file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(script_file.path(), perms)?;
        }

        Ok(Self {
            _password_file: pw_file,
            script_file,
        })
    }

    fn script_path(&self) -> &std::path::Path {
        self.script_file.path()
    }
}
