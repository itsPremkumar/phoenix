use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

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
    Serve(ServeArgs),
    #[command(visible_alias = "e")]
    Exec(ExecArgs),
    Apply(ApplyArgs),
    Features(FeaturesArgs),
    Capabilities(CapabilitiesArgs),
    Crates(CratesArgs),
    Bots(BotsArgs),
    Doctor(DoctorArgs),
    Config(ConfigArgs),
    Completion(CompletionArgs),
    #[command(hide = true)]
    Execpolicy(ExecpolicyArgs),
    Sandbox(SandboxArgs),
    Login(LoginArgs),
    Logout(LogoutArgs),
    Models(ModelsArgs),
    Plugins(PluginsArgs),
    Mcp(McpArgs),
    Board(BoardArgs),
    Kanban(KanbanArgs),
    Watch(WatchArgs),
    Queue(QueueArgs),
    AppServer(AppServerArgs),
    Trace(TraceArgs),
    Artifacts(ArtifactsArgs),
    Effects(EffectsArgs),
    Estop(EstopArgs),
    Repair(RepairArgs),
    Failures(FailuresArgs),
    Threads(ThreadsArgs),
    Sessions(SessionsArgs),
    Context(ContextArgs),
    Worktree(WorktreeArgs),
    Checkpoint(CheckpointArgs),
    Auth(AuthArgs),
    Evolution(EvolutionArgs),
    Harness(HarnessArgs),
    Skills(SkillsArgs),
    Memory(MemoryArgs),
    Letta(LettaArgs),
    Backup(DatabaseBackupArgs),
    Restore(DatabaseRestoreArgs),
    Db(DbArgs),
    #[command(visible_alias = "cron")]
    Automations(AutomationsArgs),
    Captures(CapturesArgs),
    Audit(AuditArgs),
    Secrets(SecretsArgs),
    Onboard(OnboardArgs),
    #[command(visible_alias = "recipes")]
    Recipe(RecipeArgs),
    Learn(LearnArgs),
    Jobs(JobsArgs),
    Insights(InsightsArgs),
    Acp {
        #[arg(long)]
        print_startup_config: bool,
    },
    Tui,
    #[command(visible_alias = "svc")]
    Service(ServiceArgs),
    Tray(TrayArgs),
}

#[derive(Debug, Args)]
pub struct TrayArgs {
    #[arg(long)]
    pub install: bool,
    #[arg(long)]
    pub uninstall: bool,
    #[arg(long)]
    pub status: bool,
    #[arg(long)]
    pub open: bool,
    #[arg(long)]
    pub quiet: bool,
}

