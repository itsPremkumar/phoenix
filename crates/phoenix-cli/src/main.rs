//! Phoenix command line interface.
//!
//! With no subcommand, `phoenix` starts the local server (historical behavior). `phoenix exec`
//! runs a single non-interactive turn against the same persisted run lifecycle.

mod app_server;
mod app_server_client;
mod apply;
mod auth;
mod board;
mod cli;
mod doctor;
mod exec;
mod execpolicy;
mod ide_context;
mod login;
mod mcp;
mod models;
mod plugins;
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
        Some(cli::Command::AppServer(args)) => {
            if args.print_startup_config {
                match app_server::print_startup_config() {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        eprintln!("error: {error}");
                        std::process::exit(1);
                    }
                }
            } else if args.client {
                match app_server::client() {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        eprintln!("error: {error}");
                        std::process::exit(1);
                    }
                }
            } else if let Some(socket) = args.daemon.as_deref() {
                match app_server::serve_daemon(socket).await {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        eprintln!("error: {error}");
                        std::process::exit(1);
                    }
                }
            } else {
                match app_server::run() {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        eprintln!("error: {error}");
                        std::process::exit(1);
                    }
                }
            }
        }
        Some(cli::Command::Board(args)) => {
            let result = match args.command {
                cli::BoardSubcommand::List(a) => {
                    board::list(a.thread.as_deref(), a.task.as_deref(), a.json).await
                }
                cli::BoardSubcommand::Post(a) => {
                    board::post(
                        a.thread.as_deref(),
                        a.task.as_deref(),
                        &a.topic,
                        a.from.as_deref(),
                        &a.content,
                    )
                    .await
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
        Some(cli::Command::Plugins(args)) => {
            let json = matches!(
                args.command,
                Some(cli::PluginsSubcommand::List(cli::PluginsListArgs {
                    json: true
                }))
            );
            match plugins::list(json).await {
                Ok(()) => Ok(()),
                Err(error) => {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
        }
        Some(cli::Command::Mcp(args)) => {
            let result = match args.command {
                cli::McpSubcommand::List(a) => mcp::list(a.json).await,
                cli::McpSubcommand::Refresh(a) => mcp::refresh(a.json).await,
                cli::McpSubcommand::Serve => mcp::serve().await,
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
                    cli::ThreadsSubcommand::Archive(a) => {
                        threads::archive(&a.thread_id, false).await
                    }
                    cli::ThreadsSubcommand::Unarchive(a) => {
                        threads::archive(&a.thread_id, true).await
                    }
                    cli::ThreadsSubcommand::Delete(a) => threads::delete(&a.thread_id).await,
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
            "OpenAI-compatible (chat completions and responses), Anthropic, Gemini, Ollama and LM Studio; keyless local providers",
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
            "jailed filesystem tools incl. apply_patch; shell gated behind explicit opt-ins; managed exec_command/write_stdin sessions (pipes or TTY); memory, skill and web-search tools",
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
            "implemented",
            "stdio JSON-RPC client; remote tools appear as mcp.<server>.<tool>",
        ),
        (
            "skills",
            "implemented",
            "SKILL.md discovery, bounded prompt index and a skill tool",
        ),
        (
            "hooks",
            "implemented",
            "pre/post tool and turn hooks; a hook may block a call, a failure never stops a run",
        ),
        (
            "sandbox",
            "implemented",
            "OS-enforced process sandbox: restricted token on Windows, bwrap/seatbelt builders, allowlisting proxy; no elevation required",
        ),
        (
            "tui",
            "implemented",
            "ratatui terminal interface with streaming turns, keyboard approvals and Ctrl-C interruption",
        ),
        (
            "app_server",
            "implemented",
            "newline-delimited JSON-RPC 2.0 over stdio for editor integrations",
        ),
        (
            "compaction",
            "implemented",
            "transcript-derived history summary with a keep-recent window",
        ),
        (
            "guardian",
            "implemented",
            "fail-closed review that must approve a scheduled task before it completes",
        ),
        (
            "web_search",
            "implemented",
            "opt-in search tool with a keyless default backend and Codex's exec item shape",
        ),
        (
            "otel",
            "implemented",
            "opt-in OTLP/HTTP JSON export of run usage metrics",
        ),
    ];
    println!("{:<12} {:<12} NOTE", "FEATURE", "STATUS");
    for (name, status, note) in FEATURES {
        println!("{name:<12} {status:<12} {note}");
    }
}
