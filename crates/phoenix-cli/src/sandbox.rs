//! `phoenix sandbox` — run and inspect the OS-enforced process sandbox.
//!
//! `status` is platform-neutral. `setup` and `uninstall` manage the Windows backend's machine
//! state (a Phoenix-home JSON file plus capability-SID ACL grants) and report a clear error on
//! other platforms, mirroring Codex's Windows-only sandbox setup/uninstall commands. `run`
//! executes one command under the configured policy and always fails closed: a policy the
//! platform cannot enforce is reported, never silently run unsandboxed.

use anyhow::{bail, Context, Result};
use phoenix_config::{Config, ConfigLoadOptions};
use phoenix_core::ProcessSandboxMode;

use crate::cli::{SandboxArgs, SandboxMode, SandboxRunArgs, SandboxSubcommand};

/// Map the CLI's `--sandbox` values onto containment scopes.
pub(crate) fn scope_of(mode: SandboxMode) -> phoenix_sandbox::SandboxScope {
    match mode {
        SandboxMode::ReadOnly => phoenix_sandbox::SandboxScope::ReadOnly,
        SandboxMode::WorkspaceWrite => phoenix_sandbox::SandboxScope::WorkspaceWrite,
        SandboxMode::DangerFullAccess => phoenix_sandbox::SandboxScope::DangerFullAccess,
    }
}

/// Run one `phoenix sandbox` subcommand. Returns the process exit code.
pub async fn run(args: &SandboxArgs) -> Result<i32> {
    match &args.command {
        SandboxSubcommand::Status(status) => {
            status_command(status)?;
            Ok(0)
        }
        SandboxSubcommand::Setup(args) => {
            setup_command(args.elevated)?;
            Ok(0)
        }
        SandboxSubcommand::Uninstall => {
            uninstall_command()?;
            Ok(0)
        }
        SandboxSubcommand::Run(run) => run_command(run).await,
    }
}

fn status_report() -> serde_json::Value {
    let capability = phoenix_sandbox::detect();
    let mut report = serde_json::json!({
        "backend": capability.backend.name(),
        "available": capability.available,
        "program": capability.program.as_ref().map(|path| path.display().to_string()),
        "reason": capability.reason,
        "notes": capability.notes,
    });
    #[cfg(windows)]
    {
        let snapshot = phoenix_sandbox::windows::status();
        report["state_path"] = serde_json::json!(snapshot.state_path.display().to_string());
        report["state_present"] = serde_json::json!(snapshot.state_present);
        report["granted_roots"] = serde_json::json!(snapshot.granted_roots);
        report["helper"] = serde_json::json!(snapshot
            .helper
            .as_ref()
            .map(|path| path.display().to_string()));
        report["elevated"] = serde_json::json!({
            "available": snapshot.elevated.available,
            "reason": snapshot.elevated.reason,
            "capabilities": snapshot.elevated.capabilities,
        });
    }
    report
}

fn status_command(args: &crate::cli::SandboxStatusArgs) -> Result<()> {
    let report = status_report();
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!(
        "backend:   {}",
        report["backend"].as_str().unwrap_or("unknown")
    );
    println!(
        "available: {}",
        match report["available"].as_bool() {
            Some(true) => "yes",
            _ => "no",
        }
    );
    if let Some(program) = report["program"].as_str() {
        println!("program:   {program}");
    }
    if let Some(reason) = report["reason"].as_str() {
        println!("reason:    {reason}");
    }
    #[cfg(windows)]
    {
        println!(
            "state:     {}{}",
            report["state_path"].as_str().unwrap_or(""),
            match report["state_present"].as_bool() {
                Some(true) => "",
                _ => " (not created yet; run `phoenix sandbox setup`)",
            }
        );
        if let Some(helper) = report["helper"].as_str() {
            println!("helper:    {helper}");
        } else {
            println!("helper:    phoenix-sandbox-run.exe not found next to the phoenix binary");
        }
        if let Some(roots) = report["granted_roots"].as_array() {
            if !roots.is_empty() {
                println!("writable roots with capability grants:");
                for root in roots {
                    if let Some(root) = root.as_str() {
                        println!("  {root}");
                    }
                }
            }
        }
        if let Some(elevated) = report["elevated"].as_object() {
            let available = elevated
                .get("available")
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            println!("elevated:   {}", if available { "yes" } else { "no" });
            if let Some(reason) = elevated.get("reason").and_then(|value| value.as_str()) {
                println!("            {reason}");
            }
            if let Some(capabilities) = elevated
                .get("capabilities")
                .and_then(|value| value.as_array())
            {
                for capability in capabilities.iter().filter_map(|value| value.as_str()) {
                    println!("            would add: {capability}");
                }
            }
        }
    }
    for note in report["notes"].as_array().into_iter().flatten() {
        if let Some(note) = note.as_str() {
            println!("note:      {note}");
        }
    }
    Ok(())
}

