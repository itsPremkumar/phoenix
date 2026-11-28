//! `phoenix config models ...` — additive Wave 1 operator surface for the
//! editable runtime model configuration (architecture plan §11).
//!
//! Operations that need a running host are explicit stubs: they report
//! `SKIP — not yet wired` instead of inventing a second loader or pretending
//! to talk to a service that composition has only just started publishing.
//! `validate` and `build` delegate to the checked-in deterministic generator
//! script when it (and `node`) are available.

use std::path::PathBuf;

use anyhow::Result;

use crate::cli::{
    ConfigModelsArgs, ConfigModelsBuildArgs, ConfigModelsJsonArgs, ConfigModelsListArgs,
    ConfigModelsReloadArgs, ConfigModelsSubcommand, ConfigModelsTargetArgs,
    ConfigModelsValidateArgs,
};

const CHECK_SCRIPT: &str = "scripts/check-model-config.mjs";
const GENERATOR: &str = "scripts/generate-model-config.mjs";

enum Check {
    Pass(String),
    Fail(String),
    Skip(String),
}

/// Mirrors `commands::config::record` so output stays in the existing reporter
/// style without importing private helpers across modules.
fn record(label: &str, result: Check, counts: &mut (usize, usize, usize)) {
    let (tag, detail) = match &result {
        Check::Pass(detail) => ("PASS", detail),
        Check::Fail(detail) => ("FAIL", detail),
        Check::Skip(detail) => ("SKIP", detail),
    };
    println!("  [{tag}] {label} — {detail}");
    match result {
        Check::Pass(_) => counts.0 += 1,
        Check::Fail(_) => counts.1 += 1,
        Check::Skip(_) => counts.2 += 1,
    }
}

pub fn run(args: ConfigModelsArgs) -> Result<i32> {
    match args.command {
        ConfigModelsSubcommand::List(args) => list(args),
        ConfigModelsSubcommand::Show(args) => show(args, "show"),
        ConfigModelsSubcommand::Explain(args) => show(args, "explain"),
        ConfigModelsSubcommand::Validate(args) => validate(args),
        ConfigModelsSubcommand::Status(args) => status(args),
        ConfigModelsSubcommand::Reload(args) => reload(args),
        ConfigModelsSubcommand::Build(args) => build(args),
        ConfigModelsSubcommand::Doctor(args) => doctor(args),
    }
}

/// Walk ancestor directories so the command works from any workspace member.
fn script_path(relative: &str) -> Option<PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    loop {
        let candidate = dir.join(relative);
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn delegate(
    script_relative: &str,
    args: &[&str],
    counts: &mut (usize, usize, usize),
) -> Result<i32> {
    let Some(script) = script_path(script_relative) else {
        record(
            script_relative,
            Check::Skip("not found from the current directory".into()),
            counts,
        );
        return Ok(0);
    };
    let output = match std::process::Command::new("node")
        .arg(&script)
        .args(args)
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            record("node", Check::Skip(format!("unavailable: {error}")), counts);
            return Ok(0);
        }
    };
    if !output.stdout.is_empty() {
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    let result = if output.status.success() {
        Check::Pass("script completed".into())
    } else {
        Check::Fail(format!("script exited with {}", output.status))
    };
    record(script_relative, result, counts);
    Ok(if output.status.success() { 0 } else { 1 })
}

fn validate(args: ConfigModelsValidateArgs) -> Result<i32> {
    println!("Phoenix model configuration validation");
    let mut counts = (0usize, 0usize, 0usize);
    if let Some(file) = args.file.as_deref() {
        record(
            &file.display().to_string(),
            Check::Skip("single-file validation is not yet wired; authority files are checked".into()),
            &mut counts,
        );
    }
    if args.strict {
        record(
            "--strict",
            Check::Skip("strict mode is not yet wired into the generator".into()),
            &mut counts,
        );
    }
    if args.check_env {
        record(
            "--check-env",
            Check::Skip("env-name checks are not yet wired into the generator".into()),
            &mut counts,
        );
    }
    let code = delegate(CHECK_SCRIPT, &[], &mut counts)?;
    println!(
        "Summary: {} passed, {} failed, {} skipped",
        counts.0, counts.1, counts.2
    );
    Ok(code)
}

