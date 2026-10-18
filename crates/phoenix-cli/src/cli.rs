//! Command-line surface for the `phoenix` binary.
//!
//! The command tree mirrors the Codex CLI where a Phoenix equivalent exists: `exec` is the
//! non-interactive entry point, and flags that Phoenix cannot honor yet fail loudly instead of
//! being silently ignored.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "phoenix",
    version,
    about = "Phoenix local agent runtime",
    long_about = None
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the local Phoenix HTTP server (the default when no subcommand is given).
    Serve(ServeArgs),
    /// Run a single non-interactive agent turn.
    #[command(visible_alias = "e")]
    Exec(ExecArgs),
    /// List implemented capability flags.
    Features,
}

#[derive(Debug, Args, Default)]
pub struct ServeArgs {}

#[derive(Debug, Args)]
pub struct ExecArgs {
    /// Initial instructions for the agent. `-` forces reading the prompt from stdin. When stdin
    /// is piped alongside a prompt, stdin is appended as a `<stdin>` block.
    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,

    /// Print the run as a JSONL event stream on stdout.
    #[arg(long = "json", alias = "experimental-json")]
    pub json: bool,

    /// Color settings for human-readable output.
    #[arg(long = "color", value_enum, default_value_t = ColorChoice::Auto)]
    pub color: ColorChoice,

    /// Write the final assistant message to this file.
    #[arg(short = 'o', long = "output-last-message", value_name = "FILE")]
    pub output_last_message: Option<PathBuf>,

    /// Run without persisting the session to the configured database.
    #[arg(long = "ephemeral")]
    pub ephemeral: bool,

    /// Accepted for Codex CLI compatibility; Phoenix never requires a Git repository.
    #[arg(long = "skip-git-repo-check")]
    pub skip_git_repo_check: bool,

    /// Model to use (must name a configured `[[models]]` id).
    #[arg(short = 'm', long = "model")]
    pub model: Option<String>,

    /// Use this directory as the working root before loading configuration.
    #[arg(short = 'C', long = "cd", value_name = "DIR")]
    pub cd: Option<PathBuf>,

    /// Do not load the on-disk configuration; use built-in defaults only.
    #[arg(long = "ignore-user-config")]
    pub ignore_user_config: bool,

    /// Reject unrecognized top-level configuration keys.
    #[arg(long = "strict-config")]
    pub strict_config: bool,

    /// Accepted for compatibility; execpolicy rule files are not implemented yet.
    #[arg(long = "ignore-rules")]
    pub ignore_rules: bool,

    /// Sandbox mode for the turn: read-only, workspace-write, or danger-full-access.
    #[arg(short = 's', long = "sandbox", value_enum, value_name = "MODE")]
    pub sandbox: Option<SandboxMode>,

    /// Skip all confirmation prompts and sandboxing. EXTREMELY DANGEROUS; intended for
    /// externally sandboxed environments only. Tool policy and allowlists still apply.
    #[arg(long = "dangerously-bypass-approvals-and-sandbox", alias = "yolo")]
    pub bypass_approvals_and_sandbox: bool,

    /// Image attachment(s) for the prompt (not supported yet).
    #[arg(short = 'i', long = "image", value_name = "FILE")]
    pub images: Vec<PathBuf>,

    /// Configuration overrides as `key=value` (not supported yet).
    #[arg(short = 'c', long = "config", value_name = "KEY=VALUE")]
    pub config_overrides: Vec<String>,

    /// JSON Schema describing the final response shape (not supported yet).
    #[arg(long = "output-schema", value_name = "FILE")]
    pub output_schema: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum ColorChoice {
    Always,
    Never,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum SandboxMode {
    ReadOnly,
    WorkspaceWrite,
    DangerFullAccess,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_accepts_the_codex_compatibility_flags() {
        let cli = Cli::try_parse_from([
            "phoenix",
            "exec",
            "fix the failing test",
            "--json",
            "--color",
            "never",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "--strict-config",
            "--ignore-rules",
            "-m",
            "coder",
            "-C",
            ".",
        ])
        .unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.prompt.as_deref(), Some("fix the failing test"));
        assert!(args.json);
        assert_eq!(args.color, ColorChoice::Never);
        assert_eq!(args.sandbox, Some(SandboxMode::ReadOnly));
        assert!(args.skip_git_repo_check);
        assert!(args.strict_config);
        assert!(args.ignore_rules);
        assert_eq!(args.model.as_deref(), Some("coder"));
    }

    #[test]
    fn exec_alias_and_dangerous_alias_resolve() {
        let cli = Cli::try_parse_from(["phoenix", "e", "hi", "--yolo"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.bypass_approvals_and_sandbox);
    }

    #[test]
    fn experimental_json_alias_is_accepted() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "--experimental-json"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.json);
    }

    #[test]
    fn sandbox_modes_use_kebab_case_values() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "-s", "workspace-write"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.sandbox, Some(SandboxMode::WorkspaceWrite));
        assert!(Cli::try_parse_from(["phoenix", "exec", "hi", "-s", "workspace_write"]).is_err());
    }

    #[test]
    fn no_subcommand_means_server_default() {
        let cli = Cli::try_parse_from(["phoenix"]).unwrap();
        assert!(cli.command.is_none());
    }
}
