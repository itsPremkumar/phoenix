//! Phoenix command line interface.
//!
//! With no subcommand, `phoenix` starts the local server (historical behavior). `phoenix exec`
//! runs a single non-interactive turn against the same persisted run lifecycle.

mod apply;
mod cli;
mod doctor;
mod exec;
mod execpolicy;
mod sandbox;
mod serve;
mod setup;
mod usage;

use clap::{CommandFactory, Parser};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "phoenix=info,tower_http=info".into()),
        )
        .init();

    let cli = cli::Cli::parse();
    match cli.command {
        None | Some(cli::Command::Serve(_)) => {
            let config = phoenix_config::Config::load()?;
            serve::run(config).await
        }
        Some(cli::Command::Exec(args)) => match exec::run(args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Doctor(args)) => match doctor::run(&args) {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Apply(args)) => match apply::run(args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Completion(args)) => {
            print_completion(&args);
            Ok(())
        }
        Some(cli::Command::Execpolicy(args)) => match execpolicy::run(&args) {
            Ok(()) => Ok(()),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Features) => {
            print_features();
            Ok(())
        }
        Some(cli::Command::Sandbox(args)) => match sandbox::run(&args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
    }
}

/// Generate a completion script for the full CLI (including the exec subcommands).
fn print_completion(args: &cli::CompletionArgs) {
    let mut command = cli::Cli::command();
    clap_complete::generate(args.shell, &mut command, "phoenix", &mut std::io::stdout());
}

/// Implemented capability flags. Statuses intentionally mirror `docs/FEATURE_PARITY_MATRIX.md`;
/// nothing here is a parity claim.
fn print_features() {
    const FEATURES: &[(&str, &str, &str)] = &[
        (
            "serve",
            "implemented",
            "loopback HTTP API and browser workspace",
        ),
        (
            "exec",
            "in_progress",
            "non-interactive turn: JSONL events incl. tool items, resume/fork/review, output-schema",
        ),
        (
            "apply",
            "implemented",
            "apply a task's persisted turn diff with git apply --3way",
        ),
        (
            "doctor",
            "implemented",
            "schema-versioned local diagnostics with --json",
        ),
        (
            "completion",
            "implemented",
            "clap-generated bash/zsh/fish/powershell scripts",
        ),
        (
            "providers",
            "in_progress",
            "OpenAI-compatible, Anthropic, Ollama; Gemini streaming pending",
        ),
        (
            "tasks",
            "in_progress",
            "persisted goal/task DAG, leases, worker, review queue",
        ),
        (
            "workforce",
            "in_progress",
            "bots, swarms, message plane, fleet kill switch",
        ),
        (
            "tools",
            "in_progress",
            "jailed filesystem tools incl. apply_patch; shell gated behind explicit opt-ins; managed exec_command/write_stdin sessions (pipes or TTY)",
        ),
        (
            "execpolicy",
            "implemented",
            "layered .rules per-command decisions for shell_exec/exec_command; hidden execpolicy check CLI",
        ),
        (
            "approvals",
            "implemented",
            "session-scoped grants, model auto-review (--approve-for-me), escalation requests, request_permissions, multi-call batches",
        ),
        (
            "interrupts",
            "implemented",
            "Ctrl-C cancels the active run; aborted tool outputs, declined command items, interrupted-turn markers",
        ),
        (
            "memory",
            "in_progress",
            "scoped SQLite memory with bounded retrieval",
        ),
        (
            "plugins",
            "in_progress",
            "statically linked plugins with grants and teardown",
        ),
        (
            "mcp",
            "not_started",
            "protocol crates exist; no interoperable client/server",
        ),
        ("skills", "not_started", "loader not implemented"),
        (
            "sandbox",
            "in_progress",
            "OS-enforced process sandbox: restricted token on Windows, bwrap/seatbelt builders, allowlisting proxy; no elevation required",
        ),
    ];
    println!("{:<12} {:<12} NOTE", "FEATURE", "STATUS");
    for (name, status, note) in FEATURES {
        println!("{name:<12} {status:<12} {note}");
    }
}