fn build(args: ConfigModelsBuildArgs) -> Result<i32> {
    println!("Phoenix model configuration artifact build");
    let mut counts = (0usize, 0usize, 0usize);
    let check_args = ["--check"];
    let no_args: [&str; 0] = [];
    let script_args: &[&str] = if args.check { &check_args } else { &no_args };
    let code = delegate(GENERATOR, script_args, &mut counts)?;
    println!(
        "Summary: {} passed, {} failed, {} skipped",
        counts.0, counts.1, counts.2
    );
    Ok(code)
}

fn not_wired(operation: &str, detail: &str) -> Result<i32> {
    println!("Phoenix model config: {operation}");
    println!("  [SKIP] {detail} — not yet wired (requires a running host service)");
    Ok(0)
}

fn list(args: ConfigModelsListArgs) -> Result<i32> {
    let detail = format!(
        "list (profile={}, json={}, source={})",
        args.profile.as_deref().unwrap_or("default"),
        args.json,
        args.source
    );
    not_wired("list", &detail)
}

fn show(args: ConfigModelsTargetArgs, operation: &str) -> Result<i32> {
    not_wired(
        operation,
        &format!("{} (json={})", args.target, args.json),
    )
}

fn status(args: ConfigModelsJsonArgs) -> Result<i32> {
    not_wired("status", &format!("json={}", args.json))
}

fn reload(args: ConfigModelsReloadArgs) -> Result<i32> {
    not_wired("reload", &format!("wait_ms={}", args.wait_ms))
}

fn doctor(args: ConfigModelsJsonArgs) -> Result<i32> {
    not_wired("doctor", &format!("json={}", args.json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Cli, Command, ConfigSubcommand};
    use clap::Parser;

    fn parse_models(argv: &[&str]) -> ConfigModelsArgs {
        let cli = Cli::try_parse_from(argv).expect("arguments must parse");
        match cli.command.expect("a subcommand") {
            Command::Config(config) => match config.command {
                ConfigSubcommand::Models(models) => models,
                _ => panic!("expected `phoenix config models`"),
            },
            _ => panic!("expected `phoenix config`"),
        }
    }

    #[test]
    fn config_models_parses_every_subcommand() {
        for tail in [
            vec!["list"],
            vec!["show", "chat"],
            vec!["explain", "chat"],
            vec!["validate"],
            vec!["status"],
            vec!["reload"],
            vec!["build"],
            vec!["doctor"],
        ] {
            let mut argv = vec!["phoenix", "config", "models"];
            argv.extend(tail.iter().copied());
            let _ = parse_models(&argv);
        }
    }

    #[test]
    fn list_flags_and_profile_parse() {
        let args = parse_models(&[
            "phoenix",
            "config",
            "models",
            "list",
            "--profile",
            "prod",
            "--json",
            "--source",
        ]);
        match args.command {
            ConfigModelsSubcommand::List(list) => {
                assert_eq!(list.profile.as_deref(), Some("prod"));
                assert!(list.json);
                assert!(list.source);
            }
            _ => panic!("expected list"),
        }
    }

    #[test]
    fn target_validate_reload_and_build_flags_parse() {
        let args = parse_models(&[
            "phoenix", "config", "models", "show", "chat", "--json",
        ]);
        match args.command {
            ConfigModelsSubcommand::Show(show) => {
                assert_eq!(show.target, "chat");
                assert!(show.json);
            }
            _ => panic!("expected show"),
        }

        let args = parse_models(&[
            "phoenix",
            "config",
            "models",
            "validate",
            "--file",
            "config/models.toml",
            "--strict",
            "--check-env",
        ]);
        match args.command {
            ConfigModelsSubcommand::Validate(validate) => {
                assert_eq!(validate.file, Some(PathBuf::from("config/models.toml")));
                assert!(validate.strict);
                assert!(validate.check_env);
            }
            _ => panic!("expected validate"),
        }

        let args = parse_models(&[
            "phoenix", "config", "models", "reload", "--wait-ms", "750",
        ]);
        match args.command {
            ConfigModelsSubcommand::Reload(reload) => assert_eq!(reload.wait_ms, 750),
            _ => panic!("expected reload"),
        }

        let args = parse_models(&["phoenix", "config", "models", "build", "--check"]);
        match args.command {
            ConfigModelsSubcommand::Build(build) => assert!(build.check),
            _ => panic!("expected build"),
        }
    }

    #[test]
    fn reload_wait_ms_defaults_to_2000() {
        let args = parse_models(&["phoenix", "config", "models", "reload"]);
        match args.command {
            ConfigModelsSubcommand::Reload(reload) => assert_eq!(reload.wait_ms, 2000),
            _ => panic!("expected reload"),
        }
    }
}
