#![forbid(unsafe_code)]

pub(crate) mod cli;
pub mod cognitive;
pub mod commands;
pub mod config;
pub mod governance;
pub mod ops;
pub mod server;
pub mod workspace;

#[cfg(test)]
pub(crate) mod test_support;

pub use self::cognitive::*;
pub use self::config::*;
pub use self::governance::*;
pub use self::ops::*;
pub use self::server::*;
pub use self::workspace::*;
use clap::{CommandFactory, Parser};

pub(crate) fn main() -> Result<(), Box<dyn std::error::Error>> {
    const STACK_BYTES: usize = 32 * 1024 * 1024;
    let process_started = std::time::Instant::now();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(STACK_BYTES)
        .build()?;
    let handle = runtime.handle().clone();
    let worker = std::thread::Builder::new()
        .name("phoenix-command".into())
        .stack_size(STACK_BYTES)
        .spawn(move || {
            handle
                .block_on(cli_main(process_started))
                .map_err(|error| error.to_string())
        })?;
    let result = worker.join();
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    let inner = result.map_err(|panic| -> Box<dyn std::error::Error> {
        if let Some(message) = panic.downcast_ref::<&str>() {
            format!("the command worker panicked: {message}").into()
        } else if let Some(message) = panic.downcast_ref::<String>() {
            format!("the command worker panicked: {message}").into()
        } else {
            "the command worker panicked".into()
        }
    })?;
    inner.map_err(std::convert::Into::into)
}

fn report(error: impl std::fmt::Display) -> ! {
    eprintln!("error: {error:#}");
    std::process::exit(1);
}

