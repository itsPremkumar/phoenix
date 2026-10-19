//! Phoenix command line interface.
//!
//! With no subcommand, `phoenix` starts the local server (historical behavior). `phoenix exec`
//! runs a single non-interactive turn against the same persisted run lifecycle.

mod cli;
mod exec;
mod serve;
mod setup;
mod usage;

use clap::Parser;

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
        Some(cli::Command::Features) => {
            print_features();
            Ok(())
        }
    }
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
            "non-interactive turn: JSONL events incl. tool items, resume/fork, output-schema",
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
            "jailed filesystem tools; shell gated behind explicit opt-ins",
        ),
        (
            "approvals",
            "in_progress",
            "call-bound single-call chat approvals; task approvals fail closed",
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
            "not_started",
            "no OS-enforced backend; trusted_local is not isolation",
        ),
    ];
    println!("{:<12} {:<12} NOTE", "FEATURE", "STATUS");
    for (name, status, note) in FEATURES {
        println!("{name:<12} {status:<12} {note}");
    }
}