#[derive(Debug, Args)]
pub struct ServiceArgs {
    #[command(subcommand)]
    pub command: ServiceSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum ServiceSubcommand {
    Run {
        #[arg(long)]
        no_restart: bool,
    },
    Install {
        #[arg(long)]
        system: bool,
        #[arg(long)]
        no_start: bool,
        #[arg(long)]
        print_only: bool,
        #[arg(long)]
        with_tray: bool,
    },
    Uninstall {
        #[arg(long)]
        system: bool,
        #[arg(long)]
        with_tray: bool,
    },
    Start,
    Stop,
    Restart,
    Status {
        #[arg(long)]
        json: bool,
    },
    Logs {
        #[arg(long, default_value_t = 50)]
        lines: usize,
    },
    Health,
    Ensure,
}

#[derive(Debug, Args)]
pub struct RecipeArgs {
    #[command(subcommand)]
    pub command: RecipeSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum RecipeSubcommand {
    List {
        #[arg(long)]
        json: bool,
    },
    Show {
        name: String,
        #[arg(long)]
        json: bool,
    },
    Validate {
        name: String,
    },
    Render {
        name: String,
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    Plan {
        name: String,
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    Run {
        name: String,
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        thread: Option<String>,
    },
    Resume {
        run_id: String,
        #[arg(long)]
        json: bool,
    },
    Runs {
        #[arg(long)]
        thread: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Create {
        title: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        directory: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct AcpArgs {}

#[derive(Debug, Args)]
pub struct SecretsArgs {
    #[command(subcommand)]
    pub command: SecretsSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum SecretsSubcommand {
    Validate {
        path: PathBuf,
    },
    Apply {
        path: PathBuf,
        #[arg(long)]
        scrub: bool,
        #[arg(long)]
        dry_run: bool,
    },
    Plan {
        provider: String,
        #[arg(long)]
        from_env: String,
        #[arg(long, default_value = "phoenix-secrets.plan.json")]
        output: PathBuf,
    },
}

#[derive(Debug, Args)]
pub struct AuditArgs {
    #[command(subcommand)]
    pub command: AuditSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum AuditSubcommand {
    List {
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Show {
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct CapturesArgs {
    #[command(subcommand)]
    pub command: CapturesSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum CapturesSubcommand {
    List {
        #[arg(long)]
        json: bool,
    },
    Show {
        id: String,
    },
    Coverage,
    Clear,
}

#[derive(Debug, Args)]
pub struct AutomationsArgs {
    #[command(subcommand)]
    pub command: AutomationsSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum AutomationsSubcommand {
    List {
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    Add(Box<AutomationAddArgs>),
    Show {
        id: String,
        #[arg(long)]
        json: bool,
    },
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    Remove {
        id: String,
    },
    Run {
        id: String,
    },
    Runs {
        id: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Args)]
#[command(group = clap::ArgGroup::new("schedule").required(true).multiple(false))]
#[command(group = clap::ArgGroup::new("payload").required(true).multiple(false))]
pub struct AutomationAddArgs {
    #[arg(long)]
    pub name: String,
    #[arg(long, group = "schedule")]
    pub cron: Option<String>,
    #[arg(long, group = "schedule")]
    pub at: Option<String>,
    #[arg(long, group = "schedule")]
    pub every: Option<String>,
    #[arg(long, group = "payload")]
    pub system_event: Option<String>,
    #[arg(long, group = "payload")]
    pub message: Option<String>,
    #[arg(long, num_args = 1.., group = "payload")]
    pub command: Vec<String>,
    #[arg(long, default_value = "isolated")]
    pub session: String,
    #[arg(long)]
    pub thread: Option<String>,
    #[arg(long, value_delimiter = ',')]
    pub tools: Vec<String>,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long)]
    pub keep_after_run: bool,
}

#[derive(Debug, Args)]
pub struct OnboardArgs {
    #[arg(long)]
    pub force: bool,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long, default_value = "phoenix.toml")]
    pub output: PathBuf,
    #[arg(long)]
    pub no_verify: bool,
    #[arg(long)]
    pub wizard: bool,
}

#[derive(Debug, Args)]
pub struct HarnessArgs {
    #[command(subcommand)]
    pub command: HarnessSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum HarnessSubcommand {
    Run {
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        substrate: Option<String>,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        benchmark: Option<String>,
        #[arg(long)]
        subset: Option<String>,
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        #[arg(long)]
        k: Option<usize>,
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        #[arg(long, default_value_t = 1)]
        probes: usize,
        #[arg(long)]
        max_usd: Option<f64>,
        #[arg(long)]
        seed: Option<i64>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        tasks: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        rubric: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        selector_model: Option<String>,
        #[arg(long)]
        runs: Option<String>,
        #[arg(long)]
        library: Option<String>,
    },
    Check {
        #[arg(long)]
        tasks: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        substrate: Option<String>,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        k: Option<usize>,
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        #[arg(long)]
        runs: Option<String>,
        #[arg(long)]
        library: Option<String>,
    },
    Demo {
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        benchmark: Option<String>,
        #[arg(long)]
        subset: Option<String>,
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        #[arg(long)]
        k: Option<usize>,
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        #[arg(long)]
        tasks: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        runs: Option<String>,
        #[arg(long)]
        library: Option<String>,
    },
    Sweep {
        #[arg(long)]
        substrate: Option<String>,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        benchmark: Option<String>,
        #[arg(long)]
        subset: Option<String>,
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        #[arg(long)]
        k: Option<usize>,
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        #[arg(long, default_value_t = 1)]
        probes: usize,
        #[arg(long)]
        max_usd: Option<f64>,
        #[arg(long)]
        seed: Option<i64>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long, value_delimiter = ',')]
        only_tasks: Option<Vec<String>>,
        #[arg(long)]
        max_tasks: Option<usize>,
        #[arg(long)]
        tasks: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        rubric: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        selector_model: Option<String>,
        #[arg(long)]
        runs: Option<String>,
        #[arg(long)]
        library: Option<String>,
    },
    Report {
        #[arg(long)]
        tasks: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long, default_value_t = false)]
        bases: bool,
        #[arg(long)]
        runs: Option<String>,
        #[arg(long)]
        library: Option<String>,
    },
    Library {
        #[arg(long)]
        domain: String,
        #[arg(long, default_value = "agg")]
        mode: String,
        #[arg(long)]
        library: Option<String>,
    },
    Validate {
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        tasks: Option<String>,
    },
    Tasks {
        #[arg(long, default_value = "jb")]
        benchmark: String,
        #[arg(long)]
        subset: Option<String>,
        #[arg(long, default_value = "vendor/datasets")]
        dataset_root: String,
        #[arg(long, default_value = "all")]
        split: String,
        #[arg(long)]
        split_file: Option<String>,
    },
    Config {
        #[arg(long)]
        k: Option<usize>,
        #[arg(long, value_delimiter = ',')]
        modes: Option<Vec<String>>,
        #[arg(long)]
        runs: Option<String>,
        #[arg(long)]
        library: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct EvolutionArgs {
    #[command(subcommand)]
    pub command: EvolutionSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum EvolutionSubcommand {
    List {
        #[arg(long)]
        json: bool,
    },
    Show {
        experiment_id: String,
    },
    Candidates {
        experiment_id: String,
    },
    Start {
        #[arg(long, default_value = "skill")]
        kind: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        dataset_source: Option<String>,
        #[arg(long)]
        dataset: Option<String>,
        #[arg(long)]
        iterations: Option<usize>,
        #[arg(long)]
        population_size: Option<usize>,
        #[arg(long)]
        baseline: Option<String>,
    },
    Approve {
        experiment_id: String,
        #[arg(long)]
        candidate_id: Option<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    Promote {
        experiment_id: String,
        #[arg(long)]
        candidate_id: Option<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    Rollback {
        experiment_id: String,
        #[arg(long)]
        version: Option<i64>,
        #[arg(long)]
        reason: Option<String>,
    },
    Report {
        experiment_id: String,
    },
    Config,
    Targets,
}

#[derive(Debug, Args)]
pub struct AuthArgs {
    #[command(subcommand)]
    pub command: AuthSubcommand,
    #[arg(long, global = true)]
    pub email: Option<String>,
    #[arg(long, global = true)]
    pub password: Option<String>,
    #[arg(long, global = true)]
    pub display_name: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum AuthSubcommand {
    Status,
    Init,
    Login,
    Logout,
    Token(AuthTokenArgs),
    Tokens,
    Revoke(AuthRevokeArgs),
    Whoami,
}

#[derive(Debug, Args)]
pub struct AuthTokenArgs {
    #[arg(long)]
    pub name: Option<String>,
    #[arg(long = "scope")]
    pub scope: Vec<String>,
    #[arg(long)]
    pub expires_in_days: Option<i64>,
}

#[derive(Debug, Args)]
pub struct AuthRevokeArgs {
    #[arg(value_name = "TOKEN_ID")]
    pub token_id: String,
}

#[derive(Debug, Args)]
pub struct SkillsArgs {
    #[command(subcommand)]
    pub command: SkillsSubcommand,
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
    Surreal(SurrealMemoryArgs),
    Pending,
    Approve(MemoryProposalArgs),
    Reject(MemoryProposalArgs),
    List(MemoryListArgs),
    Recall(MemoryRecallArgs),
    Types,
    Overview(MemoryScopeArgs),
    #[command(subcommand)]
    Preferences(MemoryPreferenceSubcommand),
    Graph(MemoryIdArgs),
    Conflicts(MemoryScopeArgs),
    ResolveConflict(MemoryResolveArgs),
    Consolidate(MemoryScopeArgs),
    Export(MemoryScopeArgs),
    Import(MemoryImportArgs),
    Backup(MemoryBackupArgs),
    Restore(MemoryRestoreArgs),
    Benchmark(MemoryBenchmarkArgs),
    Reinforce(MemoryIdArgs),
    Outcome(MemoryOutcomeArgs),
    Summarize(MemorySummarizeArgs),
    Decay(MemoryScopeArgs),
    Health(MemoryScopeArgs),
    Plan(MemoryScopeArgs),
    Proposals(MemoryScopeArgs),
    Decide(MemoryDecideArgs),
    Dream(MemoryScopeArgs),
    Consensus(MemoryScopeArgs),
    #[command(subcommand)]
    Belief(MemoryBeliefSubcommand),
    #[command(subcommand)]
    Experience(MemoryExperienceSubcommand),
    Repair(MemoryScopeArgs),
}

#[derive(Debug, Args)]
pub struct SurrealMemoryArgs {
    #[command(subcommand)]
    pub command: SurrealMemorySubcommand,
}

#[derive(Debug, Subcommand)]
pub enum SurrealMemorySubcommand {
    Status,
    List {
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "workspace")]
        scope: String,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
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
    Recall {
        query: String,
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "workspace")]
        scope: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    Forget {
        record_id: String,
        #[arg(long)]
        owner: String,
    },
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

#[derive(Debug, Args)]
pub struct LettaArgs {
    #[command(subcommand)]
    pub command: LettaSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum LettaSubcommand {
    Status,
    Blocks(LettaScopeArgs),
    Block(LettaLabelArgs),
    Set(LettaSetArgs),
    Revisions(LettaLabelArgs),
    Memfs(LettaScopeArgs),
    Sync(LettaScopeArgs),
    Commits(LettaScopeArgs),
    Subagents,
    Commands,
    Expand(LettaExpandArgs),
    Search(LettaSearchArgs),
    Dream(LettaScopeArgs),
    Proposals(LettaScopeArgs),
    Decide(LettaDecideArgs),
    Mods,
}

#[derive(Debug, Args)]
pub struct LettaScopeArgs {
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct LettaLabelArgs {
    pub label: String,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct LettaSetArgs {
    pub label: String,
    pub value: String,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub limit: Option<usize>,
    #[arg(long)]
    pub read_only: bool,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct LettaExpandArgs {
    pub name: String,
    #[arg(trailing_var_arg = true)]
    pub arguments: Vec<String>,
}

#[derive(Debug, Args)]
pub struct LettaSearchArgs {
    pub query: String,
    #[arg(long, default_value = "lexical")]
    pub mode: String,
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct LettaDecideArgs {
    pub id: String,
    pub decision: String,
    #[arg(long)]
    pub scope: Option<String>,
    /// Replacement text, required for a `revised` decision.
    #[arg(long)]
    pub value: Option<String>,
}

#[derive(Debug, Args)]
pub struct DatabaseBackupArgs {
    pub path: String,
}

#[derive(Debug, Args)]
pub struct DatabaseRestoreArgs {
    pub path: String,
    /// Not supported: the running SurrealDB server owns the datastore.
    /// Restore into a new database name, then update [database.surreal]
    /// database and restart Phoenix.
    #[arg(long)]
    pub activate: bool,
}

#[derive(Debug, Args)]
pub struct DbArgs {
    #[command(subcommand)]
    pub command: DbSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum DbSubcommand {
    /// Report the database's applied migrations and whether this binary can use it (read-only).
    Status,
    /// Apply pending schema migrations with the same runner the server uses.
    Migrate {
        /// Write a verified logical backup to this directory before applying anything.
        #[arg(long)]
        backup: Option<String>,
        /// Apply without taking a backup (refused unless this is set or --backup is given).
        #[arg(long)]
        no_backup: bool,
    },
}

#[derive(Debug, Args)]
pub struct MemoryDecideArgs {
    pub id: String,
    #[arg(long, default_value = "apply")]
    pub action: String,
    #[arg(long)]
    pub note: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum MemoryBeliefSubcommand {
    List(MemoryScopeArgs),
    Claim(MemoryBeliefClaimArgs),
    Retract(MemoryIdArgs),
}

#[derive(Debug, Args)]
pub struct MemoryBeliefClaimArgs {
    pub proposition: String,
    #[arg(long)]
    pub subject: Option<String>,
    #[arg(long, default_value_t = 0.6)]
    pub confidence: f64,
    #[arg(long)]
    pub reason: Option<String>,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum MemoryExperienceSubcommand {
    List(MemoryScopeArgs),
    Record(MemoryExperienceRecordArgs),
    Outcome(MemoryExperienceOutcomeArgs),
}

#[derive(Debug, Args)]
pub struct MemoryExperienceRecordArgs {
    pub situation: String,
    pub action: String,
    #[arg(long, default_value = "recorded")]
    pub outcome: String,
    #[arg(long, default_value_t = true)]
    pub success: bool,
    #[arg(long, default_value_t = 2)]
    pub min_evidence: i64,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct MemoryExperienceOutcomeArgs {
    pub id: String,
    #[arg(long, default_value_t = true)]
    pub success: bool,
}

#[derive(Debug, Args)]
pub struct MemoryBackupArgs {
    pub path: String,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct MemoryRestoreArgs {
    pub path: String,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct MemoryBenchmarkArgs {
    #[arg(long, default_value_t = 200)]
    pub records: usize,
    #[arg(long, default_value_t = 20)]
    pub topics: usize,
    #[arg(long, default_value_t = 40)]
    pub queries: usize,
    #[arg(long, default_value_t = 10)]
    pub top_k: usize,
    #[arg(long, default_value_t = true)]
    pub cleanup: bool,
    #[arg(long)]
    pub verbose: bool,
}

#[derive(Debug, Args)]
pub struct MemoryOutcomeArgs {
    pub id: String,
    #[arg(long)]
    pub success: bool,
}

#[derive(Debug, Args)]
pub struct MemorySummarizeArgs {
    pub thread_id: String,
    #[arg(long)]
    pub scope: Option<String>,
    #[arg(long, default_value_t = 40)]
    pub turns: usize,
}

#[derive(Debug, Args)]
pub struct MemoryListArgs {
    #[arg(long)]
    pub scope: Option<String>,
    #[arg(long)]
    pub memory_type: Option<String>,
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
}

#[derive(Debug, Args)]
pub struct MemoryScopeArgs {
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Args)]
pub struct MemoryRecallArgs {
    pub query: String,
    #[arg(long)]
    pub scope: Option<String>,
    #[arg(long)]
    pub memory_type: Option<String>,
    #[arg(long, default_value_t = 10)]
    pub limit: usize,
}

#[derive(Debug, Args)]
pub struct MemoryIdArgs {
    pub id: String,
}

#[derive(Debug, Args)]
pub struct MemoryResolveArgs {
    pub id: String,
    #[arg(long)]
    pub keep: String,
    #[arg(long)]
    pub refute: String,
    #[arg(long)]
    pub resolution: Option<String>,
}

#[derive(Debug, Args)]
pub struct MemoryImportArgs {
    pub path: String,
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum MemoryPreferenceSubcommand {
    List(MemoryScopeArgs),
    Set(MemoryPreferenceSetArgs),
    Remove(MemoryIdArgs),
}

#[derive(Debug, Args)]
pub struct MemoryPreferenceSetArgs {
    pub key: String,
    pub value: String,
    #[arg(long, default_value = "user")]
    pub subject: String,
    #[arg(long)]
    pub scope: Option<String>,
    #[arg(long, default_value = "normal")]
    pub sensitivity: String,
}

#[derive(Debug, Subcommand)]
pub enum SkillsSubcommand {
    List,
    Catalogue,
    Pending,
    Approve(SkillNameArgs),
    Reject(SkillNameArgs),
    Pin(SkillNameArgs),
    Unpin(SkillNameArgs),
    Adopt(SkillNameArgs),
    Archive(SkillNameArgs),
    Restore(SkillNameArgs),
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
    #[arg(long)]
    pub run: Option<String>,
    #[arg(long, default_value_t = 200)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum JobsSubcommand {
    List,
    Show {
        id: String,
    },
    Add {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        prompt: String,
        #[arg(long)]
        schedule: String,
    },
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    Remove {
        id: String,
    },
    Runs {
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct LearnArgs {
    #[command(subcommand)]
    pub command: LearnSubcommand,
    #[arg(long)]
    pub workspace: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum LearnSubcommand {
    CuratorStatus,
    CuratorRun {
        #[arg(long)]
        stale_days: Option<i64>,
    },
    Backups,
    Restore {
        #[arg(long)]
        backup: String,
        #[arg(long)]
        skill: String,
    },
    Ledger,
    Graph,
    Prompt {
        request: String,
    },
}

#[derive(Debug, Args)]
pub struct SkillNameArgs {
    pub name: String,
}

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
    Status(SandboxStatusArgs),
    Setup(SandboxSetupArgs),
    Uninstall,
    Run(SandboxRunArgs),
}

#[derive(Debug, Args)]
pub struct SandboxSetupArgs {
    #[arg(long)]
    pub elevated: bool,
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    #[arg(long = "provider", default_value = "default")]
    pub provider: String,
    #[arg(long = "api-key")]
    pub api_key: Option<String>,
}

#[derive(Debug, Args)]
pub struct LogoutArgs {
    #[arg(long = "provider", default_value = "default")]
    pub provider: String,
}

#[derive(Debug, Args)]
pub struct ModelsListArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct AppServerArgs {
    #[arg(long = "print-startup-config")]
    pub print_startup_config: bool,
    #[arg(long)]
    pub client: bool,
    #[arg(long)]
    pub contracts: bool,
    #[arg(long = "daemon", value_name = "SOCKET")]
    pub daemon: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct TraceArgs {
    pub thread_id: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ArtifactsArgs {
    pub path: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct FailuresArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct EffectsArgs {
    #[command(subcommand)]
    pub command: EffectsSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum EffectsSubcommand {
    List {
        #[arg(long)]
        json: bool,
    },
    Reconcile {
        id: String,
        verdict: String,
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct EstopArgs {
    #[command(subcommand)]
    pub command: EstopSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum EstopSubcommand {
    Status {
        #[arg(long)]
        json: bool,
    },
    Raise {
        reason: String,
        #[arg(long, default_value = "global")]
        scope: String,
    },
    Clear {
        id: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct RepairArgs {
    #[command(subcommand)]
    pub command: RepairSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum RepairSubcommand {
    Queue {
        #[arg(long)]
        json: bool,
    },
    Resolve {
        id: String,
        resolution: String,
    },
    Classify {
        output: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct CheckpointArgs {
    #[command(subcommand)]
    pub command: CheckpointSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum CheckpointSubcommand {
    Create {
        id: String,
        #[arg(long, default_value = "phoenix checkpoint")]
        message: String,
    },
    List {
        #[arg(long)]
        json: bool,
    },
    Diff {
        id: String,
    },
    Restore {
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct QueueArgs {
    pub thread_id: String,
    pub message: Option<String>,
    #[arg(long)]
    pub list: bool,
}

#[derive(Debug, Args)]
pub struct FeaturesArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct CapabilitiesArgs {
    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    pub deep: bool,
    /// Acknowledge that the mutating probes may write to the target service;
    /// use it only against a disposable staging instance
    #[arg(long)]
    pub allow_mutating_probes: bool,
}

#[derive(Debug, Args)]
pub struct CratesArgs {
    #[arg(long)]
    pub role: Option<String>,
    #[arg(long)]
    pub status: Option<String>,
    #[arg(long)]
    pub concern: Option<String>,
    #[arg(long)]
    pub shadows: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BotsArgs {
    #[command(subcommand)]
    pub command: BotsSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum BotsSubcommand {
    List(BotsListArgs),
    Show(BotsShowArgs),
    Health(BotsHealthArgs),
    Capabilities(BotsCapabilitiesArgs),
    Performance(BotsPerformanceArgs),
    Inbox(BotsInboxArgs),
    Routines(BotsRoutinesArgs),
}

#[derive(Debug, Args)]
pub struct BotsListArgs {
    #[arg(long)]
    pub state: Option<String>,
    #[arg(long)]
    pub department: Option<String>,
    #[arg(long)]
    pub limit: Option<usize>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BotsShowArgs {
    #[arg(value_name = "BOT")]
    pub id: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BotsHealthArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BotsCapabilitiesArgs {
    #[arg(value_name = "BOT")]
    pub id: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BotsPerformanceArgs {
    #[arg(value_name = "BOT")]
    pub id: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BotsInboxArgs {
    #[arg(value_name = "BOT")]
    pub id: String,
    #[arg(long)]
    pub all: bool,
    #[arg(long)]
    pub limit: Option<usize>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BotsRoutinesArgs {
    #[arg(value_name = "BOT")]
    pub id: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct WatchArgs {
    #[arg(value_name = "PATH")]
    pub paths: Vec<PathBuf>,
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
    List(BoardListArgs),
    Post(BoardPostArgs),
}

#[derive(Debug, Args)]
pub struct BoardListArgs {
    #[arg(long)]
    pub thread: Option<String>,
    #[arg(long)]
    pub task: Option<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BoardPostArgs {
    #[arg(long)]
    pub thread: Option<String>,
    #[arg(long)]
    pub task: Option<String>,
    #[arg(long, default_value = "general")]
    pub topic: String,
    #[arg(long)]
    pub from: Option<String>,
    pub content: String,
}

#[derive(Debug, Args)]
pub struct KanbanArgs {
    #[command(subcommand)]
    pub command: KanbanSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum KanbanSubcommand {
    List(KanbanListArgs),
    Add(KanbanAddArgs),
    Move(KanbanMoveArgs),
    Assign(KanbanAssignArgs),
    Show(KanbanShowArgs),
    Goal(KanbanGoalArgs),
}

#[derive(Debug, Args)]
pub struct KanbanListArgs {
    #[arg(long)]
    pub goal: Option<String>,
    #[arg(long)]
    pub state: Option<String>,
    #[arg(long, default_value_t = 200)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanAddArgs {
    pub title: String,
    #[arg(long)]
    pub goal: Option<String>,
    #[arg(long)]
    pub goal_title: Option<String>,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long, default_value = "pending")]
    pub state: String,
    #[arg(long, default_value_t = 0)]
    pub priority: i64,
    #[arg(long)]
    pub role: Option<String>,
    #[arg(long)]
    pub acceptance: Option<String>,
    #[arg(long, default_value_t = 1)]
    pub max_attempts: i64,
    #[arg(long)]
    pub owner: Option<String>,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanMoveArgs {
    pub task: String,
    pub state: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanAssignArgs {
    pub task: String,
    #[arg(long)]
    pub owner: Option<String>,
    #[arg(long)]
    pub clear: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanShowArgs {
    pub task: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct KanbanGoalArgs {
    pub title: String,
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
    List(PluginsListArgs),
    Packages {
        #[arg(long)]
        json: bool,
    },
    Search {
        query: String,
        #[arg(long)]
        json: bool,
    },
    Install {
        path: PathBuf,
    },
    Verify {
        id: String,
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    Upgrade {
        id: String,
        path: PathBuf,
    },
    Remove {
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
    List(McpListArgs),
    Refresh(McpRefreshArgs),
    Resources(McpResourcesArgs),
    Serve,
    Call(McpCallArgs),
}

#[derive(Debug, Args)]
pub struct McpResourcesArgs {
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
    pub server: String,
    pub tool: String,
    pub arguments: Option<String>,
}

#[derive(Debug, Args)]
pub struct ThreadsArgs {
    #[command(subcommand)]
    pub command: Option<ThreadsSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum ThreadsSubcommand {
    List(ThreadsListArgs),
    Show(ThreadsShowArgs),
    Archive(ThreadsArchiveArgs),
    Unarchive(ThreadsArchiveArgs),
    Delete(ThreadsDeleteArgs),
    Export(ThreadsExportArgs),
    Import(ThreadsImportArgs),
}

#[derive(Debug, Args)]
pub struct ThreadsExportArgs {
    pub thread_id: String,
    #[arg(long, default_value = "markdown")]
    pub format: String,
    #[arg(long, short)]
    pub output: Option<String>,
}

#[derive(Debug, Args)]
pub struct ThreadsImportArgs {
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

#[derive(Debug, Args)]
pub struct SessionsArgs {
    #[command(subcommand)]
    pub command: Option<SessionsSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum SessionsSubcommand {
    List(SessionsListArgs),
    Messages(SessionsListArgs),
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

#[derive(Debug, Args)]
pub struct ContextArgs {
    #[command(subcommand)]
    pub command: Option<ContextSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum ContextSubcommand {
    List(ContextListArgs),
    Show(ContextShowArgs),
    Search(ContextSearchArgs),
}

#[derive(Debug, Args)]
pub struct ContextListArgs {
    #[arg(long)]
    pub thread: String,
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ContextShowArgs {
    #[arg(long)]
    pub thread: String,
    #[arg(long)]
    pub window: i64,
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
    #[arg(long, default_value_t = 100)]
    pub limit: usize,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ContextSearchArgs {
    #[arg(long)]
    pub thread: String,
    pub query: String,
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
    Create(WorktreeCreateArgs),
    List,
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
    List(ModelsListArgs),
    Providers(ModelsListArgs),
}

#[derive(Debug, Args)]
pub struct SandboxStatusArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct SandboxRunArgs {
    #[arg(short = 's', long = "sandbox", value_enum, value_name = "MODE")]
    pub scope: Option<SandboxMode>,

    #[arg(short = 'C', long = "cd", value_name = "DIR")]
    pub cd: Option<PathBuf>,

    #[arg(long = "ignore-user-config")]
    pub ignore_user_config: bool,

    #[arg(long = "strict-config")]
    pub strict_config: bool,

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
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
#[command(
    about = "Validate or inspect Phoenix configuration files",
    long_about = "Validate configuration files or print the effective configuration. \
Use --profile NAME (or PHOENIX_PROFILE) to select config/profiles/NAME.toml; \
when that file is missing, built-in defaults are used."
)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum ConfigSubcommand {
    /// Validate config files and print a per-file PASS/FAIL summary
    Validate(ConfigValidateArgs),
    /// Print the effective configuration to stdout (TOML)
    Dump(ConfigDumpArgs),
    /// Inspect and validate the editable runtime model configuration
    Models(ConfigModelsArgs),
}

#[derive(Debug, Args)]
pub struct ConfigValidateArgs {
    /// Profile name (PHOENIX_PROFILE); `config/profiles/<NAME>.toml` is validated when present, otherwise defaults apply
    #[arg(long, env = "PHOENIX_PROFILE", value_name = "NAME")]
    pub profile: Option<String>,
}

#[derive(Debug, Args)]
pub struct ConfigDumpArgs {
    /// Print the effective (merged) configuration — the default behaviour of `dump`
    #[arg(long)]
    pub effective: bool,
    /// Also write the dump to this path (defaults to .phoenix/effective-config.toml when omitted)
    #[arg(
        long,
        value_name = "PATH",
        num_args = 0..=1,
        default_missing_value = ".phoenix/effective-config.toml"
    )]
    pub output: Option<PathBuf>,
    /// Profile name (PHOENIX_PROFILE); `config/profiles/<NAME>.toml` is shown when present, otherwise defaults apply
    #[arg(long, env = "PHOENIX_PROFILE", value_name = "NAME")]
    pub profile: Option<String>,
}

/// Arguments for `phoenix config models` (additive Wave 1 CLI surface).
#[derive(Debug, Args)]
pub struct ConfigModelsArgs {
    #[command(subcommand)]
    pub command: ConfigModelsSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum ConfigModelsSubcommand {
    /// List configured models and aliases
    List(ConfigModelsListArgs),
    /// Show one resolved model or alias
    Show(ConfigModelsTargetArgs),
    /// Show the resolution trace and provenance for one model or alias
    Explain(ConfigModelsTargetArgs),
    /// Validate the editable model/provider/operator TOML files
    Validate(ConfigModelsValidateArgs),
    /// Show generation, status and last error from a running host
    Status(ConfigModelsJsonArgs),
    /// Ask a running host to reload the model configuration
    Reload(ConfigModelsReloadArgs),
    /// Regenerate the deterministic JSON artifacts (or check their hashes)
    Build(ConfigModelsBuildArgs),
    /// Report env names, drift, caps, aliases and freshness
    Doctor(ConfigModelsJsonArgs),
}

#[derive(Debug, Args)]
pub struct ConfigModelsListArgs {
    /// Profile name (PHOENIX_PROFILE)
    #[arg(long, env = "PHOENIX_PROFILE", value_name = "NAME")]
    pub profile: Option<String>,
    /// Emit JSON instead of a table
    #[arg(long)]
    pub json: bool,
    /// Include source provenance for each entry
    #[arg(long)]
    pub source: bool,
}

#[derive(Debug, Args)]
pub struct ConfigModelsTargetArgs {
    /// A canonical model id or a configured alias
    #[arg(value_name = "ID_OR_ALIAS")]
    pub target: String,
    /// Emit JSON instead of a table
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ConfigModelsValidateArgs {
    /// Emit the pure-Rust validator result as JSON (additive; legacy output unchanged)
    #[arg(long)]
    pub json: bool,
    /// Validate this file instead of the discovered authority files
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
    /// Treat warnings and generated-artifact drift as errors (unsupported; rejected at runtime)
    #[arg(long, hide = true)]
    pub strict: bool,
    /// Check that every api_key_env name is present in the process environment (unsupported; rejected at runtime)
    #[arg(long, hide = true)]
    pub check_env: bool,
}

#[derive(Debug, Args)]
pub struct ConfigModelsJsonArgs {
    /// Emit JSON instead of a table
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ConfigModelsReloadArgs {
    /// Maximum time to wait for a running host to acknowledge the reload
    #[arg(long, default_value_t = 2000, value_name = "MILLISECONDS")]
    pub wait_ms: u64,
}

#[derive(Debug, Args)]
pub struct ConfigModelsBuildArgs {
    /// Check that committed artifacts are byte-identical instead of rewriting them
    #[arg(long)]
    pub check: bool,
}

#[derive(Debug, Args)]
pub struct CompletionArgs {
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
    #[command(name = "check")]
    Check(ExecPolicyCheckArgs),
}

#[derive(Debug, Args)]
pub struct ExecPolicyCheckArgs {
    #[arg(short = 'r', long = "rules", value_name = "PATH", required = true)]
    pub rules: Vec<PathBuf>,

    #[arg(long)]
    pub pretty: bool,

    #[arg(long)]
    pub resolve_host_executables: bool,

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
    #[arg(value_name = "TASK_ID")]
    pub task_id: String,

    #[arg(short = 'C', long = "cd", value_name = "DIR")]
    pub cd: Option<PathBuf>,

    #[arg(long = "ignore-user-config")]
    pub ignore_user_config: bool,

    #[arg(long = "strict-config")]
    pub strict_config: bool,
}

#[derive(Debug, Args)]
pub struct ExecArgs {
    #[command(subcommand)]
    pub command: Option<ExecSubcommand>,

    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,

    #[arg(long = "json", alias = "experimental-json", global = true)]
    pub json: bool,

    #[arg(long = "color", value_enum, default_value_t = ColorChoice::Auto, global = true)]
    pub color: ColorChoice,

    #[arg(
        short = 'o',
        long = "output-last-message",
        value_name = "FILE",
        global = true
    )]
    pub output_last_message: Option<PathBuf>,

    #[arg(long = "ephemeral", global = true)]
    pub ephemeral: bool,

    #[arg(short = 'm', long = "model", global = true)]
    pub model: Option<String>,

    #[arg(long = "reasoning-effort", value_name = "LEVEL", global = true)]
    pub reasoning_effort: Option<String>,

    #[arg(long = "ide-context", value_name = "FILE", global = true)]
    pub ide_context: Option<PathBuf>,

    #[arg(short = 'C', long = "cd", value_name = "DIR", global = true)]
    pub cd: Option<PathBuf>,

    #[arg(long = "add-dir", value_name = "DIR", global = true)]
    pub add_dirs: Vec<PathBuf>,

    #[arg(short = 'p', long = "profile", value_name = "NAME", global = true)]
    pub profile: Option<String>,

    #[arg(long = "oss", global = true)]
    pub oss: bool,

    #[arg(
        long = "local-provider",
        value_name = "NAME",
        value_enum,
        global = true
    )]
    pub local_provider: Option<LocalProvider>,

    #[arg(long = "ignore-user-config", global = true)]
    pub ignore_user_config: bool,

    #[arg(long = "strict-config", global = true)]
    pub strict_config: bool,

    #[arg(long = "ignore-rules", global = true)]
    pub ignore_rules: bool,

    #[arg(
        short = 's',
        long = "sandbox",
        value_enum,
        value_name = "MODE",
        global = true
    )]
    pub sandbox: Option<SandboxMode>,

    #[arg(
        long = "dangerously-bypass-approvals-and-sandbox",
        alias = "yolo",
        global = true
    )]
    pub bypass_approvals_and_sandbox: bool,

    #[arg(
        long = "approve-for-me",
        alias = "not-so-yolo",
        global = true,
        conflicts_with_all = ["sandbox", "bypass_approvals_and_sandbox"]
    )]
    pub approve_for_me: bool,

    #[arg(
        long = "permission-mode",
        value_name = "MODE",
        global = true,
        value_parser = parse_permission_mode
    )]
    pub permission_mode: Option<phoenix_security::trust::SessionMode>,

    #[arg(long = "session-name", value_name = "NAME", global = true)]
    pub session_name: Option<String>,

    #[arg(short = 'i', long = "image", value_name = "FILE", global = true)]
    pub images: Vec<PathBuf>,

    #[arg(short = 'c', long = "config", value_name = "KEY=VALUE", global = true)]
    pub config_overrides: Vec<String>,

    #[arg(long = "worktree", value_name = "NAME", global = true)]
    pub worktree: Option<String>,

    #[arg(long = "output-schema", value_name = "FILE", global = true)]
    pub output_schema: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum ExecSubcommand {
    Resume(ResumeArgs),
    Fork(ForkArgs),
    Review(ReviewArgs),
}

#[derive(Debug, Args)]
pub struct ReviewArgs {
    #[arg(long, conflicts_with_all = ["base", "commit", "prompt"])]
    pub uncommitted: bool,

    #[arg(long, value_name = "BRANCH", conflicts_with_all = ["uncommitted", "commit", "prompt"])]
    pub base: Option<String>,

    #[arg(long, value_name = "SHA", conflicts_with_all = ["uncommitted", "base", "prompt"])]
    pub commit: Option<String>,

    #[arg(long, value_name = "TITLE", requires = "commit")]
    pub commit_title: Option<String>,

    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,
}

#[derive(Debug, Args)]
pub struct ResumeArgs {
    #[arg(value_name = "SESSION_ID")]
    pub session_id: Option<String>,

    #[arg(long = "last")]
    pub last: bool,

    #[arg(long = "all")]
    pub all: bool,

    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,
}

#[derive(Debug, Args)]
pub struct ForkArgs {
    #[arg(value_name = "SESSION_ID")]
    pub session_id: String,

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
        assert!(
            Cli::try_parse_from(["phoenix", "exec", "review", "--commit-title", "Fix"]).is_err()
        );
        assert!(Cli::try_parse_from(["phoenix", "exec", "review", "--title", "Fix"]).is_err());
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