fn setup_command(elevated: bool) -> Result<()> {
    #[cfg(windows)]
    {
        if elevated {
            let message = phoenix_sandbox::windows::setup_elevated()
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            println!("{message}");
            return Ok(());
        }
        let state = phoenix_sandbox::windows::ensure_state()
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        println!("sandbox state: {}", phoenix_sandbox::state_path().display());
        println!("capability SIDs: {}", state.roots.len());
        let message = phoenix_sandbox::windows::selftest()
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        println!("{message}");
        println!(
            "note: writes are contained by capability-SID ACLs; deny-read paths and network \
             filtering are not enforced by this unprivileged backend"
        );
        let elevated = phoenix_sandbox::windows::elevated_status();
        if !elevated.available {
            println!(
                "elevated backend: unavailable — {}",
                elevated.reason.unwrap_or_default()
            );
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if elevated {
            bail!("the elevated sandbox is a Windows-only backend");
        }
        bail!("`phoenix sandbox setup` is only supported on Windows")
    }
}

fn uninstall_command() -> Result<()> {
    #[cfg(windows)]
    {
        let revoked = phoenix_sandbox::windows::revoke_all_grants()
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        println!("revoked capability grants on {revoked} writable root(s)");
        println!("removed {}", phoenix_sandbox::state_path().display());
        Ok(())
    }
    #[cfg(not(windows))]
    {
        bail!("`phoenix sandbox uninstall` is only supported on Windows")
    }
}

async fn run_command(args: &SandboxRunArgs) -> Result<i32> {
    if let Some(dir) = &args.cd {
        let canonical = std::fs::canonicalize(dir)
            .with_context(|| format!("--cd `{}` cannot be resolved", dir.display()))?;
        if !canonical.is_dir() {
            bail!("--cd `{}` is not a directory", canonical.display());
        }
        std::env::set_current_dir(&canonical)?;
    }
    let mut config = if args.ignore_user_config {
        Config::default()
    } else {
        Config::load_with_options(ConfigLoadOptions {
            ignore_user_config: false,
            strict: args.strict_config,
            ..ConfigLoadOptions::default()
        })?
    };
    match args.scope {
        Some(mode) => {
            config.security.sandbox_mode = scope_of(mode);
            config.security.process_sandbox = ProcessSandboxMode::OsEnforced;
            if mode == SandboxMode::ReadOnly {
                config.security.read_only = true;
            }
        }
        None => {
            // `phoenix sandbox run` is an explicit containment request.
            config.security.process_sandbox = ProcessSandboxMode::OsEnforced;
        }
    }
    let errors = config.validate();
    if !errors.is_empty() {
        let details = errors
            .iter()
            .map(|error| format!("{}: {}", error.path, error.message))
            .collect::<Vec<_>>()
            .join("; ");
        bail!("configuration is invalid after command-line overrides: {details}");
    }

    let (policy, _env) = crate::setup::sandbox_policy_with_proxy(&config, false)
        .await
        .map_err(|error| anyhow::anyhow!(error))?;
    let (program, rest) = args
        .command
        .split_first()
        .context("a command is required after `--`")?;
    let wrapped = phoenix_sandbox::wrap_command(&policy, program, rest)
        .map_err(|error| anyhow::anyhow!("sandbox refused to run `{program}`: {error}"))?;

    let mut command = tokio::process::Command::new(&wrapped.program);
    command
        .args(&wrapped.args)
        .envs(wrapped.env)
        .kill_on_drop(true);
    let status = command
        .status()
        .await
        .with_context(|| format!("cannot start `{program}`"))?;
    Ok(status.code().unwrap_or(1))
}
