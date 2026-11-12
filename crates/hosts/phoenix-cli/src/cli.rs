//! Command-line surface for the `phoenix` binary.
//!
//! The command tree mirrors the Codex CLI where a Phoenix equivalent exists: `exec` is the
//! non-interactive entry point, and flags that Phoenix cannot honor yet fail loudly instead of
//! being silently ignored. Shared exec flags are `global` so they may appear before or after an
//! `exec` subcommand, matching Codex's argument handling.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Parse a permission mode name from the command line.
///
/// The names are the ones the modes are known by everywhere else, so a mode written on
/// the command line, in a settings file and in the API is the same word everywhere.
fn parse_permission_mode(value: &str) -> Result<phoenix_security::trust::SessionMode, String> {
    phoenix_security::trust::SessionMode::parse(value).ok_or_else(|| {
        format!(
            "`{value}` is not a permission mode; use one of: {}",
            phoenix_security::trust::SessionMode::all()
                .iter()
                .map(|mode| mode.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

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
    /// Apply a task's persisted turn diff to this repository.
    Apply(ApplyArgs),
    /// List implemented capability flags.
    Features(FeaturesArgs),
    /// Probe every surface — CLI, API, and the live service — and report what actually works.
    Capabilities(CapabilitiesArgs),
    /// List every crate in the workspace: its role, its status and who owns its concern.
    Crates(CratesArgs),
    /// The bot fleet: the roster, one bot, its health, its capabilities, its inbox.
    Bots(BotsArgs),
    /// Diagnose the local environment, configuration, database, and workspace roots.
    Doctor(DoctorArgs),
    /// Generate a shell completion script.
    Completion(CompletionArgs),
    /// Execpolicy tooling: check `.rules` files against a command without running a turn.
    #[command(hide = true)]
    Execpolicy(ExecpolicyArgs),
    /// Run and inspect the OS-enforced process sandbox.
    Sandbox(SandboxArgs),
    /// Store a provider API key in the local credential store.
    Login(LoginArgs),
    /// Remove a stored provider API key from the local credential store.
    Logout(LogoutArgs),
    /// Inspect the configured model catalog.
    Models(ModelsArgs),
    /// Inspect the linked plugin catalog.
    Plugins(PluginsArgs),
    /// Inspect and call Model Context Protocol servers.
    Mcp(McpArgs),
    /// Read and post inter-agent board messages.
    Board(BoardArgs),
    /// Work the kanban board over goals and tasks.
    Kanban(KanbanArgs),
    /// Report workspace changes as they happen.
    Watch(WatchArgs),
    /// Line up the next instruction for a thread.
    Queue(QueueArgs),
    /// Run the JSON-RPC app server over stdio.
    AppServer(AppServerArgs),
    /// Replay persisted rollout events for a thread.
    Trace(TraceArgs),
    /// Read the lineage of a file an agent produced.
    Artifacts(ArtifactsArgs),
    /// Read the side-effect journal and reconcile what it cannot explain.
    Effects(EffectsArgs),
    /// Raise, release and read the global pause sentinel.
    Estop(EstopArgs),
    /// Read the repair queue and classify a failure.
    Repair(RepairArgs),
    /// Show the failure taxonomy: the class of a failure and the rule that produced it.
    Failures(FailuresArgs),
    /// Inspect persisted threads.
    Threads(ThreadsArgs),
    /// Inspect the sessions this runtime can reach, and the notes between them.
    Sessions(SessionsArgs),
    /// Inspect the context window archive: the windows a conversation has been through.
    Context(ContextArgs),
    /// Manage git worktrees for isolated runs.
    Worktree(WorktreeArgs),
    /// Take, inspect and restore git shadow checkpoints.
    Checkpoint(CheckpointArgs),
    /// Manage Phoenix accounts, sessions and personal access tokens.
    Auth(AuthArgs),
    /// Run and inspect self-evolution jobs.
    Evolution(EvolutionArgs),
    /// Run and inspect the recursive agent harnessing loop.
    Harness(HarnessArgs),
    /// Inspect and maintain the self-improving skill library.
    Skills(SkillsArgs),
    /// Review background-learned memory proposals.
    Memory(MemoryArgs),
    /// Inspect the stateful-agent layer: memory blocks, the memory filesystem,
    /// subagents, custom commands, transcript search, dreaming and mods.
    Letta(LettaArgs),
    /// Back up the whole local database.
    Backup(DatabaseBackupArgs),
    /// Restore the whole local database from a backup.
    Restore(DatabaseRestoreArgs),
    /// Manage scheduled automations.
    #[command(visible_alias = "cron")]
    Automations(AutomationsArgs),
    /// Inspect the recorded provider traffic.
    Captures(CapturesArgs),
    /// Read the durable audit stream.
    Audit(AuditArgs),
    /// Manage credential plans.
    Secrets(SecretsArgs),
    /// Detect the AI access this machine already has and write a working configuration.
    Onboard(OnboardArgs),
    /// Inspect, validate, render and run declarative recipes.
    #[command(visible_alias = "recipes")]
    Recipe(RecipeArgs),
    /// Inspect the learning loop: the curator, the skill ledger and the learning graph.
    Learn(LearnArgs),
    /// Manage the scheduled jobs that run unattended.
    Jobs(JobsArgs),
    /// Summarise provider usage: tokens, cost, cache hits, latency and failures.
    Insights(InsightsArgs),
    /// Speak the Agent Client Protocol over stdio, for editor integrations.
    Acp {
        /// Print the startup configuration and exit.
        #[arg(long)]
        print_startup_config: bool,
    },
    /// Run the lightweight terminal interface.
    Tui,
    /// Run and manage the always-on service that keeps Phoenix alive.
    #[command(visible_alias = "svc")]
    Service(ServiceArgs),
    /// Show the Phoenix notification-area icon; register it to start with Windows.
    Tray(TrayArgs),
}

/// Arguments for `phoenix tray`.
#[derive(Debug, Args)]
pub struct TrayArgs {
    /// Register the tray to start automatically when you sign in.
    #[arg(long)]
    pub install: bool,
    /// Remove the automatic startup registration.
    #[arg(long)]
    pub uninstall: bool,
    /// Print the registration, the icon state and the server health, then exit.
    #[arg(long)]
    pub status: bool,
    /// Open the web UI instead of starting the tray.
    #[arg(long)]
    pub open: bool,
    /// Do not print the launch banner.
    #[arg(long)]
    pub quiet: bool,
}

/// Arguments for `phoenix service`.
#[derive(Debug, Args)]
pub struct ServiceArgs {
    #[command(subcommand)]
    pub command: ServiceSubcommand,
}

/// The `phoenix service` subcommands.
#[derive(Debug, Subcommand)]
pub enum ServiceSubcommand {
    /// Run the supervisor in the foreground.
    ///
    /// This is what the operating system runs. It owns the Phoenix server: it starts
    /// it, watches it, restarts it when it fails, and stops it when it is asked to.
    Run {
        /// Never restart the server, whatever the configuration says.
        #[arg(long)]
        no_restart: bool,
    },
    /// Register the service so it starts by itself.
    Install {
        /// Register for the machine rather than for the current user.
        #[arg(long)]
        system: bool,
        /// Register the service but do not start it.
        #[arg(long)]
        no_start: bool,
        /// Print the registration instead of writing it.
        #[arg(long)]
        print_only: bool,
        /// Also register the notification-area tray to start at login.
        #[arg(long)]
        with_tray: bool,
    },
    /// Remove the registration.
    Uninstall {
        /// Remove the machine-wide registration.
        #[arg(long)]
        system: bool,
        /// Also remove the tray's login registration.
        #[arg(long)]
        with_tray: bool,
    },
    /// Start the service.
    Start,
    /// Stop the service.
    Stop,
    /// Stop the service and start it again.
    Restart,
    /// Report what the service is doing.
    Status {
        /// Print the raw JSON instead of a report.
        #[arg(long)]
        json: bool,
    },
    /// Print the service logs.
    Logs {
        /// How many lines of each file to print.
        #[arg(long, default_value_t = 50)]
        lines: usize,
    },
    /// Probe the running server and report whether it is healthy.
    Health,
    /// Run one watchdog pass: restart the supervisor or the tray if it died.
    ///
    /// This is what the periodic watchdog task runs. It stands down while a stop
    /// request is on file, so a sanctioned stop is never repaired.
    Ensure,
}

/// Arguments for `phoenix recipe`.
#[derive(Debug, Args)]
pub struct RecipeArgs {
    #[command(subcommand)]
    pub command: RecipeSubcommand,
}

/// The `phoenix recipe` subcommands.
#[derive(Debug, Subcommand)]
pub enum RecipeSubcommand {
    /// List the recipes the search path finds.
    List {
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Show one recipe: its parameters, its sub-recipes and its validation report.
    Show {
        /// The recipe name, or a path to a recipe file.
        name: String,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Validate one recipe and report the problems.
    Validate {
        /// The recipe name, or a path to a recipe file.
        name: String,
    },
    /// Render a recipe with its parameters resolved.
    Render {
        /// The recipe name, or a path to a recipe file.
        name: String,
        /// Parameters, as `key=value`.
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        /// Print the raw JSON instead of YAML.
        #[arg(long)]
        json: bool,
    },
    /// Compile a recipe into its plan graph.
    Plan {
        /// The recipe name, or a path to a recipe file.
        name: String,
        /// Parameters, as `key=value`.
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Run a recipe: every step runs as a real agent turn.
    Run {
        /// The recipe name, or a path to a recipe file.
        name: String,
        /// Parameters, as `key=value`.
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        /// Print the raw JSON instead of a report.
        #[arg(long)]
        json: bool,
        /// The thread to run in. A new thread is created when this is omitted.
        #[arg(long)]
        thread: Option<String>,
    },
    /// Resume an interrupted recipe run.
    Resume {
        /// The run id.
        run_id: String,
        /// Print the raw JSON instead of a report.
        #[arg(long)]
        json: bool,
    },
    /// List the recorded recipe runs.
    Runs {
        /// The thread whose runs to list.
        #[arg(long)]
        thread: Option<String>,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Create a new recipe file.
    Create {
        /// The recipe's title.
        title: String,
        /// What the recipe does.
        #[arg(long)]
        description: Option<String>,
        /// The directory to write the file into. Defaults to `.phoenix/recipes`.
        #[arg(long)]
        directory: Option<String>,
    },
}

/// Arguments for `phoenix acp`.
#[derive(Debug, Args)]
pub struct AcpArgs {}

/// Arguments for `phoenix secrets`.
#[derive(Debug, Args)]
pub struct SecretsArgs {
    #[command(subcommand)]
    pub command: SecretsSubcommand,
}

/// The `phoenix secrets` subcommands.
#[derive(Debug, Subcommand)]
pub enum SecretsSubcommand {
    /// Check a plan and report what it would change.
    Validate {
        /// The plan file.
        path: PathBuf,
    },
    /// Apply a plan.
    Apply {
        /// The plan file.
        path: PathBuf,
        /// Remove the plaintext from the file the credential came from.
        #[arg(long)]
        scrub: bool,
        /// Check the plan and report what it would change, without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Write a plan that stores one provider key in the local credential store.
    Plan {
        /// The provider id.
        provider: String,
        /// The environment variable the key comes from.
        #[arg(long)]
        from_env: String,
        /// The plan file to write.
        #[arg(long, default_value = "phoenix-secrets.plan.json")]
        output: PathBuf,
    },
}

/// Arguments for `phoenix audit`.
#[derive(Debug, Args)]
pub struct AuditArgs {
    #[command(subcommand)]
    pub command: AuditSubcommand,
}

/// The `phoenix audit` subcommands.
#[derive(Debug, Subcommand)]
pub enum AuditSubcommand {
    /// List the recorded events, newest first.
    List {
        /// The largest number of events to show.
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Only the events of this kind: agent_run, tool_action or message.
        #[arg(long)]
        kind: Option<String>,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Show one recorded event.
    Show {
        /// The event id.
        id: String,
    },
}

/// Arguments for `phoenix captures`.
#[derive(Debug, Args)]
pub struct CapturesArgs {
    #[command(subcommand)]
    pub command: CapturesSubcommand,
}

/// The `phoenix captures` subcommands.
#[derive(Debug, Subcommand)]
pub enum CapturesSubcommand {
    /// List the recorded exchanges.
    List {
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Show one recorded exchange.
    Show {
        /// The capture id.
        id: String,
    },
    /// Report which transport seams are recorded.
    Coverage,
    /// Delete every recorded exchange.
    Clear,
}

/// Arguments for `phoenix automations`.
#[derive(Debug, Args)]
pub struct AutomationsArgs {
    #[command(subcommand)]
    pub command: AutomationsSubcommand,
}

/// The `phoenix automations` subcommands.
#[derive(Debug, Subcommand)]
pub enum AutomationsSubcommand {
    /// List the scheduled automations.
    List {
        /// Include disabled automations.
        #[arg(long)]
        all: bool,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Create a scheduled automation.
    Add(AutomationAddArgs),
    /// Show one automation.
    Show {
        /// The automation id.
        id: String,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Enable a disabled automation.
    Enable {
        /// The automation id.
        id: String,
    },
    /// Disable an automation without deleting it.
    Disable {
        /// The automation id.
        id: String,
    },
    /// Delete an automation and its run history.
    Remove {
        /// The automation id.
        id: String,
    },
    /// Run an automation now, regardless of its schedule.
    Run {
        /// The automation id.
        id: String,
    },
    /// Show the recorded runs of an automation.
    Runs {
        /// The automation id.
        id: String,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
}

/// Arguments for `phoenix automations add`.
#[derive(Debug, Args)]
#[command(group = clap::ArgGroup::new("schedule").required(true).multiple(false))]
#[command(group = clap::ArgGroup::new("payload").required(true).multiple(false))]
pub struct AutomationAddArgs {
    /// The operator-facing name.
    #[arg(long)]
    pub name: String,
    /// A cron expression, evaluated in UTC.
    #[arg(long, group = "schedule")]
    pub cron: Option<String>,
    /// A one-shot timestamp, RFC 3339, or a relative duration such as `20m`.
    #[arg(long, group = "schedule")]
    pub at: Option<String>,
    /// A fixed interval such as `10m`, `1h` or `1d`.
    #[arg(long, group = "schedule")]
    pub every: Option<String>,
    /// The text of a system event.
    #[arg(long, group = "payload")]
    pub system_event: Option<String>,
    /// The prompt of a model-backed turn.
    #[arg(long, group = "payload")]
    pub message: Option<String>,
    /// A command to run, as separate argv entries.
    #[arg(long, num_args = 1.., group = "payload")]
    pub command: Vec<String>,
    /// Where the work happens: `main`, `isolated` or `custom`.
    #[arg(long, default_value = "isolated")]
    pub session: String,
    /// The thread a `main` or `custom` automation is bound to.
    #[arg(long)]
    pub thread: Option<String>,
    /// The tools the automation may use.
    #[arg(long, value_delimiter = ',')]
    pub tools: Vec<String>,
    /// The model override for a model-backed turn.
    #[arg(long)]
    pub model: Option<String>,
    /// Keep a one-shot automation after a successful run.
    #[arg(long)]
    pub keep_after_run: bool,
}

/// Arguments for `phoenix onboard`.
#[derive(Debug, Args)]
pub struct OnboardArgs {
    /// Write the configuration even when a configuration already exists.
    #[arg(long)]
    pub force: bool,
    /// Only report what was found; do not write a configuration.
    #[arg(long)]
    pub dry_run: bool,
    /// The configuration file to write.
    #[arg(long, default_value = "phoenix.toml")]
    pub output: PathBuf,
    /// Skip the live verification of the chosen model.
    #[arg(long)]
    pub no_verify: bool,
    /// Walk through the setup one question at a time.
    #[arg(long)]
    pub wizard: bool,
}

/// Arguments for `phoenix harness`.
#[derive(Debug, Args)]
pub struct HarnessArgs {
    #[command(subcommand)]
    pub command: HarnessSubcommand,
}

/// The `phoenix harness` subcommands.
#[derive(Debug, Subcommand)]
pub enum HarnessSubcommand {
    /// Run the harnessing loop over one task.
    Run {
        /// The task id. The first task of the stream is used when omitted.
        #[arg(long)]
        task: Option<String>,
        /// The solver substrate: `phoenix`, `oc` (OpenCode) or `cx` (Codex).
        #[arg(long)]
        substrate: Option<String>,
        /// The improving-session channel: `phoenix`, `claude_cli` or `opencode`.
        #[arg(long)]
        channel: Option<String>,
        /// A benchmark to run instead of the task file: `jb`, `lab` or `wb`.
        #[arg(long)]
        benchmark: Option<String>,
        /// The WorkBuddy subset: `office`, `web` or `code`.
        #[arg(long)]
        subset: Option<String>,
        /// Where the dataset repositories live.
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        /// The width or the depth of the recursion.
        #[arg(long)]
        k: Option<usize>,
        /// The recursion modes: `agg` (parallel) and `seq` (sequential).
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        /// How many replicates each candidate and final is rolled. One is the published
        /// budget; more separate a good edit from a lucky rollout.
        #[arg(long, default_value_t = 1)]
        probes: usize,
        /// The spend ceiling of one task, in dollars. Phases stop when the ledger reaches it.
        #[arg(long)]
        max_usd: Option<f64>,
        /// The seed that fixes the task-stream order.
        #[arg(long)]
        seed: Option<i64>,
        /// A tag that separates this run's namespace.
        #[arg(long)]
        tag: Option<String>,
        /// The task file.
        #[arg(long)]
        tasks: Option<String>,
        /// The base harness directory.
        #[arg(long)]
        base: Option<String>,
        /// A rubric file that scores the deliverables.
        #[arg(long)]
        rubric: Option<String>,
        /// The model that proposes the harness edits.
        #[arg(long)]
        model: Option<String>,
        /// The model that picks the final output and reflects, when it differs from the
        /// proposer's. The same model serves both roles when omitted.
        #[arg(long)]
        selector_model: Option<String>,
        /// Where the runs are written.
        #[arg(long)]
        runs: Option<String>,
        /// Where the per-domain libraries are written.
        #[arg(long)]
        library: Option<String>,
    },
    /// Check the run before any money is spent.
    Check {
        /// The task file.
        #[arg(long)]
        tasks: Option<String>,
        /// The base harness directory.
        #[arg(long)]
        base: Option<String>,
        /// The solver substrate: `phoenix`, `oc` (OpenCode) or `cx` (Codex).
        #[arg(long)]
        substrate: Option<String>,
        /// The improving-session channel: `phoenix`, `claude_cli` or `opencode`.
        #[arg(long)]
        channel: Option<String>,
        /// The width or the depth of the recursion.
        #[arg(long)]
        k: Option<usize>,
        /// The recursion modes: `agg` (parallel) and `seq` (sequential).
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        /// Where the runs are written.
        #[arg(long)]
        runs: Option<String>,
        /// Where the per-domain libraries are written.
        #[arg(long)]
        library: Option<String>,
    },
    /// Run the whole loop with no model and no network.
    ///
    /// The demo exercises the real wiring against a simulated rollout. It costs nothing.
    Demo {
        /// The task id. The first task of the file is used when omitted.
        #[arg(long)]
        task: Option<String>,
        /// A benchmark to run instead of the task file: `jb`, `lab` or `wb`.
        #[arg(long)]
        benchmark: Option<String>,
        /// The WorkBuddy subset: `office`, `web` or `code`.
        #[arg(long)]
        subset: Option<String>,
        /// Where the dataset repositories live.
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        /// The width or the depth of the recursion.
        #[arg(long)]
        k: Option<usize>,
        /// The recursion modes: `agg` (parallel) and `seq` (sequential).
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        /// The task file.
        #[arg(long)]
        tasks: Option<String>,
        /// The base harness directory.
        #[arg(long)]
        base: Option<String>,
        /// Where the runs are written.
        #[arg(long)]
        runs: Option<String>,
        /// Where the per-domain libraries are written.
        #[arg(long)]
        library: Option<String>,
    },
    /// Run the harnessing loop over the whole task stream.
    Sweep {
        /// The solver substrate: `phoenix`, `oc` (OpenCode) or `cx` (Codex).
        #[arg(long)]
        substrate: Option<String>,
        /// The improving-session channel: `phoenix`, `claude_cli` or `opencode`.
        #[arg(long)]
        channel: Option<String>,
        /// A benchmark to run instead of the task file: `jb`, `lab` or `wb`.
        #[arg(long)]
        benchmark: Option<String>,
        /// The WorkBuddy subset: `office`, `web` or `code`.
        #[arg(long)]
        subset: Option<String>,
        /// Where the dataset repositories live.
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        /// The width or the depth of the recursion.
        #[arg(long)]
        k: Option<usize>,
        /// The recursion modes: `agg` (parallel) and `seq` (sequential).
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        /// How many replicates each candidate and final is rolled.
        #[arg(long, default_value_t = 1)]
        probes: usize,
        /// The spend ceiling of one task, in dollars.
        #[arg(long)]
        max_usd: Option<f64>,
        /// The seed that fixes the task-stream order.
        #[arg(long)]
        seed: Option<i64>,
        /// A tag that separates this run's namespace.
        #[arg(long)]
        tag: Option<String>,
        /// The only tasks to run.
        #[arg(long, value_delimiter = ',')]
        only_tasks: Option<Vec<String>>,
        /// The largest number of tasks to run per domain.
        #[arg(long)]
        max_tasks: Option<usize>,
        /// The task file.
        #[arg(long)]
        tasks: Option<String>,
        /// The base harness directory.
        #[arg(long)]
        base: Option<String>,
        /// A rubric file that scores the deliverables.
        #[arg(long)]
        rubric: Option<String>,
        /// The model that proposes the harness edits.
        #[arg(long)]
        model: Option<String>,
        /// The model that picks the final output and reflects, when it differs from the
        /// proposer's. The same model serves both roles when omitted.
        #[arg(long)]
        selector_model: Option<String>,
        /// Where the runs are written.
        #[arg(long)]
        runs: Option<String>,
        /// Where the per-domain libraries are written.
        #[arg(long)]
        library: Option<String>,
    },
    /// Judge the recorded selections and print the summary.
    Report {
        /// The task file.
        #[arg(long)]
        tasks: Option<String>,
        /// The base harness directory.
        #[arg(long)]
        base: Option<String>,
        /// Also judge the base rollouts, into `base_judged.json`, so the adapted finals can
        /// be compared against the harness they started from.
        #[arg(long, default_value_t = false)]
        bases: bool,
        /// Where the runs are written.
        #[arg(long)]
        runs: Option<String>,
        /// Where the per-domain libraries are written.
        #[arg(long)]
        library: Option<String>,
    },
    /// Show the experience library of one domain.
    Library {
        /// The domain.
        #[arg(long)]
        domain: String,
        /// The recursion mode.
        #[arg(long, default_value = "agg")]
        mode: String,
        /// Where the per-domain libraries are written.
        #[arg(long)]
        library: Option<String>,
    },
    /// Validate a harness tree against the surface.
    Validate {
        /// The harness directory. The configured base harness is used when omitted.
        #[arg(long)]
        base: Option<String>,
        /// The task file.
        #[arg(long)]
        tasks: Option<String>,
    },
    /// List the tasks of a benchmark, with their domains.
    Tasks {
        /// The benchmark: `jb`, `lab` or `wb`.
        #[arg(long, default_value = "jb")]
        benchmark: String,
        /// The WorkBuddy subset: `office`, `web` or `code`.
        #[arg(long)]
        subset: Option<String>,
        /// Where the dataset repositories live.
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        /// The split: `all`, `train` or `test`.
        #[arg(long, default_value = "all")]
        split: String,
        /// The split file, for a train/test split.
        #[arg(long)]
        split_file: Option<String>,
    },
    /// Show the configured harnessing settings.
    Config {
        /// The width or the depth of the recursion.
        #[arg(long)]
        k: Option<usize>,
        /// The recursion modes.
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        /// Where the runs are written.
        #[arg(long)]
        runs: Option<String>,
        /// Where the per-domain libraries are written.
        #[arg(long)]
        library: Option<String>,
    },
}

/// Arguments for `phoenix evolution`.
#[derive(Debug, Args)]
pub struct EvolutionArgs {
    #[command(subcommand)]
    pub command: EvolutionSubcommand,
}

/// The `phoenix evolution` subcommands.
#[derive(Debug, Subcommand)]
pub enum EvolutionSubcommand {
    /// List the evolution experiments.
    List {
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Show one experiment.
    Show {
        /// The experiment's id.
        experiment_id: String,
    },
    /// Show an experiment's candidates.
    Candidates {
        /// The experiment's id.
        experiment_id: String,
    },
    /// Start an evolution run.
    Start {
        /// What to optimise: `skill`, `prompt` or `tool_description`.
        #[arg(long, default_value = "skill")]
        kind: String,
        /// The artifact's name, such as a skill's name.
        #[arg(long)]
        name: String,
        /// Where the evaluation examples come from: `synthetic` or `golden`.
        #[arg(long)]
        dataset_source: Option<String>,
        /// A JSON file of golden evaluation examples.
        #[arg(long)]
        dataset: Option<String>,
        /// How many iterations to run.
        #[arg(long)]
        iterations: Option<usize>,
        /// How many candidates to generate per iteration.
        #[arg(long)]
        population_size: Option<usize>,
        /// The current text of a prompt or tool-description target.
        #[arg(long)]
        baseline: Option<String>,
    },
    /// Approve a candidate.
    Approve {
        /// The experiment's id.
        experiment_id: String,
        /// The candidate to approve. The best candidate is used when omitted.
        #[arg(long)]
        candidate_id: Option<String>,
        /// A note recorded with the decision.
        #[arg(long)]
        reason: Option<String>,
    },
    /// Promote an approved candidate.
    Promote {
        /// The experiment's id.
        experiment_id: String,
        /// The candidate to promote. The approved candidate is used when omitted.
        #[arg(long)]
        candidate_id: Option<String>,
        /// A note recorded with the decision.
        #[arg(long)]
        reason: Option<String>,
    },
    /// Restore a previous version of a target.
    Rollback {
        /// The experiment's id.
        experiment_id: String,
        /// The version to restore. The previous version is used when omitted.
        #[arg(long)]
        version: Option<i64>,
        /// A note recorded with the decision.
        #[arg(long)]
        reason: Option<String>,
    },
    /// Export an experiment's JSON report.
    Report {
        /// The experiment's id.
        experiment_id: String,
    },
    /// Show the configured bounds.
    Config,
    /// List the artifacts that can be optimised.
    Targets,
}

/// Arguments for `phoenix auth`.
#[derive(Debug, Args)]
pub struct AuthArgs {
    #[command(subcommand)]
    pub command: AuthSubcommand,
    /// Account email. Read from the terminal when omitted.
    #[arg(long, global = true)]
    pub email: Option<String>,
    /// Account password. Read from the terminal when omitted.
    #[arg(long, global = true)]
    pub password: Option<String>,
    /// Display name for a newly created account.
    #[arg(long, global = true)]
    pub display_name: Option<String>,
}

/// The `phoenix auth` subcommands.
#[derive(Debug, Subcommand)]
pub enum AuthSubcommand {
    /// Show the authentication state and the registered accounts.
    Status,
    /// Create the first owner account.
    Init,
    /// Sign in and store the session locally.
    Login,
    /// Revoke the stored session and sign out.
    Logout,
    /// Issue a personal access token for the signed-in account.
    Token(AuthTokenArgs),
    /// List the signed-in account's personal access tokens.
    Tokens,
    /// Revoke a personal access token.
    Revoke(AuthRevokeArgs),
    /// Show the signed-in account.
    Whoami,
}

/// Arguments for `phoenix auth token`.
#[derive(Debug, Args)]
pub struct AuthTokenArgs {
    /// A label for the token.
    #[arg(long)]
    pub name: Option<String>,
    /// Restrict the token to a permission scope, e.g. `threads:read`.
    #[arg(long = "scope")]
    pub scope: Vec<String>,
    /// Expire the token after this many days.
    #[arg(long)]
    pub expires_in_days: Option<i64>,
}

/// Arguments for `phoenix auth revoke`.
#[derive(Debug, Args)]
pub struct AuthRevokeArgs {
    /// The token identifier to revoke.
    #[arg(value_name = "TOKEN_ID")]
    pub token_id: String,
}

#[derive(Debug, Args)]
pub struct SkillsArgs {
    #[command(subcommand)]
    pub command: SkillsSubcommand,
    /// Include this workspace's .phoenix/skills directory alongside user skills.
    #[arg(long)]
    pub workspace: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct MemoryArgs {
    #[command(subcommand)]
    pub command: MemorySubcommand,
}

#[derive(Debug, Subcommand)]
pub enum MemorySubcommand {
    /// Work directly with the configured local SurrealDB memory repository.
    /// This command does not open or mutate the SQLite migration source.
    Surreal(SurrealMemoryArgs),
    /// List memory proposals waiting for approval.
    Pending,
    /// Approve a proposal and make it available to memory retrieval.
    Approve(MemoryProposalArgs),
    /// Reject a pending proposal.
    Reject(MemoryProposalArgs),
    /// List the live memory records of a scope.
    List(MemoryListArgs),
    /// Search the memories with hybrid retrieval.
    Recall(MemoryRecallArgs),
    /// Print the memory taxonomy: every type Phoenix supports and its policy.
    Types,
    /// Print the live record count of every memory type in a scope.
    Overview(MemoryScopeArgs),
    /// Record or read user preferences.
    #[command(subcommand)]
    Preferences(MemoryPreferenceSubcommand),
    /// Print the knowledge-graph edges of a record.
    Graph(MemoryIdArgs),
    /// Print the detected contradictions in a scope.
    Conflicts(MemoryScopeArgs),
    /// Resolve a contradiction by keeping one record and refuting the other.
    ResolveConflict(MemoryResolveArgs),
    /// Run one consolidation pass over a scope.
    Consolidate(MemoryScopeArgs),
    /// Export the memory of a scope as JSON, for backup or migration.
    Export(MemoryScopeArgs),
    /// Import memory records from a JSON export.
    Import(MemoryImportArgs),
    /// Write a checksummed backup of a scope to a file.
    Backup(MemoryBackupArgs),
    /// Restore a scope from a checksummed backup file.
    Restore(MemoryRestoreArgs),
    /// Measure the retrieval quality, latency and storage cost of the memory store.
    Benchmark(MemoryBenchmarkArgs),
    /// Record that a memory was used, which resets its decay.
    Reinforce(MemoryIdArgs),
    /// Record the outcome of following a procedure.
    Outcome(MemoryOutcomeArgs),
    /// Compress a thread's turns into a summary memory.
    Summarize(MemorySummarizeArgs),
    /// Show how much of each memory's salience has faded.
    Decay(MemoryScopeArgs),
    /// Report the health of the memory subsystem: what it captured, what it forgot and
    /// what is broken.
    Health(MemoryScopeArgs),
    /// Plan a consolidation and review it before anything is changed.
    Plan(MemoryScopeArgs),
    /// List the consolidation proposals waiting for a decision.
    Proposals(MemoryScopeArgs),
    /// Apply or refuse a consolidation proposal.
    Decide(MemoryDecideArgs),
    /// Run the dreaming pass: discover the relations the memory already implies.
    Dream(MemoryScopeArgs),
    /// Report what the agents in a shared scope agree on, and where they differ.
    Consensus(MemoryScopeArgs),
    /// Read or record what the agent believes.
    #[command(subcommand)]
    Belief(MemoryBeliefSubcommand),
    /// Read or record what worked, with the evidence behind it.
    #[command(subcommand)]
    Experience(MemoryExperienceSubcommand),
    /// Run one repair pass over the memory store.
    Repair(MemoryScopeArgs),
}

#[derive(Debug, Args)]
pub struct SurrealMemoryArgs {
    #[command(subcommand)]
    pub command: SurrealMemorySubcommand,
}

#[derive(Debug, Subcommand)]
pub enum SurrealMemorySubcommand {
    /// Check the configured SurrealDB connection and applied schema marker.
    Status,
    /// List active memories for an owner and scope.
    List {
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "workspace")]
        scope: String,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Add a local memory and a deterministic local embedding.
    Write {
        content: String,
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "workspace")]
        scope: String,
        #[arg(long, default_value = "semantic")]
        memory_type: String,
        #[arg(long)]
        summary: Option<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
    /// Run a local hybrid recall and record an auditable retrieval trace.
    Recall {
        query: String,
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "workspace")]
        scope: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Forget one owner's memory and its derived vector and graph edges.
    Forget {
        record_id: String,
        #[arg(long)]
        owner: String,
    },
    /// Walk one bounded, owner- and scope-scoped graph hop.
    Graph {
        record_id: String,
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "workspace")]
        scope: String,
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
}

/// Arguments for `phoenix letta`.
#[derive(Debug, Args)]
pub struct LettaArgs {
    #[command(subcommand)]
    pub command: LettaSubcommand,
}

/// The subcommands of `phoenix letta`.
#[derive(Debug, Subcommand)]
pub enum LettaSubcommand {
    /// Report the state of the stateful-agent layer.
    Status,
    /// List the memory blocks of a scope.
    Blocks(LettaScopeArgs),
    /// Read one memory block.
    Block(LettaLabelArgs),
    /// Write a memory block. The operator's write: it may set the rules too.
    Set(LettaSetArgs),
    /// Print the revision history of a memory block.
    Revisions(LettaLabelArgs),
    /// Print the memory filesystem.
    Memfs(LettaScopeArgs),
    /// Project the memory blocks into the memory filesystem and commit the change.
    Sync(LettaScopeArgs),
    /// Print the commit history of the memory repository.
    Commits(LettaScopeArgs),
    /// Print the subagents this installation can use.
    Subagents,
    /// Print the custom commands this installation can use.
    Commands,
    /// Expand a custom command and print the prompt it produces.
    Expand(LettaExpandArgs),
    /// Search the transcript of every conversation.
    Search(LettaSearchArgs),
    /// Start a dreaming pass.
    Dream(LettaScopeArgs),
    /// Print the memory proposals a dream produced.
    Proposals(LettaScopeArgs),
    /// Apply or refuse a memory proposal.
    Decide(LettaDecideArgs),
    /// Print the mod registry.
    Mods,
}

/// The scope an operation works in.
#[derive(Debug, Args)]
pub struct LettaScopeArgs {
    /// The scope to work in.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The memory block an operation names.
#[derive(Debug, Args)]
pub struct LettaLabelArgs {
    /// The block's label.
    pub label: String,
    /// The scope the block lives in.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The write of a memory block.
#[derive(Debug, Args)]
pub struct LettaSetArgs {
    /// The block's label.
    pub label: String,
    /// The block's text.
    pub value: String,
    /// What the block is for.
    #[arg(long)]
    pub description: Option<String>,
    /// The block's character limit.
    #[arg(long)]
    pub limit: Option<usize>,
    /// Whether the block belongs to the operator and the agent may not write it.
    #[arg(long)]
    pub read_only: bool,
    /// The scope the block lives in.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The expansion of a custom command.
#[derive(Debug, Args)]
pub struct LettaExpandArgs {
    /// The command's name.
    pub name: String,
    /// The arguments to substitute.
    #[arg(trailing_var_arg = true)]
    pub arguments: Vec<String>,
}

/// A transcript search.
#[derive(Debug, Args)]
pub struct LettaSearchArgs {
    /// What to search for.
    pub query: String,
    /// Which halves to run: `lexical`, `vector` or `hybrid`.
    #[arg(long, default_value = "lexical")]
    pub mode: String,
    /// The most results to return.
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    /// The scope to search in.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The decision on a memory proposal.
#[derive(Debug, Args)]
pub struct LettaDecideArgs {
    /// The proposal's identifier.
    pub id: String,
    /// The decision: `applied` or `rejected`.
    pub decision: String,
    /// The scope the proposal lives in.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The arguments of a database backup or restore.
#[derive(Debug, Args)]
pub struct DatabaseBackupArgs {
    /// The file to write the backup to. The snapshot is written next to it.
    pub path: String,
}

/// The arguments of a database restore.
#[derive(Debug, Args)]
pub struct DatabaseRestoreArgs {
    /// The backup to restore. The manifest is read next to it.
    pub path: String,
}

/// The arguments of a consolidation decision.
#[derive(Debug, Args)]
pub struct MemoryDecideArgs {
    /// The proposal to decide.
    pub id: String,
    /// `apply` carries the plan out; `reject` refuses it.
    #[arg(long, default_value = "apply")]
    pub action: String,
    /// Why the operator accepted or refused it.
    #[arg(long)]
    pub note: Option<String>,
}

/// The belief commands.
#[derive(Debug, Subcommand)]
pub enum MemoryBeliefSubcommand {
    /// List what the agent believes and how sure it is.
    List(MemoryScopeArgs),
    /// Record a proposition the agent holds.
    Claim(MemoryBeliefClaimArgs),
    /// Withdraw a belief.
    Retract(MemoryIdArgs),
}

/// The arguments of a belief claim.
#[derive(Debug, Args)]
pub struct MemoryBeliefClaimArgs {
    /// The proposition.
    pub proposition: String,
    /// What the proposition is about, so beliefs about the same subject group together.
    #[arg(long)]
    pub subject: Option<String>,
    /// How sure the agent is, from 0 to 1.
    #[arg(long, default_value_t = 0.6)]
    pub confidence: f64,
    /// Why the agent holds it.
    #[arg(long)]
    pub reason: Option<String>,
    /// The scope the belief belongs to.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The experience commands.
#[derive(Debug, Subcommand)]
pub enum MemoryExperienceSubcommand {
    /// List the experiences that have enough evidence to be applied.
    List(MemoryScopeArgs),
    /// Record what worked.
    Record(MemoryExperienceRecordArgs),
    /// Report whether applying an experience worked.
    Outcome(MemoryExperienceOutcomeArgs),
}

/// The arguments of an experience record.
#[derive(Debug, Args)]
pub struct MemoryExperienceRecordArgs {
    /// The situation the experience applies to.
    pub situation: String,
    /// What was done.
    pub action: String,
    /// What happened.
    #[arg(long, default_value = "recorded")]
    pub outcome: String,
    /// Whether it worked.
    #[arg(long, default_value_t = true)]
    pub success: bool,
    /// The evidence the experience needs before it may be applied.
    #[arg(long, default_value_t = 2)]
    pub min_evidence: i64,
    /// The scope the experience belongs to.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The arguments of an experience outcome.
#[derive(Debug, Args)]
pub struct MemoryExperienceOutcomeArgs {
    /// The experience.
    pub id: String,
    /// Whether applying it worked.
    #[arg(long, default_value_t = true)]
    pub success: bool,
}

/// The arguments of a backup.
#[derive(Debug, Args)]
pub struct MemoryBackupArgs {
    /// The file to write the backup to. Use `-` for standard output.
    pub path: String,
    /// The scope to back up.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The arguments of a restore.
#[derive(Debug, Args)]
pub struct MemoryRestoreArgs {
    /// The backup file to read. Use `-` for standard input.
    pub path: String,
    /// The scope to restore into. Defaults to the scope in the backup.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The arguments of the retrieval benchmark.
#[derive(Debug, Args)]
pub struct MemoryBenchmarkArgs {
    /// How many records the synthetic corpus holds.
    #[arg(long, default_value_t = 200)]
    pub records: usize,
    /// How many topics the corpus is divided into.
    #[arg(long, default_value_t = 20)]
    pub topics: usize,
    /// How many queries to run.
    #[arg(long, default_value_t = 40)]
    pub queries: usize,
    /// The depth the recall metrics are measured at.
    #[arg(long, default_value_t = 10)]
    pub top_k: usize,
    /// Whether the corpus is removed when the benchmark finishes.
    #[arg(long, default_value_t = true)]
    pub cleanup: bool,
    /// Whether the full per-query detail is printed.
    #[arg(long)]
    pub verbose: bool,
}

/// The arguments of a procedure outcome.
#[derive(Debug, Args)]
pub struct MemoryOutcomeArgs {
    /// The procedure record.
    pub id: String,
    /// Whether the procedure worked.
    #[arg(long)]
    pub success: bool,
}

/// The arguments of a thread summary.
#[derive(Debug, Args)]
pub struct MemorySummarizeArgs {
    /// The thread to summarize.
    pub thread_id: String,
    /// The scope the summary belongs to.
    #[arg(long)]
    pub scope: Option<String>,
    /// How many of the thread's most recent turns to cover.
    #[arg(long, default_value_t = 40)]
    pub turns: usize,
}

/// The scope and type a listing covers.
#[derive(Debug, Args)]
pub struct MemoryListArgs {
    /// The scope to list. Defaults to the configured scope.
    #[arg(long)]
    pub scope: Option<String>,
    /// Restrict the listing to one memory type.
    #[arg(long)]
    pub memory_type: Option<String>,
    /// The maximum number of records to print.
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
}

/// The scope a command acts on.
#[derive(Debug, Args)]
pub struct MemoryScopeArgs {
    /// The scope to act on. Defaults to the configured scope.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The arguments of a hybrid recall.
#[derive(Debug, Args)]
pub struct MemoryRecallArgs {
    /// The text to search for.
    pub query: String,
    /// The scope to search. Defaults to the configured scope.
    #[arg(long)]
    pub scope: Option<String>,
    /// Restrict the recall to one memory type.
    #[arg(long)]
    pub memory_type: Option<String>,
    /// The maximum number of hits to print.
    #[arg(long, default_value_t = 10)]
    pub limit: usize,
}

/// Identifies one memory record by id.
#[derive(Debug, Args)]
pub struct MemoryIdArgs {
    pub id: String,
}

/// The arguments of a conflict resolution.
#[derive(Debug, Args)]
pub struct MemoryResolveArgs {
    /// The conflict id.
    pub id: String,
    /// The record that survives.
    #[arg(long)]
    pub keep: String,
    /// The record that is refuted.
    #[arg(long)]
    pub refute: String,
    /// Why the conflict was resolved.
    #[arg(long)]
    pub resolution: Option<String>,
}

/// The arguments of a memory import.
#[derive(Debug, Args)]
pub struct MemoryImportArgs {
    /// The JSON file to import. Use `-` for standard input.
    pub path: String,
    /// The scope the imported records belong to.
    #[arg(long)]
    pub scope: Option<String>,
}

/// The preference commands.
#[derive(Debug, Subcommand)]
pub enum MemoryPreferenceSubcommand {
    /// List the preferences of a scope.
    List(MemoryScopeArgs),
    /// Record a preference.
    Set(MemoryPreferenceSetArgs),
    /// Withdraw a preference.
    Remove(MemoryIdArgs),
}

/// The arguments of a preference write.
#[derive(Debug, Args)]
pub struct MemoryPreferenceSetArgs {
    /// The preference key, e.g. `response_style`.
    pub key: String,
    /// The preference value.
    pub value: String,
    /// Who the preference is about. Defaults to `user`.
    #[arg(long, default_value = "user")]
    pub subject: String,
    /// The scope the preference belongs to.
    #[arg(long)]
    pub scope: Option<String>,
    /// How sensitive the preference is: public, normal, private or secret.
    #[arg(long, default_value = "normal")]
    pub sensitivity: String,
}

#[derive(Debug, Subcommand)]
pub enum SkillsSubcommand {
    /// List managed skills, their usage, pin state and current content hash.
    List,
    /// List the bundled office catalogue, with each skill's activation criteria.
    Catalogue,
    /// List background learning proposals waiting for review.
    Pending,
    /// Apply one reviewed learning proposal.
    Approve(SkillNameArgs),
    /// Discard one learning proposal.
    Reject(SkillNameArgs),
    /// Pin a skill so curator passes cannot archive it.
    Pin(SkillNameArgs),
    /// Remove the pin from an agent-managed skill.
    Unpin(SkillNameArgs),
    /// Mark a locally owned skill as eligible for curator maintenance.
    Adopt(SkillNameArgs),
    /// Move a skill into the recoverable archive.
    Archive(SkillNameArgs),
    /// Restore an archived skill by archive ID.
    Restore(SkillNameArgs),
    /// Archive unpinned skills unused or unchanged for the specified number of days.
    Curate {
        #[arg(long, default_value_t = 180)]
        stale_days: i64,
    },
}

#[derive(Debug, Args)]
pub struct JobsArgs {
    #[command(subcommand)]
    pub command: JobsSubcommand,
}

#[derive(Debug, Args)]
pub struct InsightsArgs {
    /// Only include calls attributed to this run.
    #[arg(long)]
    pub run: Option<String>,
    /// How many recent journal rows to include (1-500).
    #[arg(long, default_value_t = 200)]
    pub limit: usize,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum JobsSubcommand {
    /// List the scheduled jobs.
    List,
    /// Show one job in full.
    Show {
        /// The job's id.
        id: String,
    },
    /// Create a scheduled job.
    Add {
        /// The job's name.
        #[arg(long)]
        name: Option<String>,
        /// What the job should do when it fires.
        #[arg(long)]
        prompt: String,
        /// When the job should fire: a duration, an every-phrase, a cron expression or an
        /// instant.
        #[arg(long)]
        schedule: String,
    },
    /// Stop a job from firing.
    Pause {
        /// The job's id.
        id: String,
    },
    /// Let a paused job fire again.
    Resume {
        /// The job's id.
        id: String,
    },
    /// Delete a job and its history.
    Remove {
        /// The job's id.
        id: String,
    },
    /// List a job's past occurrences.
    Runs {
        /// The job's id.
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct LearnArgs {
    #[command(subcommand)]
    pub command: LearnSubcommand,
    /// Include this workspace's .phoenix/skills directory alongside user skills.
    #[arg(long)]
    pub workspace: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum LearnSubcommand {
    /// Report whether a curator pass is due, and when it last ran.
    CuratorStatus,
    /// Run a curator pass now: back up the library, then archive what has gone stale.
    CuratorRun {
        /// Archive a skill after this many days without use. Zero archives everything that
        /// is agent-managed and unpinned.
        #[arg(long)]
        stale_days: Option<i64>,
    },
    /// List the curator's backups, newest first.
    Backups,
    /// Restore a skill from a curator backup.
    Restore {
        /// The backup directory name, as listed by `phoenix learn backups`.
        #[arg(long)]
        backup: String,
        /// The skill to restore.
        #[arg(long)]
        skill: String,
    },
    /// List the skill ledger: every recorded mutation with its before and after hashes.
    Ledger,
    /// Print the learning graph: the skills and memories the agent has accumulated.
    Graph,
    /// Print the `/learn` prompt for a request, so it can be inspected or reused.
    Prompt {
        /// What to learn from: a directory, a document, or a description of the work.
        request: String,
    },
}

#[derive(Debug, Args)]
pub struct SkillNameArgs {
    pub name: String,
}

/// Identifies one staged memory proposal by its proposal id.
#[derive(Debug, Args)]
pub struct MemoryProposalArgs {
    pub id: String,
}

#[derive(Debug, Args)]
pub struct SandboxArgs {
    #[command(subcommand)]
    pub command: SandboxSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum SandboxSubcommand {
    /// Report the detected backend, its capabilities and local setup state.
    Status(SandboxStatusArgs),
    /// Prepare the platform backend (Windows: create sandbox state and self-test).
    Setup(SandboxSetupArgs),
    /// Remove the platform backend's machine state (Windows: revoke capability ACLs).
    Uninstall,
    /// Run one command inside the sandbox under the configured policy.
    Run(SandboxRunArgs),
}

#[derive(Debug, Args)]
pub struct SandboxSetupArgs {
    /// Prepare the elevated backend (Windows: dedicated sandbox accounts and the
    /// registered service). It needs an Administrator shell and refuses without one.
    #[arg(long)]
    pub elevated: bool,
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    /// Provider id the credential belongs to.
    #[arg(long = "provider", default_value = "default")]
    pub provider: String,
    /// API key value. If omitted, read from stdin.
    #[arg(long = "api-key")]
    pub api_key: Option<String>,
}

#[derive(Debug, Args)]
pub struct LogoutArgs {
    /// Provider id to remove.
    #[arg(long = "provider", default_value = "default")]
    pub provider: String,
}

#[derive(Debug, Args)]
pub struct ModelsListArgs {
    /// Emit the catalog as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct AppServerArgs {
    /// Validate the configuration and print the startup requirements as JSON, without
    /// starting the server.
    #[arg(long = "print-startup-config")]
    pub print_startup_config: bool,
    /// Run a scripted round-trip against the app server instead of serving it.
    #[arg(long)]
    pub client: bool,
    /// Print the JSON-RPC method contracts and exit.
    #[arg(long)]
    pub contracts: bool,
    /// Serve the app server on a local socket (a named pipe on Windows, a Unix socket
    /// elsewhere) instead of stdio.
    #[arg(long = "daemon", value_name = "SOCKET")]
    pub daemon: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct TraceArgs {
    /// Thread id to replay.
    pub thread_id: String,
    /// Emit events as JSONL.
    #[arg(long)]
    pub json: bool,
}

/// The arguments for `phoenix artifacts`.
#[derive(Debug, Args)]
pub struct ArtifactsArgs {
    /// The workspace-relative path whose lineage is read.
    pub path: String,
    /// Emit the records as JSONL.
    #[arg(long)]
    pub json: bool,
}

/// The arguments for `phoenix failures`.
#[derive(Debug, Args)]
pub struct FailuresArgs {
    /// Emit the taxonomy as JSONL.
    #[arg(long)]
    pub json: bool,
}

/// The arguments for `phoenix effects`.
#[derive(Debug, Args)]
pub struct EffectsArgs {
    #[command(subcommand)]
    pub command: EffectsSubcommand,
}

/// The subcommands of `phoenix effects`.
#[derive(Debug, Subcommand)]
pub enum EffectsSubcommand {
    /// List the effects that are not accounted for.
    List {
        /// Emit the records as JSONL.
        #[arg(long)]
        json: bool,
    },
    /// Record a verdict for an effect.
    Reconcile {
        /// The effect's identifier.
        id: String,
        /// The verdict: ok, failed or unknown.
        verdict: String,
        /// The note that explains the verdict.
        #[arg(long)]
        note: Option<String>,
    },
}

/// The arguments for `phoenix estop`.
#[derive(Debug, Args)]
pub struct EstopArgs {
    #[command(subcommand)]
    pub command: EstopSubcommand,
}

/// The subcommands of `phoenix estop`.
#[derive(Debug, Subcommand)]
pub enum EstopSubcommand {
    /// Show the sentinel that is holding, and the ones that were released.
    Status {
        /// Emit the records as JSONL.
        #[arg(long)]
        json: bool,
    },
    /// Raise the sentinel: no new run starts until it is released.
    Raise {
        /// Why the sentinel is being raised.
        reason: String,
        /// The scope: global or owner.
        #[arg(long, default_value = "global")]
        scope: String,
    },
    /// Release the sentinel.
    Clear {
        /// The sentinel to release. The one that is holding, when this is not given.
        id: Option<String>,
        /// The note left when the sentinel is released.
        #[arg(long)]
        note: Option<String>,
    },
}

/// The arguments for `phoenix repair`.
#[derive(Debug, Args)]
pub struct RepairArgs {
    #[command(subcommand)]
    pub command: RepairSubcommand,
}

/// The subcommands of `phoenix repair`.
#[derive(Debug, Subcommand)]
pub enum RepairSubcommand {
    /// List the repairs waiting for a human.
    Queue {
        /// Emit the records as JSONL.
        #[arg(long)]
        json: bool,
    },
    /// Close a repair somebody has picked up.
    Resolve {
        /// The handoff's identifier.
        id: String,
        /// How the work was closed.
        resolution: String,
    },
    /// Classify what a test run printed, and say whether a fix is known.
    Classify {
        /// The output of the test run. Read from standard input when it is not given.
        output: Option<String>,
    },
}

/// The arguments for `phoenix checkpoint`.
#[derive(Debug, Args)]
pub struct CheckpointArgs {
    #[command(subcommand)]
    pub command: CheckpointSubcommand,
}

/// The subcommands of `phoenix checkpoint`.
#[derive(Debug, Subcommand)]
pub enum CheckpointSubcommand {
    /// Take a checkpoint of the working tree.
    Create {
        /// The checkpoint's identifier.
        id: String,
        /// The message the checkpoint carries.
        #[arg(long, default_value = "phoenix checkpoint")]
        message: String,
    },
    /// List the checkpoints.
    List {
        /// Emit the records as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show the difference between a checkpoint and the working tree.
    Diff {
        /// The checkpoint's identifier.
        id: String,
    },
    /// Restore the tracked files to a checkpoint.
    Restore {
        /// The checkpoint's identifier.
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct QueueArgs {
    /// The thread the message belongs to.
    pub thread_id: String,
    /// The message to queue.
    pub message: Option<String>,
    /// Only list the queued messages.
    #[arg(long)]
    pub list: bool,
}

#[derive(Debug, Args)]
pub struct FeaturesArgs {
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct CapabilitiesArgs {
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
    /// Also run the probes that cost model calls and wall time: one full agent turn
    /// and an automation scheduled and watched while it fires.
    #[arg(long)]
    pub deep: bool,
}

/// The crate report.
#[derive(Debug, Args)]
pub struct CratesArgs {
    /// Only crates with this role: contract, engine, surface, bundle, toolkit, root, zone.
    #[arg(long)]
    pub role: Option<String>,
    /// Only crates with this status: live, parked, planned.
    #[arg(long)]
    pub status: Option<String>,
    /// Only crates serving this concern.
    #[arg(long)]
    pub concern: Option<String>,
    /// Only the crates that shadow another owner.
    #[arg(long)]
    pub shadows: bool,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// The bot fleet.
#[derive(Debug, Args)]
pub struct BotsArgs {
    #[command(subcommand)]
    pub command: BotsSubcommand,
}

/// What to ask the bot fleet.
#[derive(Debug, Subcommand)]
pub enum BotsSubcommand {
    /// List the bots.
    List(BotsListArgs),
    /// Show one bot: its identity, its scope and its soul.
    Show(BotsShowArgs),
    /// The fleet's health: who is alive, who has gone quiet.
    Health(BotsHealthArgs),
    /// What one bot is allowed to do.
    Capabilities(BotsCapabilitiesArgs),
    /// What one bot has done, and how well.
    Performance(BotsPerformanceArgs),
    /// One bot's inbox.
    Inbox(BotsInboxArgs),
    /// The routines one bot runs.
    Routines(BotsRoutinesArgs),
}

/// `phoenix bots list`.
#[derive(Debug, Args)]
pub struct BotsListArgs {
    /// Only bots in this state.
    #[arg(long)]
    pub state: Option<String>,
    /// Only bots in this department.
    #[arg(long)]
    pub department: Option<String>,
    /// How many bots to show.
    #[arg(long)]
    pub limit: Option<usize>,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// `phoenix bots show`.
#[derive(Debug, Args)]
pub struct BotsShowArgs {
    /// The bot's name or id.
    #[arg(value_name = "BOT")]
    pub id: String,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// `phoenix bots health`.
#[derive(Debug, Args)]
pub struct BotsHealthArgs {
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// `phoenix bots capabilities`.
#[derive(Debug, Args)]
pub struct BotsCapabilitiesArgs {
    /// The bot's name or id.
    #[arg(value_name = "BOT")]
    pub id: String,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// `phoenix bots performance`.
#[derive(Debug, Args)]
pub struct BotsPerformanceArgs {
    /// The bot's name or id.
    #[arg(value_name = "BOT")]
    pub id: String,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// `phoenix bots inbox`.
#[derive(Debug, Args)]
pub struct BotsInboxArgs {
    /// The bot's name or id.
    #[arg(value_name = "BOT")]
    pub id: String,
    /// Show the messages that were already read too.
    #[arg(long)]
    pub all: bool,
    /// How many messages to show.
    #[arg(long)]
    pub limit: Option<usize>,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// `phoenix bots routines`.
#[derive(Debug, Args)]
pub struct BotsRoutinesArgs {
    /// The bot's name or id.
    #[arg(value_name = "BOT")]
    pub id: String,
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct WatchArgs {
    /// Paths to watch; the current directory by default.
    #[arg(value_name = "PATH")]
    pub paths: Vec<PathBuf>,
    /// How often the paths are checked, in milliseconds.
    #[arg(long, default_value_t = 1000)]
    pub interval_ms: u64,
}

#[derive(Debug, Args)]
pub struct BoardArgs {
    #[command(subcommand)]
    pub command: BoardSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum BoardSubcommand {
    /// List board messages.
    List(BoardListArgs),
    /// Post a board message.
    Post(BoardPostArgs),
}

#[derive(Debug, Args)]
pub struct BoardListArgs {
    /// Filter by thread id.
    #[arg(long)]
    pub thread: Option<String>,
    /// Filter by task id.
    #[arg(long)]
    pub task: Option<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BoardPostArgs {
    /// Thread the message belongs to.
    #[arg(long)]
    pub thread: Option<String>,
    /// Task the message belongs to.
    #[arg(long)]
    pub task: Option<String>,
    /// Message topic.
    #[arg(long, default_value = "general")]
    pub topic: String,
    /// The agent posting the message.
    #[arg(long)]
    pub from: Option<String>,
    /// The message body.
    pub content: String,
}

#[derive(Debug, Args)]
pub struct KanbanArgs {
    #[command(subcommand)]
    pub command: KanbanSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum KanbanSubcommand {
    /// List task cards, grouped by state.
    List(KanbanListArgs),
    /// Add a task card to a goal.
    Add(KanbanAddArgs),
    /// Move a card between the operator-owned states.
    Move(KanbanMoveArgs),
    /// Set or clear a card's owner.
    Assign(KanbanAssignArgs),
    /// Show one card.
    Show(KanbanShowArgs),
    /// Create a goal to hold cards.
    Goal(KanbanGoalArgs),
}

#[derive(Debug, Args)]
pub struct KanbanListArgs {
    /// Only cards belonging to this goal.
    #[arg(long)]
    pub goal: Option<String>,
    /// Only cards in this state.
    #[arg(long)]
    pub state: Option<String>,
    /// The maximum number of cards to read.
    #[arg(long, default_value_t = 200)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanAddArgs {
    /// The card title.
    pub title: String,
    /// The goal that owns the card.
    #[arg(long)]
    pub goal: Option<String>,
    /// Create a new active goal with this title instead of naming one with `--goal`.
    #[arg(long)]
    pub goal_title: Option<String>,
    /// The card body.
    #[arg(long)]
    pub description: Option<String>,
    /// The starting state: pending, ready or blocked.
    #[arg(long, default_value = "pending")]
    pub state: String,
    /// Higher values are claimed first.
    #[arg(long, default_value_t = 0)]
    pub priority: i64,
    /// The kind of worker the card needs.
    #[arg(long)]
    pub role: Option<String>,
    /// The acceptance criterion the worker must measure.
    #[arg(long)]
    pub acceptance: Option<String>,
    /// How many attempts the scheduler may make.
    #[arg(long, default_value_t = 1)]
    pub max_attempts: i64,
    /// Assign the card to this agent immediately.
    #[arg(long)]
    pub owner: Option<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanMoveArgs {
    /// The card id.
    pub task: String,
    /// The new state: pending, ready or blocked.
    pub state: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanAssignArgs {
    /// The card id.
    pub task: String,
    /// The agent that owns the card.
    #[arg(long)]
    pub owner: Option<String>,
    /// Clear the owner instead.
    #[arg(long)]
    pub clear: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanShowArgs {
    /// The card id.
    pub task: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanGoalArgs {
    /// The goal title.
    pub title: String,
    /// The goal body.
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct PluginsArgs {
    #[command(subcommand)]
    pub command: Option<PluginsSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum PluginsSubcommand {
    /// List the linked plugins and their grants.
    List(PluginsListArgs),
    /// List the installed plugin packages.
    Packages {
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Search the installed plugin packages.
    Search {
        /// The text to search for.
        query: String,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Install a plugin package from a directory.
    Install {
        /// The package directory, which must hold a `phoenix-plugin.json` manifest.
        path: PathBuf,
    },
    /// Verify an installed external plugin against its pinned source catalog.
    Verify {
        /// The external plugin id.
        id: String,
        /// The external plugin source root (defaults to Phoenix's external plugin directory).
        #[arg(long)]
        root: Option<PathBuf>,
        /// The pinned catalog file (defaults to `<root>/catalog.toml`).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Enable an installed plugin package.
    Enable {
        /// The plugin id.
        id: String,
    },
    /// Disable an installed plugin package.
    Disable {
        /// The plugin id.
        id: String,
    },
    /// Upgrade an installed plugin package from a directory.
    Upgrade {
        /// The plugin id.
        id: String,
        /// The package directory, which must hold a `phoenix-plugin.json` manifest.
        path: PathBuf,
    },
    /// Remove an installed plugin package.
    Remove {
        /// The plugin id.
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct PluginsListArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct McpArgs {
    #[command(subcommand)]
    pub command: McpSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum McpSubcommand {
    /// List configured MCP servers.
    List(McpListArgs),
    /// Re-list every server's tools and report the catalog.
    Refresh(McpRefreshArgs),
    /// List the resources a server exposes.
    Resources(McpResourcesArgs),
    /// Serve Phoenix's own tools as an MCP server over stdio.
    Serve,
    /// Call a tool on a configured MCP server.
    Call(McpCallArgs),
}

#[derive(Debug, Args)]
pub struct McpResourcesArgs {
    /// The server to ask.
    pub server: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct McpRefreshArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct McpListArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct McpCallArgs {
    /// Configured server id.
    pub server: String,
    /// Tool name on that server.
    pub tool: String,
    /// Tool arguments as a JSON object.
    pub arguments: Option<String>,
}

#[derive(Debug, Args)]
pub struct ThreadsArgs {
    #[command(subcommand)]
    pub command: Option<ThreadsSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum ThreadsSubcommand {
    /// List persisted threads.
    List(ThreadsListArgs),
    /// Show a thread and its runs.
    Show(ThreadsShowArgs),
    /// Archive a thread (its history stays auditable).
    Archive(ThreadsArchiveArgs),
    /// Restore an archived thread.
    Unarchive(ThreadsArchiveArgs),
    /// Delete a thread and its history.
    Delete(ThreadsDeleteArgs),
    /// Export a thread as JSON, Markdown or HTML.
    Export(ThreadsExportArgs),
    /// Import a thread from a JSON export.
    Import(ThreadsImportArgs),
}

#[derive(Debug, Args)]
pub struct ThreadsExportArgs {
    /// The thread to export.
    pub thread_id: String,
    /// The export format.
    #[arg(long, default_value = "markdown")]
    pub format: String,
    /// Write to this file instead of standard output.
    #[arg(long, short)]
    pub output: Option<String>,
}

#[derive(Debug, Args)]
pub struct ThreadsImportArgs {
    /// The JSON export to import.
    pub file: String,
}

#[derive(Debug, Args)]
pub struct ThreadsArchiveArgs {
    pub thread_id: String,
}

#[derive(Debug, Args)]
pub struct ThreadsDeleteArgs {
    pub thread_id: String,
}

#[derive(Debug, Args)]
pub struct ThreadsListArgs {
    #[arg(long)]
    pub json: bool,
}

/// The session-plane commands.
#[derive(Debug, Args)]
pub struct SessionsArgs {
    #[command(subcommand)]
    pub command: Option<SessionsSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum SessionsSubcommand {
    /// List the sessions this runtime can reach.
    List(SessionsListArgs),
    /// Read the notes that travelled between sessions.
    Messages(SessionsListArgs),
    /// Show the permission modes, and what the configuration asks for.
    Mode(SessionsListArgs),
}

#[derive(Debug, Args)]
pub struct SessionsListArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ThreadsShowArgs {
    pub thread_id: String,
}

/// Arguments for `phoenix context`.
#[derive(Debug, Args)]
pub struct ContextArgs {
    #[command(subcommand)]
    pub command: Option<ContextSubcommand>,
}

/// The context archive subcommands.
#[derive(Debug, Subcommand)]
pub enum ContextSubcommand {
    /// List the archived context windows of a thread, oldest first.
    List(ContextListArgs),
    /// Read one archived context window back, message by message.
    Show(ContextShowArgs),
    /// Search every archived context window of a thread.
    Search(ContextSearchArgs),
}

#[derive(Debug, Args)]
pub struct ContextListArgs {
    /// The thread whose windows are listed.
    #[arg(long)]
    pub thread: String,
    /// How many windows to list.
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ContextShowArgs {
    /// The thread whose window is read.
    #[arg(long)]
    pub thread: String,
    /// Which window to read, counting from one.
    #[arg(long)]
    pub window: i64,
    /// Where to start reading, counting from zero.
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
    /// How many messages to read.
    #[arg(long, default_value_t = 100)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ContextSearchArgs {
    /// The thread whose windows are searched.
    #[arg(long)]
    pub thread: String,
    /// What to search for.
    pub query: String,
    /// How many matches to return.
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct WorktreeArgs {
    #[command(subcommand)]
    pub command: WorktreeSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum WorktreeSubcommand {
    /// Create a new worktree.
    Create(WorktreeCreateArgs),
    /// List worktrees.
    List,
    /// Remove a worktree.
    Remove(WorktreeRemoveArgs),
}

#[derive(Debug, Args)]
pub struct WorktreeCreateArgs {
    pub name: String,
    #[arg(long = "path")]
    pub path: Option<std::path::PathBuf>,
}

#[derive(Debug, Args)]
pub struct WorktreeRemoveArgs {
    pub name: String,
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct ModelsArgs {
    #[command(subcommand)]
    pub command: Option<ModelsSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum ModelsSubcommand {
    /// List configured models.
    List(ModelsListArgs),
    /// List the provider profile catalogue.
    Providers(ModelsListArgs),
}

#[derive(Debug, Args)]
pub struct SandboxStatusArgs {
    /// Emit the report as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct SandboxRunArgs {
    /// Containment scope for this command (defaults to the configured `sandbox_mode`).
    #[arg(short = 's', long = "sandbox", value_enum, value_name = "MODE")]
    pub scope: Option<SandboxMode>,

    /// Working directory for the command (defaults to the current directory).
    #[arg(short = 'C', long = "cd", value_name = "DIR")]
    pub cd: Option<PathBuf>,

    /// Do not load the on-disk configuration; use built-in defaults only.
    #[arg(long = "ignore-user-config")]
    pub ignore_user_config: bool,

    /// Reject unrecognized top-level configuration keys.
    #[arg(long = "strict-config")]
    pub strict_config: bool,

    /// Command to run, after `--`.
    #[arg(
        value_name = "COMMAND",
        required = true,
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub command: Vec<String>,
}

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Emit a redacted, machine-readable JSON report.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct CompletionArgs {
    /// Shell to generate completions for.
    #[arg(value_enum, default_value_t = clap_complete::Shell::Bash)]
    pub shell: clap_complete::Shell,
}

#[derive(Debug, Args)]
pub struct ExecpolicyArgs {
    #[command(subcommand)]
    pub command: ExecpolicySubcommand,
}

#[derive(Debug, Subcommand)]
pub enum ExecpolicySubcommand {
    /// Check execpolicy files against a command.
    #[command(name = "check")]
    Check(ExecPolicyCheckArgs),
}

#[derive(Debug, Args)]
pub struct ExecPolicyCheckArgs {
    /// Paths to execpolicy rule files to evaluate (repeatable).
    #[arg(short = 'r', long = "rules", value_name = "PATH", required = true)]
    pub rules: Vec<PathBuf>,

    /// Pretty-print the JSON output.
    #[arg(long)]
    pub pretty: bool,

    /// Resolve absolute program paths against basename rules, gated by any `host_executable()`
    /// definitions in the loaded policy files.
    #[arg(long)]
    pub resolve_host_executables: bool,

    /// Command tokens to check against the policy.
    #[arg(
        value_name = "COMMAND",
        required = true,
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub command: Vec<String>,
}

#[derive(Debug, Args, Default)]
pub struct ServeArgs {}

#[derive(Debug, Args)]
pub struct ApplyArgs {
    /// Task whose latest persisted turn diff should be applied.
    #[arg(value_name = "TASK_ID")]
    pub task_id: String,

    /// Patch the repository in this directory instead of the current one.
    #[arg(short = 'C', long = "cd", value_name = "DIR")]
    pub cd: Option<PathBuf>,

    /// Do not load the on-disk configuration; use built-in defaults only.
    #[arg(long = "ignore-user-config")]
    pub ignore_user_config: bool,

    /// Reject unrecognized top-level configuration keys.
    #[arg(long = "strict-config")]
    pub strict_config: bool,
}

#[derive(Debug, Args)]
pub struct ExecArgs {
    /// Action to perform. If omitted, runs a new non-interactive session.
    #[command(subcommand)]
    pub command: Option<ExecSubcommand>,

    /// Initial instructions for the agent. `-` forces reading the prompt from stdin. When stdin
    /// is piped alongside a prompt, stdin is appended as a `<stdin>` block.
    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,

    /// Print the run as a JSONL event stream on stdout.
    #[arg(long = "json", alias = "experimental-json", global = true)]
    pub json: bool,

    /// Color settings for human-readable output.
    #[arg(long = "color", value_enum, default_value_t = ColorChoice::Auto, global = true)]
    pub color: ColorChoice,

    /// Write the final assistant message to this file.
    #[arg(
        short = 'o',
        long = "output-last-message",
        value_name = "FILE",
        global = true
    )]
    pub output_last_message: Option<PathBuf>,

    /// Run without persisting the session to the configured database.
    #[arg(long = "ephemeral", global = true)]
    pub ephemeral: bool,

    /// Accepted for Codex CLI compatibility; Phoenix never requires a Git repository.
    #[arg(long = "skip-git-repo-check", global = true)]
    pub skip_git_repo_check: bool,

    /// Model to use (must name a configured `[[models]]` id).
    #[arg(short = 'm', long = "model", global = true)]
    pub model: Option<String>,

    /// Reasoning effort for this run: minimal, low, medium or high.
    #[arg(long = "reasoning-effort", value_name = "LEVEL", global = true)]
    pub reasoning_effort: Option<String>,

    /// A JSON file with the editor's context (the open files, the selection, the
    /// diagnostics). The context is injected as untrusted reference data.
    #[arg(long = "ide-context", value_name = "FILE", global = true)]
    pub ide_context: Option<PathBuf>,

    /// Use this directory as the working root before loading configuration.
    #[arg(short = 'C', long = "cd", value_name = "DIR", global = true)]
    pub cd: Option<PathBuf>,

    /// Additional workspace root for this invocation only; repeatable.
    #[arg(long = "add-dir", value_name = "DIR", global = true)]
    pub add_dirs: Vec<PathBuf>,

    /// Configuration profile to layer over the base config: an inline `[profiles.NAME]`
    /// table or `$PHOENIX_HOME/NAME.config.toml`.
    #[arg(short = 'p', long = "profile", value_name = "NAME", global = true)]
    pub profile: Option<String>,

    /// Use a local OSS provider (Ollama by default).
    #[arg(long = "oss", global = true)]
    pub oss: bool,

    /// Local OSS provider to use (`ollama` or `lmstudio`); implies `--oss`.
    #[arg(
        long = "local-provider",
        value_name = "NAME",
        value_enum,
        global = true
    )]
    pub local_provider: Option<LocalProvider>,

    /// Do not load the on-disk configuration; use built-in defaults only.
    #[arg(long = "ignore-user-config", global = true)]
    pub ignore_user_config: bool,

    /// Reject unrecognized top-level configuration keys.
    #[arg(long = "strict-config", global = true)]
    pub strict_config: bool,

    /// Skip user and project execpolicy `.rules` files for this run; operator (system) rules
    /// still apply.
    #[arg(long = "ignore-rules", global = true)]
    pub ignore_rules: bool,

    /// Sandbox mode for the turn: read-only, workspace-write, or danger-full-access.
    #[arg(
        short = 's',
        long = "sandbox",
        value_enum,
        value_name = "MODE",
        global = true
    )]
    pub sandbox: Option<SandboxMode>,

    /// Skip all confirmation prompts and sandboxing. EXTREMELY DANGEROUS; intended for
    /// externally sandboxed environments only. Tool policy and allowlists still apply.
    #[arg(
        long = "dangerously-bypass-approvals-and-sandbox",
        alias = "yolo",
        global = true
    )]
    pub bypass_approvals_and_sandbox: bool,

    /// Route approval-required tool calls through automatic review by the configured model
    /// instead of parking them for a human decision. Denied calls fail closed.
    #[arg(
        long = "approve-for-me",
        alias = "not-so-yolo",
        global = true,
        conflicts_with_all = ["sandbox", "bypass_approvals_and_sandbox"]
    )]
    pub approve_for_me: bool,

    /// The permission mode the session runs under.
    ///
    /// `default` asks before every gated call, `acceptEdits` auto-approves file edits,
    /// `plan` makes the session read-only, `auto` approves up to the configured risk
    /// ceiling, `dontAsk` runs only what was pre-approved, and `bypassPermissions`
    /// approves everything the operator's rules did not refuse.
    ///
    /// The flag wins over `permissions.default_mode` in the configuration file.
    #[arg(
        long = "permission-mode",
        value_name = "MODE",
        global = true,
        value_parser = parse_permission_mode
    )]
    pub permission_mode: Option<phoenix_security::trust::SessionMode>,

    /// The name other sessions address this one by.
    ///
    /// A name must address exactly one session, so a name that is already taken is
    /// refused. An unnamed session can still be reached by its id.
    #[arg(long = "session-name", value_name = "NAME", global = true)]
    pub session_name: Option<String>,

    /// Image attachment(s) for the prompt (not supported yet).
    #[arg(short = 'i', long = "image", value_name = "FILE", global = true)]
    pub images: Vec<PathBuf>,

    /// Configuration overrides as `KEY=VALUE`; the value is parsed as TOML with a literal
    /// string fallback, and dotted keys override nested values (`-c security.read_only=true`).
    #[arg(short = 'c', long = "config", value_name = "KEY=VALUE", global = true)]
    pub config_overrides: Vec<String>,

    /// Run the turn inside a dedicated git worktree (created for this invocation).
    #[arg(long = "worktree", value_name = "NAME", global = true)]
    pub worktree: Option<String>,

    /// JSON Schema file describing the final response shape. The final message is validated
    /// against the schema before the run is reported as completed.
    #[arg(long = "output-schema", value_name = "FILE", global = true)]
    pub output_schema: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum ExecSubcommand {
    /// Resume a recorded session by id or title, or the most recent one with `--last`.
    Resume(ResumeArgs),
    /// Fork a recorded session into a new session, optionally sending a prompt.
    Fork(ForkArgs),
    /// Run a code review against the repository.
    Review(ReviewArgs),
}

#[derive(Debug, Args)]
pub struct ReviewArgs {
    /// Review staged, unstaged, and untracked changes.
    #[arg(long, conflicts_with_all = ["base", "commit", "prompt"])]
    pub uncommitted: bool,

    /// Review changes against the given base branch.
    #[arg(long, value_name = "BRANCH", conflicts_with_all = ["uncommitted", "commit", "prompt"])]
    pub base: Option<String>,

    /// Review the changes introduced by a commit.
    #[arg(long, value_name = "SHA", conflicts_with_all = ["uncommitted", "base", "prompt"])]
    pub commit: Option<String>,

    /// Optional commit title to display in the review summary (requires `--commit`).
    #[arg(long, value_name = "TITLE", requires = "commit")]
    pub commit_title: Option<String>,

    /// Custom review instructions. `-` forces reading the prompt from stdin.
    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,
}

#[derive(Debug, Args)]
pub struct ResumeArgs {
    /// Session id (UUID) or thread title. When `--last` is set and no second positional is
    /// given, this positional is interpreted as the prompt instead.
    #[arg(value_name = "SESSION_ID")]
    pub session_id: Option<String>,

    /// Resume the most recent recorded session instead of naming one.
    #[arg(long = "last")]
    pub last: bool,

    /// Consider sessions from every workspace, not only this directory.
    #[arg(long = "all")]
    pub all: bool,

    /// Prompt to send after resuming. `-` forces reading the prompt from stdin.
    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,
}

#[derive(Debug, Args)]
pub struct ForkArgs {
    /// Session id (UUID) or thread title to fork.
    #[arg(value_name = "SESSION_ID")]
    pub session_id: String,

    /// Prompt to send after forking. `-` forces reading the prompt from stdin.
    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum LocalProvider {
    Ollama,
    Lmstudio,
}

impl LocalProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            LocalProvider::Ollama => "ollama",
            LocalProvider::Lmstudio => "lmstudio",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_verify_parses_optional_catalog_and_root_paths() {
        let cli = Cli::try_parse_from([
            "phoenix",
            "plugins",
            "verify",
            "my-plugin",
            "--root",
            "C:/phoenix/plugins",
            "--catalog",
            "C:/phoenix/plugins/catalog.toml",
        ])
        .unwrap();
        let Some(Command::Plugins(args)) = cli.command else {
            panic!("expected plugins command");
        };
        let Some(PluginsSubcommand::Verify { id, root, catalog }) = args.command else {
            panic!("expected plugins verify");
        };
        assert_eq!(id, "my-plugin");
        assert_eq!(root, Some(PathBuf::from("C:/phoenix/plugins")));
        assert_eq!(
            catalog,
            Some(PathBuf::from("C:/phoenix/plugins/catalog.toml"))
        );
    }

    #[test]
    fn the_service_command_parses_its_verbs() {
        let cli = Cli::try_parse_from(["phoenix", "service", "install", "--system"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        let ServiceSubcommand::Install {
            system,
            no_start,
            print_only,
            with_tray,
        } = args.command
        else {
            panic!("expected service install");
        };
        assert!(system, "the machine-wide registration was asked for");
        assert!(!no_start);
        assert!(!print_only);
        assert!(!with_tray);

        let cli = Cli::try_parse_from(["phoenix", "svc", "status", "--json"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        let ServiceSubcommand::Status { json } = args.command else {
            panic!("expected service status");
        };
        assert!(json);

        let cli = Cli::try_parse_from(["phoenix", "service", "run", "--no-restart"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        let ServiceSubcommand::Run { no_restart } = args.command else {
            panic!("expected service run");
        };
        assert!(no_restart);

        let cli = Cli::try_parse_from(["phoenix", "service", "ensure"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        assert!(matches!(args.command, ServiceSubcommand::Ensure));

        let cli = Cli::try_parse_from(["phoenix", "service", "install", "--with-tray"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        let ServiceSubcommand::Install { with_tray, .. } = args.command else {
            panic!("expected service install");
        };
        assert!(with_tray);
    }

    #[test]
    fn apply_parses_a_task_id_and_working_directory() {
        let cli = Cli::try_parse_from(["phoenix", "apply", "task-123", "-C", "."]).unwrap();
        let Some(Command::Apply(args)) = cli.command else {
            panic!("expected apply");
        };
        assert_eq!(args.task_id, "task-123");
        assert_eq!(args.cd, Some(PathBuf::from(".")));
        assert!(!args.ignore_user_config);
        assert!(!args.strict_config);
    }

    #[test]
    fn kanban_parses_its_board_verbs() {
        let cli = Cli::try_parse_from(["phoenix", "kanban", "list", "--goal", "goal-1", "--json"])
            .unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::List(list) = args.command else {
            panic!("expected kanban list");
        };
        assert_eq!(list.goal.as_deref(), Some("goal-1"));
        assert!(list.json);

        let cli = Cli::try_parse_from([
            "phoenix",
            "kanban",
            "add",
            "Write the report",
            "--goal-title",
            "Docs",
            "--priority",
            "3",
        ])
        .unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::Add(add) = args.command else {
            panic!("expected kanban add");
        };
        assert_eq!(add.title, "Write the report");
        assert_eq!(add.goal_title.as_deref(), Some("Docs"));
        assert_eq!(add.priority, 3);
        assert_eq!(add.state, "pending");

        let cli = Cli::try_parse_from(["phoenix", "kanban", "move", "task-1", "ready"]).unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::Move(moved) = args.command else {
            panic!("expected kanban move");
        };
        assert_eq!(moved.task, "task-1");
        assert_eq!(moved.state, "ready");

        let cli =
            Cli::try_parse_from(["phoenix", "kanban", "assign", "task-1", "--owner", "bot-a"])
                .unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::Assign(assign) = args.command else {
            panic!("expected kanban assign");
        };
        assert_eq!(assign.owner.as_deref(), Some("bot-a"));
        assert!(!assign.clear);
    }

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
    fn approve_for_me_conflicts_with_sandbox_and_bypass_flags() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "--approve-for-me"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.approve_for_me);

        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "--not-so-yolo"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.approve_for_me);

        assert!(Cli::try_parse_from([
            "phoenix",
            "exec",
            "hi",
            "--approve-for-me",
            "-s",
            "read-only"
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "phoenix",
            "exec",
            "hi",
            "--approve-for-me",
            "--dangerously-bypass-approvals-and-sandbox"
        ])
        .is_err());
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

    #[test]
    fn interop_and_config_flags_parse() {
        let cli = Cli::try_parse_from([
            "phoenix",
            "exec",
            "hi",
            "-c",
            "security.read_only=true",
            "--add-dir",
            ".",
            "-p",
            "fast",
            "--oss",
        ])
        .unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.config_overrides, vec!["security.read_only=true"]);
        assert_eq!(args.add_dirs, vec![PathBuf::from(".")]);
        assert_eq!(args.profile.as_deref(), Some("fast"));
        assert!(args.oss);

        let cli =
            Cli::try_parse_from(["phoenix", "exec", "hi", "--local-provider", "lmstudio"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.local_provider, Some(LocalProvider::Lmstudio));

        let cli = Cli::try_parse_from(["phoenix", "mcp", "list", "--json"]).unwrap();
        let Some(Command::Mcp(args)) = cli.command else {
            panic!("expected mcp");
        };
        let McpSubcommand::List(list) = args.command else {
            panic!("expected list");
        };
        assert!(list.json);

        assert!(matches!(
            Cli::try_parse_from(["phoenix", "app-server"])
                .unwrap()
                .command,
            Some(Command::AppServer(_))
        ));
        assert!(matches!(
            Cli::try_parse_from(["phoenix", "app-server", "--print-startup-config"])
                .unwrap()
                .command,
            Some(Command::AppServer(AppServerArgs {
                print_startup_config: true,
                client: false,
                contracts: false,
                daemon: None
            }))
        ));
        assert!(matches!(
            Cli::try_parse_from(["phoenix", "login", "--provider", "openai"])
                .unwrap()
                .command,
            Some(Command::Login(_))
        ));
    }

    #[test]
    fn sandbox_subcommands_parse() {
        let cli = Cli::try_parse_from(["phoenix", "sandbox", "status", "--json"]).unwrap();
        let Some(Command::Sandbox(args)) = cli.command else {
            panic!("expected sandbox");
        };
        let SandboxSubcommand::Status(status) = args.command else {
            panic!("expected status");
        };
        assert!(status.json);

        assert!(matches!(
            Cli::try_parse_from(["phoenix", "sandbox", "setup"])
                .unwrap()
                .command,
            Some(Command::Sandbox(SandboxArgs {
                command: SandboxSubcommand::Setup(SandboxSetupArgs { elevated: false })
            }))
        ));
        assert!(matches!(
            Cli::try_parse_from(["phoenix", "sandbox", "setup", "--elevated"])
                .unwrap()
                .command,
            Some(Command::Sandbox(SandboxArgs {
                command: SandboxSubcommand::Setup(SandboxSetupArgs { elevated: true })
            }))
        ));

        let cli = Cli::try_parse_from([
            "phoenix",
            "sandbox",
            "run",
            "--sandbox",
            "read-only",
            "-C",
            ".",
            "--",
            "cargo",
            "--offline",
            "build",
        ])
        .unwrap();
        let Some(Command::Sandbox(args)) = cli.command else {
            panic!("expected sandbox");
        };
        let SandboxSubcommand::Run(run) = args.command else {
            panic!("expected run");
        };
        assert_eq!(run.scope, Some(SandboxMode::ReadOnly));
        assert_eq!(run.cd.as_deref(), Some(std::path::Path::new(".")));
        assert_eq!(run.command, vec!["cargo", "--offline", "build"]);

        assert!(Cli::try_parse_from(["phoenix", "sandbox", "run"]).is_err());
    }

    #[test]
    fn resume_parses_ids_prompts_and_last_all() {
        let cli = Cli::try_parse_from([
            "phoenix", "exec", "--json", "resume", "thr_1", "continue", "--all",
        ])
        .unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.json);
        let Some(ExecSubcommand::Resume(resume)) = args.command else {
            panic!("expected resume");
        };
        assert_eq!(resume.session_id.as_deref(), Some("thr_1"));
        assert_eq!(resume.prompt.as_deref(), Some("continue"));
        assert!(resume.all);
        assert!(!resume.last);

        // Flags after the subcommand land on the same globals.
        let cli = Cli::try_parse_from(["phoenix", "exec", "resume", "--last", "--json"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.json);
        let Some(ExecSubcommand::Resume(resume)) = args.command else {
            panic!("expected resume");
        };
        assert!(resume.last);
    }

    #[test]
    fn fork_requires_a_session_id() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "fork", "thr_1", "polish it"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        let Some(ExecSubcommand::Fork(fork)) = args.command else {
            panic!("expected fork");
        };
        assert_eq!(fork.session_id, "thr_1");
        assert_eq!(fork.prompt.as_deref(), Some("polish it"));

        assert!(Cli::try_parse_from(["phoenix", "exec", "fork"]).is_err());
    }

    #[test]
    fn prompts_that_look_like_subcommands_still_parse_as_prompts_after_double_dash() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "--", "resume"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.command.is_none());
        assert_eq!(args.prompt.as_deref(), Some("resume"));
    }

    #[test]
    fn review_parses_modes_and_rejects_conflicts() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "review", "--uncommitted"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        let Some(ExecSubcommand::Review(review)) = args.command else {
            panic!("expected review");
        };
        assert!(review.uncommitted);

        let cli = Cli::try_parse_from(["phoenix", "exec", "review", "--base", "main"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        let Some(ExecSubcommand::Review(review)) = args.command else {
            panic!("expected review");
        };
        assert_eq!(review.base.as_deref(), Some("main"));

        let cli = Cli::try_parse_from([
            "phoenix",
            "exec",
            "review",
            "--commit",
            "abc123",
            "--commit-title",
            "Fix retries",
        ])
        .unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        let Some(ExecSubcommand::Review(review)) = args.command else {
            panic!("expected review");
        };
        assert_eq!(review.commit.as_deref(), Some("abc123"));
        assert_eq!(review.commit_title.as_deref(), Some("Fix retries"));

        let cli =
            Cli::try_parse_from(["phoenix", "exec", "review", "look at the retry logic"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        let Some(ExecSubcommand::Review(review)) = args.command else {
            panic!("expected review");
        };
        assert_eq!(review.prompt.as_deref(), Some("look at the retry logic"));

        // Activation flags are mutually exclusive, and a custom prompt cannot be combined
        // with a diff mode.
        assert!(Cli::try_parse_from([
            "phoenix",
            "exec",
            "review",
            "--uncommitted",
            "--base",
            "main"
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "phoenix",
            "exec",
            "review",
            "--commit",
            "abc",
            "--uncommitted"
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "phoenix",
            "exec",
            "review",
            "--base",
            "main",
            "and check the tests"
        ])
        .is_err());
        // --commit-title only makes sense for --commit (matches Codex's `--commit-title`).
        assert!(
            Cli::try_parse_from(["phoenix", "exec", "review", "--commit-title", "Fix"]).is_err()
        );
        assert!(Cli::try_parse_from(["phoenix", "exec", "review", "--title", "Fix"]).is_err());
        // No mode parses; the runtime rejects it with Codex's guidance message.
        assert!(Cli::try_parse_from(["phoenix", "exec", "review"]).is_ok());
    }

    #[test]
    fn execpolicy_check_parses_rules_flags_and_a_trailing_command() {
        let cli = Cli::try_parse_from([
            "phoenix",
            "execpolicy",
            "check",
            "-r",
            "project.rules",
            "--resolve-host-executables",
            "--pretty",
            "git",
            "status",
            "--short",
        ])
        .unwrap();
        let Some(Command::Execpolicy(args)) = cli.command else {
            panic!("expected execpolicy");
        };
        let ExecpolicySubcommand::Check(check) = args.command;
        assert_eq!(check.rules, vec![PathBuf::from("project.rules")]);
        assert!(check.resolve_host_executables);
        assert!(check.pretty);
        assert_eq!(check.command, ["git", "status", "--short"]);

        // Rule files and the command are both required.
        assert!(Cli::try_parse_from(["phoenix", "execpolicy", "check", "git", "status"]).is_err());
        assert!(Cli::try_parse_from(["phoenix", "execpolicy", "check", "-r", "x.rules"]).is_err());
    }

    #[test]
    fn execpolicy_is_a_hidden_command() {
        use clap::CommandFactory;
        let mut command = Cli::command();
        let subcommand = command
            .find_subcommand_mut("execpolicy")
            .expect("execpolicy subcommand exists");
        assert!(subcommand.is_hide_set());
    }

    #[test]
    fn completion_and_doctor_parse() {
        let cli = Cli::try_parse_from(["phoenix", "completion"]).unwrap();
        let Some(Command::Completion(args)) = cli.command else {
            panic!("expected completion");
        };
        assert_eq!(args.shell, clap_complete::Shell::Bash);

        let cli = Cli::try_parse_from(["phoenix", "completion", "powershell"]).unwrap();
        let Some(Command::Completion(args)) = cli.command else {
            panic!("expected completion");
        };
        assert_eq!(args.shell, clap_complete::Shell::PowerShell);

        assert!(Cli::try_parse_from(["phoenix", "completion", "xonsh"]).is_err());

        let cli = Cli::try_parse_from(["phoenix", "doctor", "--json"]).unwrap();
        let Some(Command::Doctor(args)) = cli.command else {
            panic!("expected doctor");
        };
        assert!(args.json);
    }
}