/// True when the error chain reports that the database schema is incompatible
/// with this binary. The message is produced by the migration runner in
/// `phoenix-surreal-engine`; matching it keeps the classification independent
/// of how many layers wrap the error on its way to `main`.
fn schema_incompatibility(error: &(dyn std::error::Error + 'static)) -> bool {
    const MARKER: &str = "schema migration drift detected";
    let mut current = Some(error);
    while let Some(error) = current {
        if error.to_string().contains(MARKER) {
            return true;
        }
        current = error.source();
    }
    false
}

async fn cli_main(process_started: std::time::Instant) -> Result<(), Box<dyn std::error::Error>> {
    let cli = cli::Cli::parse();
    init_tracing(&cli);
    let env_files = phoenix_config::load_dotenv();
    if !env_files.is_empty() {
        tracing::debug!(files = ?env_files, "loaded environment files");
    }

    match cli.command {
        None | Some(cli::Command::Serve(_)) => {
            let config = phoenix_config::Config::load()?;
            tracing::info!(
                process_to_config_ms = process_started.elapsed().as_millis() as u64,
                "Phoenix serving configuration loaded"
            );
            match serve::run_from_process_start(config, process_started).await {
                Ok(()) => Ok(()),
                Err(error) if schema_incompatibility(&*error) => {
                    // Terminal: the supervisor must not restart this binary
                    // against this database. It exits with a code it recognizes.
                    eprintln!("error: {error:#}");
                    std::process::exit(phoenix_supervisor::EXIT_SCHEMA_INCOMPATIBLE);
                }
                Err(error) => Err(error),
            }
        }
        Some(cli::Command::Exec(args)) => match exec::run(args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Doctor(args)) => match doctor::run(&args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Config(args)) => match commands::config::run(args) {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Apply(args)) => match apply::run(args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Completion(args)) => {
            print_completion(&args);
            Ok(())
        }
        Some(cli::Command::Execpolicy(args)) => match execpolicy::run(&args) {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Features(args)) => {
            features::run(args.json)?;
            Ok(())
        }
        Some(cli::Command::Capabilities(args)) => {
            match ops::capabilities::run(args.json, args.deep, args.allow_mutating_probes).await {
                Ok(0) => Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Crates(args)) => {
            ops::crates::run(ops::crates::Options {
                role: args.role,
                status: args.status,
                concern: args.concern,
                shadows_only: args.shadows,
                json: args.json,
            })?;
            Ok(())
        }
        Some(cli::Command::Bots(args)) => {
            ops::bots::run(args).await?;
            Ok(())
        }
        Some(cli::Command::Sandbox(args)) => match sandbox::run(&args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Auth(args)) => match auth::run(&args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Login(args)) => match login::login(&args.provider, args.api_key) {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Logout(args)) => match login::logout(&args.provider) {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Models(args)) => {
            let (json, providers) = match &args.command {
                Some(cli::ModelsSubcommand::List(cli::ModelsListArgs { json })) => (*json, false),
                Some(cli::ModelsSubcommand::Providers(cli::ModelsListArgs { json })) => {
                    (*json, true)
                }
                None => (false, false),
            };
            let outcome = if providers {
                models::providers(json)
            } else {
                models::list(json)
            };
            match outcome {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::AppServer(args)) => {
            if args.print_startup_config {
                match app_server::print_startup_config() {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        report(error);
                    }
                }
            } else if args.contracts {
                match app_server::print_contracts() {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        report(error);
                    }
                }
            } else if args.client {
                match app_server::client() {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        report(error);
                    }
                }
            } else if let Some(socket) = args.daemon.as_deref() {
                match app_server::serve_daemon(socket).await {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        report(error);
                    }
                }
            } else {
                match app_server::run().await {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        report(error);
                    }
                }
            }
        }
        Some(cli::Command::Queue(args)) => {
            match queue::run(&args.thread_id, args.message, args.list).await {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Watch(args)) => {
            let paths = if args.paths.is_empty() {
                vec![std::path::PathBuf::from(".")]
            } else {
                args.paths.clone()
            };
            let interval = std::time::Duration::from_millis(args.interval_ms.clamp(100, 60_000));
            match watch::run(&paths, interval) {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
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
                    report(error);
                }
            }
        }
        Some(cli::Command::Kanban(args)) => match kanban::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Plugins(args)) => match plugins::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Mcp(args)) => {
            let result = match args.command {
                cli::McpSubcommand::List(a) => mcp::list(a.json).await,
                cli::McpSubcommand::Refresh(a) => mcp::refresh(a.json).await,
                cli::McpSubcommand::Resources(a) => mcp::resources(&a.server, a.json).await,
                cli::McpSubcommand::Serve => mcp::serve().await,
                cli::McpSubcommand::Call(a) => {
                    mcp::call(&a.server, &a.tool, a.arguments.as_deref().unwrap_or("")).await
                }
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Checkpoint(args)) => {
            let result = match args.command {
                cli::CheckpointSubcommand::Create { id, message } => {
                    checkpoint::create(&checkpoint::current_root()?, &id, &message)
                }
                cli::CheckpointSubcommand::List { json } => {
                    checkpoint::list(&checkpoint::current_root()?, json)
                }
                cli::CheckpointSubcommand::Diff { id } => {
                    checkpoint::diff(&checkpoint::current_root()?, &id)
                }
                cli::CheckpointSubcommand::Restore { id } => {
                    checkpoint::restore(&checkpoint::current_root()?, &id)
                }
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Estop(args)) => {
            let result = match args.command {
                cli::EstopSubcommand::Status { json } => estop::status(json).await,
                cli::EstopSubcommand::Raise { reason, scope } => {
                    estop::raise(&reason, &scope).await
                }
                cli::EstopSubcommand::Clear { id, note } => {
                    estop::clear(id.as_deref(), note.as_deref()).await
                }
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Repair(args)) => {
            let result = match args.command {
                cli::RepairSubcommand::Queue { json } => repair::queue(json).await,
                cli::RepairSubcommand::Resolve { id, resolution } => {
                    repair::resolve(&id, &resolution).await
                }
                cli::RepairSubcommand::Classify { output } => {
                    let output = match output {
                        Some(text) => text,
                        None => {
                            let mut text = String::new();
                            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
                            text
                        }
                    };
                    repair::classify(&output)
                }
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Failures(args)) => match failures::taxonomy(args.json) {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Effects(args)) => {
            let result = match args.command {
                cli::EffectsSubcommand::List { json } => effects::list(json).await,
                cli::EffectsSubcommand::Reconcile { id, verdict, note } => {
                    effects::reconcile(&id, &verdict, note.as_deref()).await
                }
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Artifacts(args)) => match artifacts::run(&args.path, args.json).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Trace(args)) => match trace::run(&args.thread_id, args.json).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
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
                    cli::ThreadsSubcommand::Export(a) => {
                        threads::export(&a.thread_id, &a.format, a.output.as_deref()).await
                    }
                    cli::ThreadsSubcommand::Import(a) => threads::import(&a.file).await,
                };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Sessions(args)) => {
            let result =
                match args
                    .command
                    .unwrap_or(cli::SessionsSubcommand::List(cli::SessionsListArgs {
                        json: false,
                    })) {
                    cli::SessionsSubcommand::List(a) => sessions::list(a.json).await,
                    cli::SessionsSubcommand::Messages(a) => sessions::messages(a.json).await,
                    cli::SessionsSubcommand::Mode(a) => sessions::mode(a.json).await,
                };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Context(args)) => {
            let result = match args.command {
                Some(cli::ContextSubcommand::List(a)) => {
                    context::list(&a.thread, a.limit, a.json).await
                }
                Some(cli::ContextSubcommand::Show(a)) => {
                    context::show(&a.thread, a.window, a.offset, a.limit, a.json).await
                }
                Some(cli::ContextSubcommand::Search(a)) => {
                    context::search(&a.thread, &a.query, a.limit, a.json).await
                }
                None => {
                    eprintln!("error: `phoenix context` needs a subcommand: list, show or search");
                    std::process::exit(2);
                }
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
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
                    report(error);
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
                    report(error);
                }
            }
        }
        Some(cli::Command::Harness(args)) => {
            let result = match args.command {
                cli::HarnessSubcommand::Run {
                    task,
                    substrate,
                    channel,
                    benchmark,
                    subset,
                    dataset_root,
                    k,
                    modes,
                    probes,
                    max_usd,
                    seed,
                    tag,
                    tasks,
                    base,
                    rubric,
                    model,
                    selector_model,
                    runs,
                    library,
                } => {
                    harness::run(
                        task,
                        harness::Overrides {
                            k,
                            modes,
                            probes: Some(probes),
                            max_usd,
                            seed,
                            tag,
                            only_tasks: None,
                            max_tasks: None,
                            runs,
                            library,
                            tasks,
                            base,
                            rubric,
                            model,
                            selector_model,
                            substrate,
                            channel,
                            benchmark,
                            subset,
                            dataset_root: Some(dataset_root),
                        },
                    )
                    .await
                }
                cli::HarnessSubcommand::Check {
                    tasks,
                    base,
                    substrate,
                    channel,
                    k,
                    modes,
                    runs,
                    library,
                } => {
                    harness::check(harness::Overrides {
                        k,
                        modes,
                        runs,
                        library,
                        tasks,
                        base,
                        substrate,
                        channel,
                        ..Default::default()
                    })
                    .await
                }
                cli::HarnessSubcommand::Demo {
                    task,
                    benchmark,
                    subset,
                    dataset_root,
                    k,
                    modes,
                    tasks,
                    base,
                    runs,
                    library,
                } => {
                    harness::demo(
                        task,
                        harness::Overrides {
                            k,
                            modes,
                            runs,
                            library,
                            tasks,
                            base,
                            benchmark,
                            subset,
                            dataset_root: Some(dataset_root),
                            ..Default::default()
                        },
                    )
                    .await
                }
                cli::HarnessSubcommand::Sweep {
                    substrate,
                    channel,
                    benchmark,
                    subset,
                    dataset_root,
                    k,
                    modes,
                    probes,
                    max_usd,
                    seed,
                    tag,
                    only_tasks,
                    max_tasks,
                    tasks,
                    base,
                    rubric,
                    model,
                    selector_model,
                    runs,
                    library,
                } => {
                    harness::sweep(harness::Overrides {
                        k,
                        modes,
                        probes: Some(probes),
                        max_usd,
                        seed,
                        tag,
                        only_tasks,
                        max_tasks,
                        runs,
                        library,
                        tasks,
                        base,
                        rubric,
                        model,
                        selector_model,
                        substrate,
                        channel,
                        benchmark,
                        subset,
                        dataset_root: Some(dataset_root),
                    })
                    .await
                }
                cli::HarnessSubcommand::Report {
                    tasks,
                    base,
                    bases,
                    runs,
                    library,
                } => {
                    harness::report(
                        bases,
                        harness::Overrides {
                            runs,
                            library,
                            tasks,
                            base,
                            ..Default::default()
                        },
                    )
                    .await
                }
                cli::HarnessSubcommand::Library {
                    domain,
                    mode,
                    library,
                } => {
                    harness::library(
                        domain,
                        mode,
                        harness::Overrides {
                            library,
                            ..Default::default()
                        },
                    )
                    .await
                }
                cli::HarnessSubcommand::Validate { base, tasks } => {
                    harness::validate(&harness::Overrides {
                        tasks,
                        base,
                        ..Default::default()
                    })
                }
                cli::HarnessSubcommand::Tasks {
                    benchmark,
                    subset,
                    dataset_root,
                    split,
                    split_file,
                } => harness::tasks(benchmark, subset, Some(dataset_root), split, split_file),
                cli::HarnessSubcommand::Config {
                    k,
                    modes,
                    runs,
                    library,
                } => harness::settings(&harness::Overrides {
                    k,
                    modes,
                    runs,
                    library,
                    ..Default::default()
                }),
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Skills(args)) => match skills::run(args) {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Memory(args)) => match memory::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Letta(args)) => match letta::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Learn(args)) => match learn::run(args) {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Automations(args)) => match automations::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Jobs(args)) => match jobs::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Service(args)) => match service::run(args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Tray(args)) => match tray::run(tray::Options {
            install: args.install,
            uninstall: args.uninstall,
            status: args.status,
            open: args.open,
            quiet: args.quiet,
        }) {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("error: {error:#}");
                std::process::exit(1);
            }
        },
        Some(cli::Command::Backup(args)) => match backup::run_backup(args.path).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Restore(args)) => {
            match backup::run_restore(args.path, args.activate).await {
                Ok(()) => Ok(()),
                Err(error) => {
                    report(error);
                }
            }
        }
        Some(cli::Command::Db(args)) => match db::run(args).await {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Insights(args)) => match insights::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Secrets(args)) => match secrets::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Audit(args)) => match audit::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Captures(args)) => match captures::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Onboard(args)) => match onboard::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Recipe(args)) => match recipe::run(args).await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
        Some(cli::Command::Acp {
            print_startup_config,
        }) => {
            if print_startup_config {
                match acp::startup_config() {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        report(error);
                    }
                }
            } else {
                match acp::run().await {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        report(error);
                    }
                }
            }
        }
        Some(cli::Command::Tui) => match commands::tui::run().await {
            Ok(()) => Ok(()),
            Err(error) => {
                report(error);
            }
        },
    }
}

