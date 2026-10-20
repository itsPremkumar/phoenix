//! Phoenix command line interface.
//!
//! With no subcommand, `phoenix` starts the local server (historical behavior). `phoenix exec`
//! runs a single non-interactive turn against the same persisted run lifecycle.

mod app_server;
mod apply;
mod auth;
mod cli;
mod doctor;
mod evolution;
mod exec;
mod execpolicy;
mod login;
mod mcp;
mod models;
mod sandbox;
mod serve;
mod setup;
mod threads;
mod trace;
mod tui;
mod usage;
mod worktree;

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
        Some(cli::Command::Doctor(args)) => match doctor::run(&args).await {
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
        Some(cli::Command::Auth(args)) => match auth::run(&args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Login(args)) => match login::login(&args.provider, args.api_key) {
            Ok(()) => Ok(()),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Logout(args)) => match login::logout(&args.provider) {
            Ok(()) => Ok(()),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Models(args)) => {
            let json = matches!(
                args.command,
                Some(cli::ModelsSubcommand::List(cli::ModelsListArgs {
                    json: true
                }))
            );
            match models::list(json) {
                Ok(()) => Ok(()),
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
        }
        Some(cli::Command::AppServer) => match app_server::run() {
            Ok(()) => Ok(()),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Mcp(args)) => {
            let result = match args.command {
                cli::McpSubcommand::List(a) => mcp::list(a.json).await,
                cli::McpSubcommand::Call(a) => {
                    mcp::call(&a.server, &a.tool, a.arguments.as_deref().unwrap_or("")).await
                }
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
        }
        Some(cli::Command::Trace(args)) => match trace::run(&args.thread_id, args.json).await {
            Ok(()) => Ok(()),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Threads(args)) => {
            let result =
                match args
                    .command
                    .unwrap_or(cli::ThreadsSubcommand::List(cli::ThreadsListArgs {
                        json: false,
                    })) {
                    cli::ThreadsSubcommand::List(a) => threads::list(a.json).await,
                    cli::ThreadsSubcommand::Show(a) => threads::show(&a.thread_id).await,
                };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
        }
        Some(cli::Command::Worktree(args)) => {
            let result = match args.command {
                cli::WorktreeSubcommand::Create(a) => worktree::create(&a.name, a.path),
                cli::WorktreeSubcommand::List => worktree::list(),
                cli::WorktreeSubcommand::Remove(a) => worktree::remove(&a.name, a.force),
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
        }
        Some(cli::Command::Evolution(args)) => {
            let result = match args.command {
                cli::EvolutionSubcommand::List { json } => evolution::list(json).await,
                cli::EvolutionSubcommand::Show { experiment_id } => {
                    evolution::show(&experiment_id).await
                }
                cli::EvolutionSubcommand::Candidates { experiment_id } => {
                    evolution::candidates(&experiment_id).await
                }
                cli::EvolutionSubcommand::Start {
                    kind,
                    name,
                    dataset_source,
                    dataset,
                    iterations,
                    population_size,
                    baseline,
                } => {
                    evolution::start(
                        &kind,
                        &name,
                        dataset_source.as_deref(),
                        dataset.as_deref(),
                        iterations,
                        population_size,
                        baseline.as_deref(),
                    )
                    .await
                }
                cli::EvolutionSubcommand::Approve {
                    experiment_id,
                    candidate_id,
                    reason,
                } => {
                    evolution::approve(&experiment_id, candidate_id.as_deref(), reason.as_deref())
                        .await
                }
                cli::EvolutionSubcommand::Promote {
                    experiment_id,
                    candidate_id,
                    reason,
                } => {
                    evolution::promote(&experiment_id, candidate_id.as_deref(), reason.as_deref())
                        .await
                }
                cli::EvolutionSubcommand::Rollback {
                    experiment_id,
                    version,
                    reason,
                } => evolution::rollback(&experiment_id, version, reason.as_deref()).await,
                cli::EvolutionSubcommand::Report { experiment_id } => {
                    evolution::report(&experiment_id).await
                }
                cli::EvolutionSubcommand::Config => evolution::config().await,
                cli::EvolutionSubcommand::Targets => evolution::targets().await,
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
        }
        Some(cli::Command::Tui) => match tui::run() {
            Ok(()) => Ok(()),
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