fn init_tracing(cli: &cli::Cli) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "phoenix=info,tower_http=info".into());
    #[cfg(feature = "tokio-console")]
    {
        use tracing_subscriber::prelude::*;
        let filter = filter
            .add_directive("tokio=trace".parse().expect("static tracing directive"))
            .expect("valid Tokio tracing directive")
            .add_directive("runtime=trace".parse().expect("static tracing directive"))
            .expect("valid runtime tracing directive");
        let console_layer = console_subscriber::ConsoleLayer::builder()
            .with_default_env()
            .spawn();
        match &cli.command {
            Some(cli::Command::Service(_)) => {
                tracing_subscriber::registry()
                    .with(filter)
                    .with(console_layer)
                    .with(
                        tracing_subscriber::fmt::layer()
                            .with_writer(service::TeeWriter::with_file(&supervisor_log_path())),
                    )
                    .init();
            }
            _ => {
                tracing_subscriber::registry()
                    .with(filter)
                    .with(console_layer)
                    .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
                    .init();
            }
        }
        return;
    }
    #[cfg(not(feature = "tokio-console"))]
    match &cli.command {
        Some(cli::Command::Service(_)) => {
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(service::TeeWriter::with_file(&supervisor_log_path()))
                .init();
        }
        Some(cli::Command::AppServer(_)) => {
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(std::io::stderr)
                .init();
        }
        // Non-service commands write machine-readable payloads (for example
        // `--json`) to stdout. Tracing is diagnostic and must never contaminate
        // that stream. There are many per-subcommand `--json` flags this
        // function cannot enumerate, so send all non-service tracing to stderr
        // rather than trying to guess which command is in JSON mode. The
        // service branch above keeps its rotating-file + stdout behaviour.
        _ => {
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(std::io::stderr)
                .init();
        }
    }
}

fn supervisor_log_path() -> std::path::PathBuf {
    let home = phoenix_supervisor::state::state_home();
    home.join("logs").join("supervisor.log")
}

fn print_completion(args: &cli::CompletionArgs) {
    let mut command = cli::Cli::command();
    clap_complete::generate(args.shell, &mut command, "phoenix", &mut std::io::stdout());
}
