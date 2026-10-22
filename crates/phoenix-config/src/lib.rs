//! Typed configuration with environment-aware credential resolution.
//!
//! Configuration is loaded from a single TOML file and validated eagerly. Secrets referenced
//! via `env:VAR`, `$VAR` or `file:/path` are resolved at load time so that runtime code never
//! holds raw credential strings.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use phoenix_core::{Budget, Capabilities, Pricing, ProcessSandboxMode, ProviderKind};
use phoenix_hooks::HookConfig;
use phoenix_mcp::McpServerConfig;
use phoenix_plugins::PluginActivation;
use phoenix_security::Secret;

/// Custom (de)serialization for credentials in config files: resolves env/file references on
/// load, redacts on save.
pub mod serde_secret {
    use super::*;

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Secret, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Secret::resolve(&raw).map_err(serde::de::Error::custom)
    }

    pub fn serialize<S: Serializer>(_value: &Secret, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("***")
    }
}

/// Optional secret field encoding for server credentials.
pub mod serde_optional_secret {
    use super::*;

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Secret>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|raw| Secret::resolve(&raw).map_err(serde::de::Error::custom))
            .transpose()
    }

    pub fn serialize<S: Serializer>(
        value: &Option<Secret>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(_) => serializer.serialize_some("***"),
            None => serializer.serialize_none(),
        }
    }
}

/// High-level Phoenix configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub database: DatabaseConfig,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub models: Vec<ModelConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(default)]
    pub tools: ToolsConfig,
    #[serde(default)]
    pub agent: AgentConfig,
    #[serde(default)]
    pub memory: MemoryConfig,
    #[serde(default)]
    pub security: SecurityConfig,
    #[serde(default)]
    pub observability: ObservabilityConfig,
    #[serde(default)]
    pub python: PythonConfig,
    #[serde(default)]
    pub orchestrator: OrchestratorConfig,
    #[serde(default)]
    pub auth: AuthConfig,
    /// Skill curation and runtime mutation settings.
    #[serde(default)]
    pub skills: SkillsConfig,
    /// Background learning settings (memory review and skill curation).
    #[serde(default)]
    pub learning: LearningConfig,
    /// Settings for the self-evolution subsystem.
    ///
    /// The subsystem is off until a target is named explicitly, but its bounds are always
    /// validated: an evolution run that cannot be bounded is refused at load time rather than
    /// at run time.
    #[serde(default)]
    pub evolution: EvolutionSettings,
    /// Operator-selected configuration for linked plugins. Plugin code is still statically
    /// linked; this configuration never loads arbitrary files from disk.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginActivation>,
    /// The webhook automations: the events that start a turn without an operator present.
    #[serde(default)]
    pub webhooks: WebhooksConfig,
    /// The wall-clock scheduler.
    ///
    /// Phoenix stored cron-shaped rows for a long time but never evaluated them, so a
    /// scheduled job was inert. The scheduler makes those rows real: it evaluates the
    /// expression, creates a thread, and runs the prompt through the same agent loop an
    /// operator would drive.
    #[serde(default)]
    pub scheduler: SchedulerConfig,
    /// The workspace directive files (the brain files).
    #[serde(default)]
    pub brain: BrainConfig,
    /// The slash-command catalog.
    #[serde(default)]
    pub commands: CommandsConfig,
    /// The decision cache.
    #[serde(default)]
    pub decisions: DecisionsConfig,
    /// The messaging channels.
    #[serde(default)]
    pub channels: ChannelsConfig,
    /// The speech-to-text engines.
    #[serde(default)]
    pub stt: SttConfig,
    /// The text-to-speech engines.
    #[serde(default)]
    pub tts: TtsConfig,
    /// The browser.
    #[serde(default)]
    pub browser: BrowserConfig,
}

/// The speech-to-text settings.
///
/// The engines are tried in the order they are listed, and the first one that answers
/// wins. An empty chain means the capability is off.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SttConfig {
    /// The engines, in the order they are tried.
    #[serde(default)]
    pub engines: Vec<SttEngineConfig>,
}

/// One speech-to-text engine.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SttEngineConfig {
    /// `openai_compatible`, `groq`, `voicebox` or `local_whisper`.
    pub engine: String,
    /// The base URL of the endpoint. Empty means the engine's default.
    #[serde(default)]
    pub base_url: String,
    /// The API key, when the engine needs one.
    #[serde(default)]
    pub api_key: Option<phoenix_security::Secret>,
    /// The model to use.
    #[serde(default)]
    pub model: String,
}

/// The text-to-speech settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TtsConfig {
    /// The engines, in the order they are tried.
    #[serde(default)]
    pub engines: Vec<TtsEngineConfig>,
}

/// One text-to-speech engine.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TtsEngineConfig {
    /// `openai_compatible`, `voicebox` or `local_piper`.
    pub engine: String,
    /// The base URL of the endpoint. Empty means the engine's default.
    #[serde(default)]
    pub base_url: String,
    /// The API key, when the engine needs one.
    #[serde(default)]
    pub api_key: Option<phoenix_security::Secret>,
    /// The model to use.
    #[serde(default)]
    pub model: String,
    /// The voice to speak with.
    #[serde(default)]
    pub voice: String,
}

/// The browser settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserConfig {
    /// Run the browser. Off by default: a browser is a full-privilege surface.
    #[serde(default)]
    pub enabled: bool,
    /// The path to the browser binary. Empty means auto-detect a Chromium one.
    #[serde(default)]
    pub binary: String,
    /// Run without a visible window.
    #[serde(default = "default_true")]
    pub headless: bool,
    /// The port the DevTools endpoint listens on.
    #[serde(default = "default_browser_debug_port")]
    pub debug_port: u16,
    /// How long a command may take, in milliseconds.
    #[serde(default = "default_browser_timeout_ms")]
    pub command_timeout_ms: u64,
    /// The hosts the browser may reach. Empty means every host.
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            binary: String::new(),
            headless: true,
            debug_port: default_browser_debug_port(),
            command_timeout_ms: default_browser_timeout_ms(),
            allowed_hosts: Vec::new(),
        }
    }
}

fn default_browser_debug_port() -> u16 {
    9222
}

fn default_browser_timeout_ms() -> u64 {
    30_000
}

/// The messaging-channel settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelsConfig {
    /// The Telegram bot.
    #[serde(default)]
    pub telegram: TelegramChannelConfig,
    /// The Discord bot.
    #[serde(default)]
    pub discord: DiscordChannelConfig,
    /// The Slack bot.
    #[serde(default)]
    pub slack: SlackChannelConfig,
    /// The generic webhook channels, keyed by the operator's own channel name.
    #[serde(default)]
    pub webhook: BTreeMap<String, WebhookChannelConfig>,
}

/// The Discord channel settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscordChannelConfig {
    /// Run the channel.
    #[serde(default)]
    pub enabled: bool,
    /// The bot token.
    #[serde(default)]
    pub bot_token: Option<phoenix_security::Secret>,
    /// The channel ids to watch.
    #[serde(default)]
    pub allowed_chats: Vec<String>,
    /// The user ids the bot answers.
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// When the bot answers.
    #[serde(default = "default_respond_to")]
    pub respond_to: String,
}

/// The Slack channel settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackChannelConfig {
    /// Run the channel.
    #[serde(default)]
    pub enabled: bool,
    /// The bot token.
    #[serde(default)]
    pub bot_token: Option<phoenix_security::Secret>,
    /// The conversation ids to watch.
    #[serde(default)]
    pub allowed_chats: Vec<String>,
    /// The user ids the bot answers.
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// When the bot answers.
    #[serde(default = "default_respond_to")]
    pub respond_to: String,
}

/// The Telegram channel settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TelegramChannelConfig {
    /// Run the channel.
    #[serde(default)]
    pub enabled: bool,
    /// The bot token. The reference is resolved like every other secret: `env:NAME`,
    /// `file:/path` or a literal.
    #[serde(default)]
    pub bot_token: Option<phoenix_security::Secret>,
    /// The Telegram user ids the bot answers.
    ///
    /// An empty list means the bot answers nobody, which is deliberate: a channel that
    /// is enabled but not configured would otherwise be open to the world.
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// The chat ids the bot answers.
    #[serde(default)]
    pub allowed_chats: Vec<String>,
    /// When the bot answers: `all`, `dm_only`, `mention` or `auto`.
    #[serde(default = "default_respond_to")]
    pub respond_to: String,
    /// The messages the bot may send per minute.
    #[serde(default)]
    pub rate_per_minute: Option<u32>,
    /// How many messages the bot may send at once.
    #[serde(default)]
    pub rate_burst: Option<u32>,
}

/// The generic webhook channel settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebhookChannelConfig {
    /// Run the channel.
    #[serde(default)]
    pub enabled: bool,
    /// The secret the request body is signed with.
    #[serde(default)]
    pub secret: Option<phoenix_security::Secret>,
    /// Where the reply is posted.
    #[serde(default)]
    pub callback_url: Option<String>,
    /// The sender ids the channel answers.
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// When the channel answers.
    #[serde(default = "default_respond_to")]
    pub respond_to: String,
}

/// The decision-cache settings.
///
/// The cache holds answers the runtime has already computed, so they are not computed
/// again. Only deterministic, side-effect-free work is eligible, and every entry carries
/// a fingerprint of the inputs it depends on.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionsConfig {
    /// `off`, `shadow` or `live`.
    ///
    /// `shadow` is the default and the right first step: it produces the accounting —
    /// how many calls would have been served — *before* anything is served.
    #[serde(default = "default_decision_mode")]
    pub mode: String,
    /// The largest number of entries the cache holds.
    #[serde(default = "default_decision_capacity")]
    pub capacity: usize,
}

impl Default for DecisionsConfig {
    fn default() -> Self {
        Self {
            mode: default_decision_mode(),
            capacity: default_decision_capacity(),
        }
    }
}

/// The wall-clock scheduler settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulerConfig {
    /// Run the scheduler loop. Off by default: a scheduled job runs unattended.
    #[serde(default)]
    pub enabled: bool,
    /// How often the scheduler looks for a job that is due.
    #[serde(default = "default_scheduler_tick_seconds")]
    pub tick_seconds: u64,
    /// The timezone a job uses when it does not name one.
    #[serde(default = "default_scheduler_timezone")]
    pub timezone: String,
    /// How many jobs may run at the same time.
    #[serde(default = "default_scheduler_max_concurrency")]
    pub max_concurrent_jobs: usize,
    /// The wall-clock budget for one scheduled run, in seconds.
    #[serde(default = "default_scheduler_run_timeout")]
    pub run_timeout_secs: u64,
    /// Fire the runs that were missed while Phoenix was stopped.
    ///
    /// Off by default: a workspace that was closed for a week should not wake up and run
    /// a week of backlog.
    #[serde(default)]
    pub catch_up: bool,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            tick_seconds: default_scheduler_tick_seconds(),
            timezone: default_scheduler_timezone(),
            max_concurrent_jobs: default_scheduler_max_concurrency(),
            run_timeout_secs: default_scheduler_run_timeout(),
            catch_up: false,
        }
    }
}

/// The workspace directive settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrainConfig {
    /// Load the brain files into the system prompt. Off by default: an existing
    /// installation that never opted in keeps its current prompt.
    #[serde(default)]
    pub enabled: bool,
    /// The brain directory, relative to the Phoenix state directory. Absolute paths are
    /// accepted.
    #[serde(default = "default_brain_root")]
    pub root: PathBuf,
    /// The files injected in full on every turn.
    #[serde(default = "default_brain_core_files")]
    pub core_files: Vec<String>,
    /// The files offered to the agent as an index and loaded on demand.
    #[serde(default = "default_brain_contextual_files")]
    pub contextual_files: Vec<String>,
    /// The compiled preamble: the tool protocol and the response rules.
    #[serde(default = "default_brain_preamble")]
    pub preamble: String,
    /// The largest a brain file may be, in bytes.
    #[serde(default = "default_brain_max_bytes")]
    pub max_bytes_per_file: usize,
    /// Write the brain templates into the brain directory when it is empty. Never
    /// overwrites a file that already exists.
    #[serde(default = "default_true")]
    pub seed_templates: bool,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            root: default_brain_root(),
            core_files: default_brain_core_files(),
            contextual_files: default_brain_contextual_files(),
            preamble: default_brain_preamble(),
            max_bytes_per_file: default_brain_max_bytes(),
            seed_templates: true,
        }
    }
}

/// The slash-command catalog settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandsConfig {
    /// Offer the slash-command catalog.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The command file, relative to the Phoenix state directory.
    #[serde(default = "default_commands_path")]
    pub path: PathBuf,
}

impl Default for CommandsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: default_commands_path(),
        }
    }
}

/// Skill curation and runtime mutation settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillsConfig {
    /// Require an explicit operator approval before a runtime skill mutation is applied.
    #[serde(default = "default_true")]
    pub write_approval: bool,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            write_approval: true,
        }
    }
}

/// Background learning settings.
///
/// The learning loop reviews completed turns for durable memories and reusable procedures.
/// It is off by default and every write it proposes needs an approval.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearningConfig {
    /// Review completed user turns for durable memories and reusable procedures.
    #[serde(default)]
    pub background_review_enabled: bool,
    /// Require approval before background review memories affect future retrieval.
    #[serde(default = "default_true")]
    pub memory_write_approval: bool,
    /// Periodically archive stale, unpinned, agent-managed skills.
    #[serde(default)]
    pub curator_enabled: bool,
    /// How often the curator runs.
    #[serde(default = "default_curator_interval_hours")]
    pub curator_interval_hours: u64,
    /// After how many days an unpinned skill counts as stale.
    #[serde(default = "default_curator_stale_days")]
    pub curator_stale_after_days: u64,
}

impl Default for LearningConfig {
    fn default() -> Self {
        Self {
            background_review_enabled: false,
            memory_write_approval: true,
            curator_enabled: false,
            curator_interval_hours: default_curator_interval_hours(),
            curator_stale_after_days: default_curator_stale_days(),
        }
    }
}

/// Settings for the self-evolution subsystem.
///
/// Every field has a bound. A run that exceeds its iteration, time, token or cost budget
/// stops rather than continuing, and a promoted candidate always keeps the previous version so
/// it can be restored.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvolutionSettings {
    /// How many optimisation iterations a run performs.
    #[serde(default = "default_evolution_iterations")]
    pub iterations: usize,
    /// How many candidates are generated per iteration.
    #[serde(default = "default_evolution_population")]
    pub population_size: usize,
    /// The model that generates candidates and writes the reflections.
    ///
    /// Empty means "use the evaluation model".
    #[serde(default)]
    pub optimizer_model: String,
    /// The model that evaluates a candidate.
    #[serde(default)]
    pub eval_model: String,
    /// The model that generates the evaluation dataset.
    ///
    /// Empty means "use the evaluation model".
    #[serde(default)]
    pub judge_model: String,

    /// The largest a skill file may be, in characters.
    #[serde(default = "default_evolution_max_skill_size")]
    pub max_skill_size: usize,
    /// The largest a tool description may be, in characters.
    #[serde(default = "default_evolution_max_tool_desc_size")]
    pub max_tool_desc_size: usize,
    /// The largest relative growth a candidate may show against the baseline, as a fraction.
    #[serde(default = "default_evolution_max_growth")]
    pub max_growth: f64,

    /// How many examples the evaluation dataset holds.
    #[serde(default = "default_evolution_dataset_size")]
    pub eval_dataset_size: usize,
    /// The fraction of examples used for training.
    #[serde(default = "default_evolution_train_ratio")]
    pub train_ratio: f64,
    /// The fraction used for validation.
    #[serde(default = "default_evolution_val_ratio")]
    pub val_ratio: f64,
    /// The fraction held out for the final comparison.
    #[serde(default = "default_evolution_holdout_ratio")]
    pub holdout_ratio: f64,

    /// The minimum improvement a candidate must show.
    #[serde(default)]
    pub min_improvement: f64,
    /// The largest regression the gate tolerates, as a fraction of the baseline.
    #[serde(default = "default_evolution_max_regression")]
    pub max_regression: f64,
    /// The number of standard deviations below which a score difference is treated as noise.
    #[serde(default)]
    pub confidence_threshold: f64,

    /// The wall-clock budget for one iteration, in seconds.
    #[serde(default = "default_evolution_iteration_timeout")]
    pub iteration_timeout_secs: u64,
    /// The wall-clock budget for one run, in seconds.
    #[serde(default = "default_evolution_run_timeout")]
    pub run_timeout_secs: u64,
    /// How many times a failed provider call is retried.
    #[serde(default = "default_evolution_max_retries")]
    pub max_retries: u32,
    /// How many evolution jobs may run at once.
    #[serde(default = "default_evolution_max_concurrent")]
    pub max_concurrent_jobs: usize,
    /// The token budget for one run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<i64>,
    /// The spending budget for one run, in micro-units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_micros: Option<i64>,

    /// Require an explicit approval before a candidate is promoted.
    ///
    /// On by default. Turning it off is only meaningful for narrowly scoped, low-risk targets;
    /// the promotion gate still refuses a candidate that fails a constraint or regresses.
    #[serde(default = "default_true")]
    pub require_approval: bool,
    /// Allow historical session transcripts to be used as evaluation examples.
    ///
    /// Off by default: private conversation history must not be used for optimization without
    /// an explicit authorization.
    #[serde(default)]
    pub allow_session_history: bool,
}

fn default_evolution_iterations() -> usize {
    10
}
fn default_evolution_population() -> usize {
    5
}
fn default_evolution_max_skill_size() -> usize {
    15_000
}
fn default_evolution_max_tool_desc_size() -> usize {
    500
}
fn default_evolution_max_growth() -> f64 {
    0.2
}
fn default_evolution_dataset_size() -> usize {
    20
}
fn default_evolution_train_ratio() -> f64 {
    0.5
}
fn default_evolution_val_ratio() -> f64 {
    0.25
}
fn default_evolution_holdout_ratio() -> f64 {
    0.25
}
fn default_evolution_max_regression() -> f64 {
    0.02
}
fn default_evolution_iteration_timeout() -> u64 {
    300
}
fn default_evolution_run_timeout() -> u64 {
    3_600
}
fn default_evolution_max_retries() -> u32 {
    2
}
fn default_evolution_max_concurrent() -> usize {
    1
}

impl Default for EvolutionSettings {
    fn default() -> Self {
        Self {
            iterations: default_evolution_iterations(),
            population_size: default_evolution_population(),
            optimizer_model: String::new(),
            eval_model: String::new(),
            judge_model: String::new(),
            max_skill_size: default_evolution_max_skill_size(),
            max_tool_desc_size: default_evolution_max_tool_desc_size(),
            max_growth: default_evolution_max_growth(),
            eval_dataset_size: default_evolution_dataset_size(),
            train_ratio: default_evolution_train_ratio(),
            val_ratio: default_evolution_val_ratio(),
            holdout_ratio: default_evolution_holdout_ratio(),
            min_improvement: 0.0,
            max_regression: default_evolution_max_regression(),
            confidence_threshold: 0.0,
            iteration_timeout_secs: default_evolution_iteration_timeout(),
            run_timeout_secs: default_evolution_run_timeout(),
            max_retries: default_evolution_max_retries(),
            max_concurrent_jobs: default_evolution_max_concurrent(),
            max_tokens: None,
            max_cost_micros: None,
            require_approval: true,
            allow_session_history: false,
        }
    }
}

/// Identity and authorization settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    /// Require an authenticated principal for every `/api/*` route.
    ///
    /// When disabled, Phoenix runs in single-operator mode: the local static token (if any)
    /// resolves to a service principal, and there are no user accounts.
    #[serde(default)]
    pub enabled: bool,
    /// Allow self-service account registration.
    ///
    /// Off by default: the first account is created with `initialize` and further accounts are
    /// created by an owner. Turning this on exposes registration to anyone who can reach the
    /// listener.
    #[serde(default)]
    pub allow_registration: bool,
    /// Session lifetime in hours.
    #[serde(default = "default_session_ttl_hours")]
    pub session_ttl_hours: i64,
    /// Name of the browser session cookie.
    #[serde(default = "default_session_cookie")]
    pub session_cookie: String,
    /// Mark the session cookie `Secure`. Disable only for plain-HTTP local development.
    #[serde(default = "default_true")]
    pub secure_cookies: bool,
    /// Role granted to the account created by `initialize`.
    #[serde(default = "default_owner_role")]
    pub owner_role: String,
    /// Custom role grants. Each entry maps a role name to `"resource:action"` permissions.
    ///
    /// Empty means "use the built-in policy".
    #[serde(default)]
    pub roles: BTreeMap<String, Vec<String>>,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_registration: false,
            session_ttl_hours: default_session_ttl_hours(),
            session_cookie: default_session_cookie(),
            secure_cookies: true,
            owner_role: default_owner_role(),
            roles: BTreeMap::new(),
        }
    }
}

fn default_syntax_guard() -> bool {
    true
}

fn default_curator_interval_hours() -> u64 {
    24
}

fn default_curator_stale_days() -> u64 {
    90
}

fn default_session_ttl_hours() -> i64 {
    24
}

fn default_session_cookie() -> String {
    "phoenix_session".to_string()
}

fn default_owner_role() -> String {
    "owner".to_string()
}

/// `sandbox_network_access` defaults to `true` (Codex keeps network restricted by default;
/// Phoenix documents this divergence).
fn default_sandbox_network_access() -> bool {
    true
}

/// The generic `true` default used by boolean settings that are opt-in.
fn default_true() -> bool {
    true
}

/// Options controlling configuration discovery and loading.
#[derive(Debug, Clone, Default)]
pub struct ConfigLoadOptions {
    /// Skip on-disk configuration entirely and return built-in defaults.
    pub ignore_user_config: bool,
    /// Reject unrecognized top-level keys instead of silently ignoring them.
    pub strict: bool,
    /// `[profiles.NAME]` layer merged over the base document before deserialization.
    pub profile: Option<String>,
    /// `key=value` overrides applied after the profile merge. The value is parsed as TOML
    /// and falls back to a literal string, matching Codex's `-c` semantics.
    pub overrides: Vec<String>,
}

impl Config {
    /// Search for a configuration file and load it.
    pub fn load() -> Result<Self, ConfigError> {
        Self::load_with_options(ConfigLoadOptions::default())
    }

    /// Load configuration with explicit discovery behavior.
    pub fn load_with_options(options: ConfigLoadOptions) -> Result<Self, ConfigError> {
        if options.ignore_user_config {
            return Ok(Config::default());
        }
        let path = Self::discover_path()?;
        let contents = std::fs::read_to_string(&path).map_err(|e| ConfigError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        if options.strict {
            Self::reject_unknown_top_level_keys(&path, &contents)?;
        }
        let mut config = Self::from_toml_layers(&path, &contents, &options)?;
        config.providers.retain(|p| p.enabled);
        let errs = config.validate();
        if !errs.is_empty() {
            return Err(ConfigError::Validation(errs));
        }
        Ok(config)
    }

    /// Deserialize a TOML document with the selected profile layer merged in and the
    /// command-line overrides applied.
    fn from_toml_layers(
        path: &std::path::Path,
        contents: &str,
        options: &ConfigLoadOptions,
    ) -> Result<Config, ConfigError> {
        let value: toml::Value =
            contents
                .parse::<toml::Value>()
                .map_err(|e| ConfigError::Parse {
                    path: path.display().to_string(),
                    message: e.to_string(),
                })?;
        let toml::Value::Table(mut table) = value else {
            return Err(ConfigError::Parse {
                path: path.display().to_string(),
                message: "the configuration root must be a table".into(),
            });
        };
        // Profiles are a loader concern; they are stripped before deserialization so the
        // rest of the system only ever sees the merged configuration.
        let profiles = match table.remove("profiles") {
            None => toml::map::Map::new(),
            Some(toml::Value::Table(profiles)) => profiles,
            Some(_) => {
                return Err(ConfigError::Parse {
                    path: path.display().to_string(),
                    message: "`profiles` must be a table of profile tables".into(),
                })
            }
        };
        let mut merged = toml::Value::Table(table);
        if let Some(name) = options.profile.as_deref() {
            if let Some(layer) = profiles.get(name) {
                merged = deep_merge(merged, layer.clone());
            } else {
                // Codex's v2 profiles live in `<home>/<name>.config.toml`; accept that file
                // when the base document has no inline `[profiles.<name>]` table.
                let layer = Self::profile_path(name)
                    .map(|path| {
                        std::fs::read_to_string(&path)
                            .map_err(|error| (path.display().to_string(), error.to_string()))
                            .and_then(|contents| {
                                contents.parse::<toml::Value>().map_err(|error| {
                                    (path.display().to_string(), error.to_string())
                                })
                            })
                    })
                    .transpose();
                match layer {
                    Ok(Some(layer)) => merged = deep_merge(merged, layer),
                    Ok(None) => {
                        let mut available: Vec<&String> = profiles.keys().collect();
                        available.sort();
                        let hint = if available.is_empty() {
                            "the file defines no [profiles.*] sections and no profile file was found"
                                .to_string()
                        } else {
                            format!(
                                "available profiles: {}",
                                available
                                    .iter()
                                    .map(|name| name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        };
                        return Err(ConfigError::Validation(vec![ValidationError {
                            path: "profiles".into(),
                            message: format!("profile `{name}` does not exist; {hint}"),
                        }]));
                    }
                    Err((path, message)) => {
                        return Err(ConfigError::Parse { path, message });
                    }
                }
            }
        }
        for raw in &options.overrides {
            apply_override(&mut merged, raw).map_err(|message| {
                ConfigError::Validation(vec![ValidationError {
                    path: "config override".into(),
                    message,
                }])
            })?;
        }
        let mut config: Config = merged.try_into().map_err(|e| ConfigError::Parse {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        // A `default_model` that names an alias is normalized to the model id the router
        // needs; an unknown name is left for `validate()` to report.
        if let Some(resolved) = config
            .default_model
            .as_deref()
            .and_then(|name| config.resolve_model_id(name))
        {
            config.default_model = Some(resolved);
        }
        Ok(config)
    }

    /// Reject top-level keys this version does not recognize. Nested sections keep their own
    /// strictness ([security] and [tools] already reject unknown fields unconditionally).
    fn reject_unknown_top_level_keys(
        path: &std::path::Path,
        contents: &str,
    ) -> Result<(), ConfigError> {
        let value: toml::Value =
            contents
                .parse::<toml::Value>()
                .map_err(|e| ConfigError::Parse {
                    path: path.display().to_string(),
                    message: e.to_string(),
                })?;
        let toml::Value::Table(table) = value else {
            return Ok(());
        };
        // Serializing a fully populated template makes the recognized key set authoritative
        // instead of a hand-maintained list that could drift from the struct definitions.
        let known = known_top_level_keys();
        let mut unknown: Vec<String> = table
            .keys()
            .filter(|key| !known.iter().any(|known_key| known_key == *key))
            .cloned()
            .collect();
        if unknown.is_empty() {
            return Ok(());
        }
        unknown.sort();
        Err(ConfigError::Validation(
            unknown
                .into_iter()
                .map(|key| ValidationError {
                    path: key,
                    message: format!(
                        "unrecognized configuration key (strict mode); recognized keys: {}",
                        known.join(", ")
                    ),
                })
                .collect(),
        ))
    }

    /// Profile files live in `$PHOENIX_HOME` (Windows: `%APPDATA%\phoenix`; Unix:
    /// `$XDG_CONFIG_HOME/phoenix` or `~/.config/phoenix`) as `<name>.config.toml`.
    fn profile_path(name: &str) -> Option<PathBuf> {
        if name.is_empty() || name.contains(['/', '\\', ':']) || name == "." || name == ".." {
            return None;
        }
        let home = std::env::var_os("PHOENIX_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("phoenix"))
            })
            .or_else(|| {
                std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .map(|xdg| xdg.join("phoenix"))
            })
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".config").join("phoenix"))
            })?;
        let path = home.join(format!("{name}.config.toml"));
        path.is_file().then_some(path)
    }

    fn discover_path() -> Result<PathBuf, ConfigError> {
        if let Ok(env) = std::env::var("PHOENIX_CONFIG") {
            return Ok(env.into());
        }
        let mut candidates: Vec<PathBuf> = ["phoenix.toml", "config.toml", ".phoenix.toml"]
            .iter()
            .map(PathBuf::from)
            .collect();
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(appdata).join("phoenix").join("config.toml"));
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            candidates.push(PathBuf::from(xdg).join("phoenix").join("config.toml"));
        } else if let Ok(home) = std::env::var("HOME") {
            candidates.push(
                PathBuf::from(home)
                    .join(".config")
                    .join("phoenix")
                    .join("config.toml"),
            );
        }
        for candidate in &candidates {
            if candidate.is_file() {
                return Ok(candidate.clone());
            }
        }
        Err(ConfigError::NotFound(candidates))
    }

    /// Validate cross-section references and security-critical settings.
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errs = Vec::new();
        // The scheduler's own bounds.
        if self.scheduler.enabled {
            if self.scheduler.tick_seconds < 1 {
                errs.push(ValidationError {
                    path: "scheduler.tick_seconds".into(),
                    message: "the scheduler tick must be at least one second".into(),
                });
            }
            if self.scheduler.max_concurrent_jobs < 1 {
                errs.push(ValidationError {
                    path: "scheduler.max_concurrent_jobs".into(),
                    message: "at least one scheduled job must be allowed to run".into(),
                });
            }
            if self.scheduler.run_timeout_secs < 1 {
                errs.push(ValidationError {
                    path: "scheduler.run_timeout_secs".into(),
                    message: "a scheduled run needs a time budget".into(),
                });
            }
        }
        // The brain files' roles must not overlap: a file that is both always-loaded and
        // on-demand would be sent twice, or not at all, depending on which list won.
        for name in &self.brain.core_files {
            if self
                .brain
                .contextual_files
                .iter()
                .any(|other| other.eq_ignore_ascii_case(name))
            {
                errs.push(ValidationError {
                    path: "brain.core_files".into(),
                    message: format!(
                        "{name:?} is listed as both a core and a contextual brain file; a file \
                         has exactly one role"
                    ),
                });
            }
        }
        if self.brain.enabled && self.brain.core_files.is_empty() {
            errs.push(ValidationError {
                path: "brain.core_files".into(),
                message: "at least one brain file must be loaded on every turn".into(),
            });
        }
        // The approval policy is a closed set: an unknown spelling must not silently
        // behave like `ask` after the operator asked for something else.
        match self.agent.approval_policy.as_str() {
            "ask" | "auto_session" | "auto_always" => {}
            other => errs.push(ValidationError {
                path: "agent.approval_policy".into(),
                message: format!(
                    "{other:?} is not an approval policy; use `ask`, `auto_session` or \
                     `auto_always`"
                ),
            }),
        }
        if self.tools.tool_search_max_results < 1 {
            errs.push(ValidationError {
                path: "tools.tool_search_max_results".into(),
                message: "the tool search must return at least one result".into(),
            });
        }
        // The decision mode is a closed set: an unknown spelling must not silently
        // behave like `shadow`.
        match self.decisions.mode.as_str() {
            "off" | "shadow" | "live" => {}
            other => errs.push(ValidationError {
                path: "decisions.mode".into(),
                message: format!(
                    "{other:?} is not a decision-cache mode; use `off`, `shadow` or `live`"
                ),
            }),
        }
        // Identity settings.
        if self.auth.enabled {
            if self.auth.session_cookie.trim().is_empty() {
                errs.push(ValidationError {
                    path: "auth.session_cookie".into(),
                    message: "the session cookie name must not be empty".into(),
                });
            }
            if self.auth.session_ttl_hours < 1 {
                errs.push(ValidationError {
                    path: "auth.session_ttl_hours".into(),
                    message: "the session lifetime must be at least one hour".into(),
                });
            }
            if self.auth.owner_role.trim().is_empty() {
                errs.push(ValidationError {
                    path: "auth.owner_role".into(),
                    message: "the owner role must not be empty".into(),
                });
            }
        }
        let mut model_ids = std::collections::HashSet::new();
        let mut model_aliases = std::collections::HashSet::new();
        // Self-evolution settings. A run that cannot be bounded is refused at load time.
        if self.evolution.iterations == 0 || self.evolution.iterations > 1_000 {
            errs.push(ValidationError {
                path: "evolution.iterations".into(),
                message: "must be between 1 and 1000".into(),
            });
        }
        if self.evolution.population_size == 0 || self.evolution.population_size > 64 {
            errs.push(ValidationError {
                path: "evolution.population_size".into(),
                message: "must be between 1 and 64".into(),
            });
        }
        if self.evolution.max_skill_size == 0 || self.evolution.max_tool_desc_size == 0 {
            errs.push(ValidationError {
                path: "evolution.max_skill_size".into(),
                message: "the size limits must be greater than zero".into(),
            });
        }
        if !(0.0..=1.0).contains(&self.evolution.max_growth) {
            errs.push(ValidationError {
                path: "evolution.max_growth".into(),
                message: "must be between 0 and 1".into(),
            });
        }
        let ratio_sum =
            self.evolution.train_ratio + self.evolution.val_ratio + self.evolution.holdout_ratio;
        if (ratio_sum - 1.0).abs() > 0.01 {
            errs.push(ValidationError {
                path: "evolution.holdout_ratio".into(),
                message: "the train, val and holdout ratios must sum to 1".into(),
            });
        }
        if self.evolution.eval_dataset_size == 0 {
            errs.push(ValidationError {
                path: "evolution.eval_dataset_size".into(),
                message: "must be greater than zero".into(),
            });
        }
        if self.evolution.max_concurrent_jobs == 0 {
            errs.push(ValidationError {
                path: "evolution.max_concurrent_jobs".into(),
                message: "must be at least one".into(),
            });
        }
        if self.evolution.max_regression < 0.0 {
            errs.push(ValidationError {
                path: "evolution.max_regression".into(),
                message: "must not be negative".into(),
            });
        }
        for m in &self.models {
            if !model_ids.insert(m.id.clone()) {
                errs.push(ValidationError {
                    path: format!("models.{}", m.id),
                    message: "duplicate model id".into(),
                });
            }
            if !self.providers.iter().any(|p| p.id == m.provider) {
                errs.push(ValidationError {
                    path: format!("models.{}", m.id),
                    message: format!("references unknown provider `{}`", m.provider),
                });
            }
            for alias in &m.aliases {
                let alias = alias.trim();
                if alias.is_empty() {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: "model aliases must not be empty".into(),
                    });
                    continue;
                }
                if self.models.iter().any(|other| other.id == alias) {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: format!("alias `{alias}` shadows a model id"),
                    });
                    continue;
                }
                if !model_aliases.insert(alias.to_string()) {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: format!("duplicate model alias `{alias}`"),
                    });
                }
            }
        }
        if let Some(ref default) = self.default_model {
            if !self.models.iter().any(|m| m.id == *default) {
                errs.push(ValidationError {
                    path: "default_model".into(),
                    message: format!("default model `{}` not found in models list", default),
                });
            }
        }
        if self.providers.is_empty() {
            errs.push(ValidationError {
                path: "providers".into(),
                message: "at least one enabled provider is required".into(),
            });
        }
        if self.server.api_token.as_ref().is_some_and(Secret::is_empty) {
            errs.push(ValidationError {
                path: "server.api_token".into(),
                message: "must not be empty when configured".into(),
            });
        }
        if !(1..=128).contains(&self.orchestrator.max_concurrency) {
            errs.push(ValidationError {
                path: "orchestrator.max_concurrency".into(),
                message: "must be between 1 and 128".into(),
            });
        }
        match self.orchestrator.collaboration.as_str() {
            "single" | "pair" | "swarm" => {}
            other => errs.push(ValidationError {
                path: "orchestrator.collaboration".into(),
                message: format!(
                    "unknown collaboration mode `{other}`; expected single, pair or swarm"
                ),
            }),
        }
        if self.orchestrator.max_delegation_depth > 4 {
            errs.push(ValidationError {
                path: "orchestrator.max_delegation_depth".into(),
                message: "must be between 0 and 4".into(),
            });
        }
        for root in &self.security.workspace_roots {
            if !root.is_dir() {
                errs.push(ValidationError {
                    path: "security.workspace_roots".into(),
                    message: format!(
                        "workspace root `{}` does not exist or is not a directory",
                        root.display()
                    ),
                });
            }
        }
        if self.memory.retention_days > 36_500 {
            errs.push(ValidationError {
                path: "memory.retention_days".into(),
                message: "must not exceed 36500 days".into(),
            });
        }
        if !self.security.max_auto_risk.trim().is_empty()
            && phoenix_core::RiskLevel::parse(self.security.max_auto_risk.trim()).is_none()
        {
            errs.push(ValidationError {
                path: "security.max_auto_risk".into(),
                message: "must be one of read_only, mutating, destructive, external, privileged"
                    .into(),
            });
        }
        if self.security.allow_shell && self.tools.shell_allowlist.is_empty() {
            errs.push(ValidationError {
                path: "tools.shell_allowlist".into(),
                message: "must list at least one executable when security.allow_shell is enabled"
                    .into(),
            });
        }
        if self.security.allow_shell
            && self.security.process_sandbox == ProcessSandboxMode::Disabled
        {
            errs.push(ValidationError {
                path: "security.process_sandbox".into(),
                message:
                    "must be `trusted_local` (reduced-trust local execution) or `os_enforced` \
                     (requires a detected platform backend); disable the shell or pick a mode"
                        .into(),
            });
        }
        if self.security.allow_shell
            && self.security.process_sandbox == ProcessSandboxMode::OsEnforced
        {
            let capability = phoenix_sandbox::detect();
            if !capability.available {
                errs.push(ValidationError {
                    path: "security.process_sandbox".into(),
                    message: format!(
                        "os_enforced was requested but the {} backend is not available: {}",
                        capability.backend.name(),
                        capability
                            .reason
                            .unwrap_or_else(|| "no reason reported".into())
                    ),
                });
            }
        }
        if !self.security.sandbox_allowed_hosts.is_empty() {
            if let Err(error) =
                phoenix_sandbox::proxy::HostMatcher::new(&self.security.sandbox_allowed_hosts)
            {
                errs.push(ValidationError {
                    path: "security.sandbox_allowed_hosts".into(),
                    message: error,
                });
            }
        }
        let mut allowlist = std::collections::HashSet::new();
        for command in &self.tools.shell_allowlist {
            let trimmed = command.trim();
            if trimmed.is_empty()
                || trimmed.len() > 260
                || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
                || trimmed.contains(['/', '\\'])
            {
                errs.push(ValidationError {
                    path: "tools.shell_allowlist".into(),
                    message: format!(
                        "entries must be bare executable names (no paths or whitespace); `{command}` is invalid"
                    ),
                });
                continue;
            }
            if !allowlist.insert(trimmed.to_ascii_lowercase()) {
                errs.push(ValidationError {
                    path: "tools.shell_allowlist".into(),
                    message: format!("duplicate executable `{command}`"),
                });
            }
        }
        if !(1..=8).contains(&self.memory.retrieval_limit) {
            errs.push(ValidationError {
                path: "memory.retrieval_limit".into(),
                message: "must be between 1 and 8".into(),
            });
        }
        if !(512..=8192).contains(&self.memory.context_budget_bytes) {
            errs.push(ValidationError {
                path: "memory.context_budget_bytes".into(),
                message: "must be between 512 and 8192 bytes".into(),
            });
        }
        errs
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_port")]
    pub port: u16,
    /// Optional HTTP bearer token. Prefer `env:NAME` or `file:/path` over a literal.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "serde_optional_secret::deserialize",
        serialize_with = "serde_optional_secret::serialize"
    )]
    pub api_token: Option<Secret>,
    #[serde(default)]
    pub cors_origins: Vec<String>,
}

/// The recognized top-level configuration keys, derived from the struct definitions so the
/// list can never drift from the schema.
fn known_top_level_keys() -> Vec<String> {
    let template = Config {
        default_model: Some(String::new()),
        ..Config::default()
    };
    let mut known: Vec<String> = serde_json::to_value(&template)
        .ok()
        .and_then(|value| {
            value
                .as_object()
                .map(|object| object.keys().cloned().collect::<Vec<_>>())
        })
        .unwrap_or_default();
    // `[profiles.*]` is consumed by the loader before deserialization.
    known.push("profiles".to_string());
    known.sort();
    known.dedup();
    known
}

/// Recursively merge `layer` over `base`: tables merge key-wise, every other value replaces.
fn deep_merge(base: toml::Value, layer: toml::Value) -> toml::Value {
    match (base, layer) {
        (toml::Value::Table(mut base), toml::Value::Table(layer)) => {
            for (key, value) in layer {
                let merged = match base.remove(&key) {
                    Some(existing) => deep_merge(existing, value),
                    None => value,
                };
                base.insert(key, merged);
            }
            toml::Value::Table(base)
        }
        (_, layer) => layer,
    }
}

/// Parse one override value the way Codex's `-c` does: as a TOML literal, falling back to a
/// literal string (with optional surrounding quotes stripped).
fn parse_override_value(raw: &str) -> toml::Value {
    let wrapped = format!("x = {raw}");
    if let Ok(toml::Value::Table(table)) = wrapped.parse::<toml::Value>() {
        if let Some(value) = table.get("x") {
            return value.clone();
        }
    }
    toml::Value::String(raw.trim_matches(|c| c == '"' || c == '\'').to_string())
}

/// Apply one `key=value` override onto the document tree, rejecting unknown top-level keys
/// and paths that walk through non-table values.
fn apply_override(root: &mut toml::Value, raw: &str) -> Result<(), String> {
    let (key, value) = raw
        .split_once('=')
        .ok_or_else(|| format!("override `{raw}` is missing `=`; expected key=value"))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(format!("override `{raw}` has an empty key"));
    }
    let unknown_path = || {
        let mut known = known_top_level_keys();
        for key in root
            .as_table()
            .map(|table| table.keys().cloned().collect::<Vec<String>>())
            .unwrap_or_default()
        {
            if !known.contains(&key) {
                known.push(key);
            }
        }
        known.sort();
        format!(
            "unknown configuration key `{key}`; recognized top-level keys: {}",
            known.join(", ")
        )
    };
    let segments: Vec<&str> = key.split('.').map(str::trim).collect();
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err(format!("override `{raw}` has an empty path segment"));
    }
    // The first segment must be a known configuration key: either one the schema defines or
    // one the document already carries.
    let known = known_top_level_keys();
    let present = root
        .as_table()
        .map(|table| table.contains_key(segments[0]))
        .unwrap_or(false);
    if !present && !known.iter().any(|candidate| candidate == segments[0]) {
        return Err(unknown_path());
    }
    let mut cursor = &*root;
    for (index, segment) in segments.iter().enumerate().take(segments.len() - 1) {
        match cursor.as_table().and_then(|table| table.get(*segment)) {
            Some(value) if value.is_table() => cursor = value,
            Some(_) => {
                return Err(format!(
                    "`{key}` cannot be set: `{}` is not a table",
                    segments[..=index].join(".")
                ))
            }
            None => break,
        }
    }
    let mut nested = parse_override_value(value.trim());
    // Wrap the value in its parent tables, innermost first, so `a.b.c` becomes
    // `{a: {b: {c: value}}}`; the deep merge then folds it into the document.
    for segment in segments.iter().rev() {
        let mut table = toml::map::Map::new();
        table.insert((*segment).to_string(), nested);
        nested = toml::Value::Table(table);
    }
    *root = deep_merge(root.clone(), nested);
    Ok(())
}
/// Local provider presets used by `--oss`/`--local-provider` (Codex uses the same defaults).
pub const OLLAMA_ID: &str = "ollama";
/// Keyless Ollama OpenAI-compatible endpoint.
pub const OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
/// Codex's default OSS model for Ollama.
pub const OLLAMA_DEFAULT_MODEL: &str = "gpt-oss:20b";
/// LM Studio provider id.
pub const LMSTUDIO_ID: &str = "lmstudio";
/// Keyless LM Studio OpenAI-compatible endpoint.
pub const LMSTUDIO_BASE_URL: &str = "http://127.0.0.1:1234/v1";
/// Codex's default OSS model for LM Studio.
pub const LMSTUDIO_DEFAULT_MODEL: &str = "openai/gpt-oss-20b";

impl Config {
    /// Resolve a model name to a configured model id, accepting ids and aliases.
    pub fn resolve_model_id(&self, name: &str) -> Option<String> {
        if self.models.iter().any(|model| model.id == name) {
            return Some(name.to_string());
        }
        self.models
            .iter()
            .find(|model| model.aliases.iter().any(|alias| alias == name))
            .map(|model| model.id.clone())
    }

    /// Ensure the named local provider and its default OSS model exist, returning the model id.
    pub fn apply_local_provider(&mut self, provider: &str) -> Result<String, ConfigError> {
        let (id, base_url, default_model, kind) = match provider {
            OLLAMA_ID => (
                OLLAMA_ID,
                OLLAMA_BASE_URL,
                OLLAMA_DEFAULT_MODEL,
                ProviderKind::Ollama,
            ),
            LMSTUDIO_ID => (
                LMSTUDIO_ID,
                LMSTUDIO_BASE_URL,
                LMSTUDIO_DEFAULT_MODEL,
                ProviderKind::OpenAiCompatible,
            ),
            other => {
                return Err(ConfigError::Validation(vec![ValidationError {
                    path: "--local-provider".into(),
                    message: format!(
                    "unknown local provider `{other}`; expected `{OLLAMA_ID}` or `{LMSTUDIO_ID}`"
                ),
                }]))
            }
        };
        if let Some(provider) = self.providers.iter_mut().find(|entry| entry.id == id) {
            provider.enabled = true;
            if provider.base_url.trim().is_empty() {
                provider.base_url = base_url.to_string();
            }
            provider.kind = kind;
        } else {
            self.providers.push(ProviderConfig {
                id: id.to_string(),
                enabled: true,
                kind,
                base_url: base_url.to_string(),
                ..ProviderConfig::default()
            });
        }
        let model_id = self.ensure_local_model(id, default_model)?;
        if self.default_model.is_none() {
            self.default_model = Some(model_id.clone());
        }
        Ok(model_id)
    }

    /// Ensure `<provider>/<model>` exists, returning the model id `-m` should use.
    pub fn ensure_local_model(
        &mut self,
        provider: &str,
        model: &str,
    ) -> Result<String, ConfigError> {
        if !self.providers.iter().any(|entry| entry.id == provider) {
            return Err(ConfigError::Validation(vec![ValidationError {
                path: "--local-provider".into(),
                message: format!("provider `{provider}` is not configured"),
            }]));
        }
        let prefix = format!("{provider}/");
        let (id, bare) = match model.strip_prefix(prefix.as_str()) {
            Some(bare) => (model.to_string(), bare.to_string()),
            None => (format!("{provider}/{model}"), model.to_string()),
        };
        if !self.models.iter().any(|entry| entry.id == id) {
            self.models.push(ModelConfig {
                id: id.clone(),
                provider: provider.to_string(),
                model: bare.clone(),
                display_name: bare,
                ..ModelConfig::default()
            });
        }
        Ok(id)
    }
}

fn default_bind() -> String {
    "127.0.0.1".into()
}
fn default_port() -> u16 {
    8181
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            port: default_port(),
            api_token: None,
            cors_origins: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    #[serde(default = "default_database_url")]
    pub url: String,
}

fn default_database_url() -> String {
    "phoenix.db".into()
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            url: default_database_url(),
        }
    }
}

/// Wire API shape used by the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireApi {
    /// OpenAI `/v1/chat/completions` (default for OpenAiCompatible).
    ChatCompletions,
    /// OpenAI `/v1/responses` (Responses API).
    Responses,
}

impl Default for WireApi {
    fn default() -> Self {
        Self::ChatCompletions
    }
}

impl WireApi {
    pub fn path(&self) -> &'static str {
        match self {
            WireApi::ChatCompletions => "/v1/chat/completions",
            WireApi::Responses => "/v1/responses",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    #[serde(default)]
    pub enabled: bool,
    pub kind: ProviderKind,
    /// Wire API shape: `chat_completions` (default) or `responses`. Only applies to
    /// `OpenAiCompatible` providers; other kinds have fixed shapes.
    #[serde(default)]
    pub wire_api: WireApi,
    #[serde(default)]
    pub base_url: String,
    #[serde(default, with = "serde_secret")]
    pub api_key: Secret,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    /// Use the provider's prompt cache.
    ///
    /// A long context is mostly a stable prefix. A provider that caches it charges for
    /// it once and a fraction on every reuse, which is what makes a large context window
    /// affordable.
    #[serde(default = "default_true")]
    pub cache_enabled: bool,
    /// The provider's cache time-to-live, in seconds.
    ///
    /// This is the OpenRouter-style header TTL, and it is deliberately conservative: a
    /// longer TTL keeps the cache alive on the provider's servers during idle time,
    /// which is where cache billing runs away.
    #[serde(default = "default_cache_ttl_secs")]
    pub cache_ttl_secs: u32,
    /// The provider's context window, in tokens.
    ///
    /// This overrides the model's window and is what the compaction thresholds are
    /// measured against.
    #[serde(default)]
    pub context_window: Option<u32>,
    /// The model used for image analysis on this provider.
    ///
    /// The analysis runs on the same provider endpoint, so no second API key is needed.
    #[serde(default)]
    pub vision_model: Option<String>,
    /// The model used for image generation on this provider.
    #[serde(default)]
    pub generation_model: Option<String>,
    /// The CLI this provider is reached through: claude, opencode or codex.
    ///
    /// A CLI provider runs the tool on the operator's own machine, with the operator's
    /// own permissions. The model is the one the operator already pays for.
    #[serde(default)]
    pub cli_flavour: Option<String>,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            kind: ProviderKind::OpenAiCompatible,
            wire_api: WireApi::default(),
            base_url: String::new(),
            api_key: Secret::new(String::new()),
            timeout_ms: default_timeout_ms(),
            max_retries: default_max_retries(),
            headers: HashMap::new(),
            cache_enabled: true,
            cache_ttl_secs: default_cache_ttl_secs(),
            context_window: None,
            vision_model: None,
            generation_model: None,
            cli_flavour: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelConfig {
    pub id: String,
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub display_name: String,
    /// Alternate names accepted by `-m/--model` and `default_model`.
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
    #[serde(default)]
    pub capabilities: Option<Capabilities>,
    #[serde(default)]
    pub pricing: Pricing,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub fallbacks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsConfig {
    #[serde(default)]
    pub enabled_builtins: Option<Vec<String>>,
    #[serde(default)]
    pub disabled_builtins: Vec<String>,
    #[serde(default = "default_tool_timeout_ms")]
    pub default_timeout_ms: u64,
    #[serde(default = "default_max_output_bytes")]
    pub default_max_output_bytes: usize,
    #[serde(default)]
    pub shell_allowlist: Vec<String>,
    #[serde(default)]
    pub custom_tools_dir: Option<PathBuf>,
    /// Model Context Protocol servers. Each enabled server's tools are exposed as
    /// `mcp.<server>.<tool>`.
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    /// Hooks executed around tool calls and turns.
    #[serde(default)]
    pub hooks: Vec<HookConfig>,
    /// Whether the `web_search` tool is available. It is off by default because it
    /// reaches the network.
    #[serde(default)]
    pub web_search: bool,
    /// The web search backend: `duckduckgo` (keyless) or an http(s) endpoint that returns
    /// `{"results": [{"title", "url", "snippet"}]}`.
    #[serde(default = "default_web_search_backend")]
    pub web_search_backend: String,
    /// Whether the `image_generate` tool is available. Off by default: it reaches a provider
    /// and costs money.
    #[serde(default)]
    pub image_generation: bool,
    /// The `[[models]]` id used for image generation.
    #[serde(default)]
    pub image_model: Option<String>,
    /// Whether the `deep_research` tool is available. Off by default: it reaches the network
    /// and spends model calls.
    #[serde(default)]
    pub deep_research: bool,
    /// The model used for the research pipeline's verification and synthesis calls. Defaults
    /// to the configured default model.
    #[serde(default)]
    pub research_model: Option<String>,
    /// Whether the `checkpoint` tool is available. Off by default: it writes refs into the
    /// workspace's repository.
    #[serde(default)]
    pub checkpoints: bool,
    /// The models the `mixture` tool asks. The tool is only offered when this list holds at
    /// least two models: a mixture of one is just a call.
    #[serde(default)]
    pub mixture_models: Vec<String>,
    /// Send only the core tool schemas with each request.
    ///
    /// Every tool schema costs tokens on every request, whether or not the model uses the
    /// tool. With this on, a small core set is always sent and the rest is discovered on
    /// demand through the `tool_search` tool. Off by default: it changes what the model
    /// can see, and that change should be deliberate.
    #[serde(default)]
    pub lazy_tools: bool,
    /// The tools that are always sent. Empty means the built-in core set.
    #[serde(default)]
    pub core_tools: Vec<String>,
    /// How many tools `tool_search` returns at once.
    #[serde(default = "default_tool_search_max_results")]
    pub tool_search_max_results: usize,
}

/// The webhook automations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhooksConfig {
    /// The shared secret the GitHub webhook verifies its payload with. The reference is
    /// resolved like every other secret: `env:NAME`, `file:/path` or a literal.
    #[serde(default)]
    pub github_secret: Option<phoenix_security::Secret>,
    /// The GitHub events that start a turn. An empty list accepts every event.
    #[serde(default)]
    pub github_events: Vec<String>,
    /// The workspace the webhook turn runs in. Defaults to the first workspace root.
    #[serde(default)]
    pub github_workspace: Option<PathBuf>,
}

impl Default for WebhooksConfig {
    fn default() -> Self {
        Self {
            github_secret: None,
            github_events: Vec::new(),
            github_workspace: None,
        }
    }
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            enabled_builtins: None,
            disabled_builtins: Vec::new(),
            default_timeout_ms: default_tool_timeout_ms(),
            default_max_output_bytes: default_max_output_bytes(),
            shell_allowlist: Vec::new(),
            custom_tools_dir: None,
            mcp_servers: Vec::new(),
            hooks: Vec::new(),
            web_search: false,
            web_search_backend: default_web_search_backend(),
            image_generation: false,
            image_model: None,
            deep_research: false,
            research_model: None,
            checkpoints: false,
            mixture_models: Vec::new(),
            lazy_tools: false,
            core_tools: Vec::new(),
            tool_search_max_results: default_tool_search_max_results(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default = "default_max_steps")]
    pub max_steps: u64,
    #[serde(default)]
    pub verifier_enabled: bool,
    /// Record Codex's `<turn_aborted>` marker in the thread when the operator interrupts a run,
    /// so the next model request learns the previous turn was interrupted.
    #[serde(default = "default_interrupt_message")]
    pub interrupt_message: bool,
    /// The sampling temperature.
    #[serde(default)]
    pub temperature: Option<f32>,
    /// The reasoning effort used for model requests: `minimal`, `low`, `medium` or `high`.
    /// Unset leaves the provider's default.
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// Resource budget enforced before every model and tool call. Unset fields are unlimited.
    #[serde(default)]
    pub budget: Budget,
    /// Compact the thread history once it grows past this many messages. The oldest turns
    /// are replaced by a persisted summary; `0` disables compaction.
    #[serde(default = "default_compaction_threshold")]
    pub compaction_threshold: usize,
    /// How many of the most recent messages survive compaction untouched.
    #[serde(default = "default_compaction_keep_recent")]
    pub compaction_keep_recent: usize,
    /// How an approval-required tool call is decided: `ask` parks the call for the
    /// operator, `auto_session` approves it once per session for that command shape, and
    /// `auto_always` approves it outright within the policy's limits.
    ///
    /// A `forbidden` execpolicy rule and a denied tool still win in every mode: this
    /// setting decides who answers the question "may this run?", never "may this run at
    /// all?".
    #[serde(default = "default_approval_policy")]
    pub approval_policy: String,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            system_prompt: None,
            max_steps: default_max_steps(),
            verifier_enabled: false,
            interrupt_message: default_interrupt_message(),
            temperature: None,
            reasoning_effort: None,
            budget: Budget::default(),
            compaction_threshold: default_compaction_threshold(),
            compaction_keep_recent: default_compaction_keep_recent(),
            approval_policy: default_approval_policy(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryConfig {
    #[serde(default)]
    pub embedding_provider: Option<String>,
    #[serde(default)]
    pub embedding_model: Option<String>,
    #[serde(default = "default_retention_days")]
    pub retention_days: u64,
    #[serde(default)]
    pub vector_dim: Option<usize>,
    #[serde(default = "default_memory_retrieval_enabled")]
    pub retrieval_enabled: bool,
    #[serde(default = "default_memory_retrieval_limit")]
    pub retrieval_limit: usize,
    #[serde(default = "default_memory_context_budget_bytes")]
    pub context_budget_bytes: usize,
    /// The size of a memory chunk, in characters.
    ///
    /// A long memory is a poor search unit: one vector for ten thousand characters means
    /// a question about one paragraph matches the whole thing weakly, so the memory is
    /// chunked on write and the chunks are indexed on their own.
    #[serde(default = "default_chunk_chars")]
    pub chunk_chars: usize,
    /// The overlap between two chunks, in characters.
    ///
    /// A boundary that falls inside the only sentence that carries the answer loses it,
    /// so consecutive chunks share text.
    #[serde(default = "default_chunk_overlap")]
    pub chunk_overlap: usize,
    /// The directory the daily logs are written to.
    ///
    /// The log is a markdown file per day, meant to be read and not to be queried.
    #[serde(default = "default_daily_logs_dir")]
    pub daily_logs_dir: PathBuf,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            embedding_provider: None,
            embedding_model: None,
            retention_days: default_retention_days(),
            vector_dim: None,
            retrieval_enabled: true,
            retrieval_limit: default_memory_retrieval_limit(),
            context_budget_bytes: default_memory_context_budget_bytes(),
            chunk_chars: default_chunk_chars(),
            chunk_overlap: default_chunk_overlap(),
            daily_logs_dir: default_daily_logs_dir(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityConfig {
    #[serde(default)]
    pub workspace_roots: Vec<PathBuf>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub allow_shell: bool,
    /// `trusted_local` permits operator-selected commands without OS isolation.
    /// `os_enforced` requires a detected platform backend and is rejected otherwise.
    #[serde(default)]
    pub process_sandbox: ProcessSandboxMode,
    /// Containment scope used when `process_sandbox = "os_enforced"` (Codex's `sandbox_mode`).
    #[serde(default)]
    pub sandbox_mode: phoenix_sandbox::SandboxScope,
    /// Whether sandboxed children may reach the network directly. When an allowlist is
    /// configured the local proxy is started instead and children are pointed at it.
    #[serde(default = "default_sandbox_network_access")]
    pub sandbox_network_access: bool,
    /// Extra writable roots on top of `workspace_roots`, the working directory and the temp
    /// directory.
    #[serde(default)]
    pub sandbox_writable_roots: Vec<PathBuf>,
    /// Paths sandboxed children may not read (enforced on Linux and macOS; refused on Windows).
    #[serde(default)]
    pub sandbox_deny_read: Vec<PathBuf>,
    /// Hosts the sandboxed network proxy allows (default deny when set and non-empty).
    #[serde(default)]
    pub sandbox_allowed_hosts: Vec<String>,
    /// Whether sandboxed children may reach loopback/private destinations through the proxy.
    #[serde(default)]
    pub sandbox_allow_local_binding: bool,
    /// Whether a write is checked against the format its path names before it reaches the
    /// disk. On by default: a file that is written with broken syntax is a defect nobody
    /// sees. JSON and TOML are checked exactly; YAML and Python are reported as not
    /// checked rather than as a pass.
    #[serde(default = "default_syntax_guard")]
    pub syntax_guard: bool,
    /// Keep the system temp directory out of the writable roots.
    #[serde(default)]
    pub sandbox_exclude_tmpdir: bool,
    /// Apply the backend's syscall filter (Linux: `bwrap --seccomp`). On by default: it is
    /// the last line of defence when a namespace is escaped or a bind is misconfigured.
    #[serde(default = "default_true")]
    pub sandbox_seccomp: bool,
    #[serde(default)]
    pub allow_network: bool,
    #[serde(default)]
    pub egress_allow_private: bool,
    #[serde(default)]
    pub egress_allowed_hosts: Option<Vec<String>>,
    #[serde(default)]
    pub egress_denied_hosts: Vec<String>,
    #[serde(default)]
    pub max_auto_risk: String,
    #[serde(default)]
    pub denied_tools: Vec<String>,
}

impl Default for SecurityConfig {
    /// Must match the serde defaults above; `sandbox_network_access` defaults to `true`
    /// (Codex keeps network restricted by default; Phoenix documents this divergence).
    fn default() -> Self {
        Self {
            workspace_roots: Vec::new(),
            read_only: false,
            allow_shell: false,
            process_sandbox: ProcessSandboxMode::default(),
            sandbox_mode: phoenix_sandbox::SandboxScope::default(),
            sandbox_network_access: true,
            sandbox_writable_roots: Vec::new(),
            sandbox_deny_read: Vec::new(),
            sandbox_allowed_hosts: Vec::new(),
            sandbox_allow_local_binding: false,
            sandbox_exclude_tmpdir: false,
            sandbox_seccomp: true,
            allow_network: false,
            egress_allow_private: false,
            egress_allowed_hosts: None,
            egress_denied_hosts: Vec::new(),
            max_auto_risk: String::new(),
            denied_tools: Vec::new(),
            syntax_guard: default_syntax_guard(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObservabilityConfig {
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_log_format")]
    pub log_format: String,
    #[serde(default = "default_metrics_interval_sec")]
    pub metrics_interval_sec: u64,
    /// OTLP/HTTP JSON endpoint for run and tool metrics. Empty disables the export.
    #[serde(default)]
    pub otlp_endpoint: String,
}

impl Default for ObservabilityConfig {
    fn default() -> Self {
        Self {
            log_level: default_log_level(),
            log_format: default_log_format(),
            metrics_interval_sec: default_metrics_interval_sec(),
            otlp_endpoint: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PythonConfig {
    #[serde(default = "default_python_enabled")]
    pub enabled: bool,
    #[serde(default = "default_python_port")]
    pub port: u16,
    #[serde(default = "default_python_startup_timeout_ms")]
    pub startup_timeout_ms: u64,
    #[serde(default = "default_python_max_output_bytes")]
    pub max_output_bytes: usize,
    #[serde(default)]
    pub python_path: Option<PathBuf>,
}

impl Default for PythonConfig {
    fn default() -> Self {
        Self {
            enabled: default_python_enabled(),
            port: default_python_port(),
            startup_timeout_ms: default_python_startup_timeout_ms(),
            max_output_bytes: default_python_max_output_bytes(),
            python_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestratorConfig {
    #[serde(default = "default_concurrency")]
    pub max_concurrency: usize,
    #[serde(default)]
    pub enable_subagents: bool,
    /// Maximum nested model-invoked delegation edges. Zero disables delegation tools.
    #[serde(default = "default_delegation_depth")]
    pub max_delegation_depth: u8,
    /// Collaboration mode: `single`, `pair` (worker + reviewer) or `swarm` (keyed plan DAG).
    #[serde(default = "default_collaboration_mode")]
    pub collaboration: String,
    /// Run a guardian review before a task is marked complete.
    #[serde(default)]
    pub guardian: bool,
    /// Terminal interface settings (theme and key bindings).
    #[serde(default)]
    pub tui: TuiConfig,
}

/// The terminal interface settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TuiConfig {
    /// The colour theme: `default`, `mono` or `night`.
    #[serde(default = "default_tui_theme")]
    pub theme: String,
    /// Key bindings as `action = "binding"` pairs.
    #[serde(default)]
    pub keymap: std::collections::BTreeMap<String, String>,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: default_tui_theme(),
            keymap: std::collections::BTreeMap::new(),
        }
    }
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            max_concurrency: default_concurrency(),
            enable_subagents: false,
            max_delegation_depth: default_delegation_depth(),
            collaboration: default_collaboration_mode(),
            guardian: false,
            tui: TuiConfig::default(),
        }
    }
}

// Defaults
fn default_timeout_ms() -> u64 {
    120_000
}
fn default_max_retries() -> u32 {
    2
}
fn default_tool_timeout_ms() -> u64 {
    60_000
}
fn default_max_output_bytes() -> usize {
    256 * 1024
}
fn default_max_steps() -> u64 {
    60
}
fn default_interrupt_message() -> bool {
    true
}
fn default_retention_days() -> u64 {
    90
}
fn default_memory_retrieval_enabled() -> bool {
    true
}
fn default_memory_retrieval_limit() -> usize {
    4
}
fn default_memory_context_budget_bytes() -> usize {
    4096
}
fn default_log_level() -> String {
    "info".into()
}
fn default_log_format() -> String {
    "text".into()
}
fn default_metrics_interval_sec() -> u64 {
    60
}
fn default_python_enabled() -> bool {
    true
}
fn default_python_port() -> u16 {
    0
}
fn default_python_startup_timeout_ms() -> u64 {
    30_000
}
fn default_python_max_output_bytes() -> usize {
    512 * 1024
}
fn default_concurrency() -> usize {
    4
}
fn default_delegation_depth() -> u8 {
    2
}

fn default_collaboration_mode() -> String {
    "single".into()
}

fn default_compaction_threshold() -> usize {
    120
}

fn default_compaction_keep_recent() -> usize {
    40
}

fn default_web_search_backend() -> String {
    "duckduckgo".into()
}

fn default_tui_theme() -> String {
    "default".into()
}

fn default_scheduler_tick_seconds() -> u64 {
    30
}

fn default_scheduler_timezone() -> String {
    "UTC".into()
}

fn default_scheduler_max_concurrency() -> usize {
    4
}

fn default_scheduler_run_timeout() -> u64 {
    3600
}

fn default_brain_root() -> PathBuf {
    PathBuf::from("brain")
}

fn default_brain_core_files() -> Vec<String> {
    ["SOUL.md", "USER.md", "AGENTS.md"]
        .iter()
        .map(|name| name.to_string())
        .collect()
}

fn default_brain_contextual_files() -> Vec<String> {
    [
        "CODE.md",
        "TOOLS.md",
        "SECURITY.md",
        "MEMORY.md",
        "BOOT.md",
        "HEARTBEAT.md",
    ]
    .iter()
    .map(|name| name.to_string())
    .collect()
}

fn default_brain_preamble() -> String {
    "default".into()
}

fn default_brain_max_bytes() -> usize {
    256 * 1024
}

fn default_commands_path() -> PathBuf {
    PathBuf::from("commands.toml")
}

fn default_tool_search_max_results() -> usize {
    5
}

fn default_approval_policy() -> String {
    "ask".into()
}

fn default_cache_ttl_secs() -> u32 {
    300
}

fn default_chunk_chars() -> usize {
    1_200
}

fn default_chunk_overlap() -> usize {
    200
}

fn default_daily_logs_dir() -> PathBuf {
    PathBuf::from("memory")
}

fn default_decision_mode() -> String {
    "shadow".into()
}

fn default_decision_capacity() -> usize {
    512
}

fn default_respond_to() -> String {
    "auto".into()
}

/// Errors raised during configuration loading.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("no configuration file found; searched {0:?}")]
    NotFound(Vec<PathBuf>),
    #[error("cannot read `{path}`: {message}")]
    Io { path: String, message: String },
    #[error("cannot parse `{path}`: {message}")]
    Parse { path: String, message: String },
    #[error("validation failed: {0:?}")]
    Validation(Vec<ValidationError>),
}

#[derive(Debug, Clone, Serialize)]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_evolution_section_uses_the_same_defaults_as_a_missing_section() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let defaults = Config::default();
        assert_eq!(config.evolution.iterations, defaults.evolution.iterations);
        assert_eq!(
            config.evolution.population_size,
            defaults.evolution.population_size
        );
        assert_eq!(config.evolution.max_skill_size, 15_000);
        assert_eq!(config.evolution.max_tool_desc_size, 500);
        assert_eq!(config.evolution.max_growth, 0.2);
        assert_eq!(config.evolution.eval_dataset_size, 20);
        assert!(config.evolution.require_approval);
        assert!(!config.evolution.allow_session_history);
        // The default configuration is valid.
        assert!(config.validate().is_empty());
    }

    #[test]
    fn the_evolution_section_is_read_from_the_configuration_file() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [evolution]
            iterations = 3
            population_size = 2
            eval_model = "default-chat"
            max_growth = 0.5
            require_approval = false
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.evolution.iterations, 3);
        assert_eq!(config.evolution.population_size, 2);
        assert_eq!(config.evolution.eval_model, "default-chat");
        assert_eq!(config.evolution.max_growth, 0.5);
        assert!(!config.evolution.require_approval);
        assert!(config.validate().is_empty());
    }

    #[test]
    fn an_unusable_evolution_configuration_is_refused() {
        let cases: &[(&str, &str)] = &[
            ("iterations = 0\n", "evolution.iterations"),
            ("population_size = 0\n", "evolution.population_size"),
            ("max_growth = 2.0\n", "evolution.max_growth"),
            ("max_skill_size = 0\n", "evolution.max_skill_size"),
            ("eval_dataset_size = 0\n", "evolution.eval_dataset_size"),
            ("max_concurrent_jobs = 0\n", "evolution.max_concurrent_jobs"),
            ("max_regression = -1.0\n", "evolution.max_regression"),
            (
                "train_ratio = 0.5\nval_ratio = 0.5\nholdout_ratio = 0.5\n",
                "evolution.holdout_ratio",
            ),
        ];
        for (section, expected_path) in cases {
            let raw = format!(
                "[[providers]]\nid = \"openai\"\nkind = \"open_ai_compatible\"\n\
                 base_url = \"https://api.openai.com/v1\"\napi_key = \"test\"\n\
                 \n[evolution]\n{section}"
            );
            let config: Config = toml::from_str(&raw).unwrap();
            let errors = config.validate();
            assert!(
                errors.iter().any(|error| error.path == *expected_path),
                "expected an error on {expected_path}, got {errors:?}"
            );
        }
    }

    #[test]
    fn an_unknown_evolution_setting_is_refused() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [evolution]
            iterations = 3
            iteration = 3
        "#;
        // The section denies unknown fields, so a typo is a load error rather than a
        // silently ignored setting.
        assert!(toml::from_str::<Config>(raw).is_err());
    }

    #[test]
    fn missing_sections_use_the_same_defaults_as_empty_sections() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let defaults = Config::default();
        assert_eq!(config.server.bind, defaults.server.bind);
        assert_eq!(config.server.bind, "127.0.0.1");
        assert_eq!(config.server.port, defaults.server.port);
        assert_eq!(config.server.port, 8181);
        assert_eq!(config.database.url, defaults.database.url);
        assert_eq!(config.database.url, "phoenix.db");
        assert_eq!(
            config.tools.default_timeout_ms,
            defaults.tools.default_timeout_ms
        );
        assert_eq!(
            config.tools.default_max_output_bytes,
            defaults.tools.default_max_output_bytes
        );
        assert_eq!(config.agent.max_steps, defaults.agent.max_steps);
        assert!(config.agent.interrupt_message);
        assert_eq!(
            config.observability.log_level,
            defaults.observability.log_level
        );
        assert_eq!(
            config.observability.log_format,
            defaults.observability.log_format
        );
        assert_eq!(config.python.enabled, defaults.python.enabled);
        assert_eq!(
            config.python.startup_timeout_ms,
            defaults.python.startup_timeout_ms
        );

        // A present-but-empty section must produce the same values as a missing one.
        let empty_sections: Config = toml::from_str(&format!(
            "{raw}\n[server]\n[tools]\n[agent]\n[observability]\n[python]\n"
        ))
        .unwrap();
        assert_eq!(config.server.port, empty_sections.server.port);
        assert_eq!(
            config.tools.default_timeout_ms,
            empty_sections.tools.default_timeout_ms
        );
        assert_eq!(config.agent.max_steps, empty_sections.agent.max_steps);
        assert_eq!(
            config.agent.interrupt_message,
            empty_sections.agent.interrupt_message
        );
        assert_eq!(
            config.observability.log_level,
            empty_sections.observability.log_level
        );
        assert_eq!(
            config.python.startup_timeout_ms,
            empty_sections.python.startup_timeout_ms
        );
    }

    #[test]
    fn minimal_config_deserializes() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [[models]]
            id = "gpt-4o"
            provider = "openai"
            model = "gpt-4o"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.providers.len(), 1);
        assert_eq!(config.models.len(), 1);
        assert_eq!(config.default_model, None);
    }

    #[test]
    fn plugin_settings_are_keyed_and_permission_grants_are_explicit() {
        let raw = r#"
            [plugins."phoenix.tools.filesystem"]
            enabled = true
            order = 10
            grants = ["tools.register"]
            accessible_services = []

            [plugins."phoenix.tools.filesystem".settings]
            audit_reads = true
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let filesystem = &config.plugins["phoenix.tools.filesystem"];
        assert!(filesystem.enabled);
        assert_eq!(filesystem.order, 10);
        assert!(filesystem.grants.contains("tools.register"));
        assert_eq!(filesystem.settings["audit_reads"], true);
    }

    #[test]
    fn secret_env_resolution_works() {
        #[derive(Deserialize)]
        struct SecretConfig {
            #[serde(with = "serde_secret")]
            api_key: Secret,
        }
        std::env::set_var("PHOENIX_TEST_CFG_SECRET", "resolved_value");
        let raw = r#"api_key = "env:PHOENIX_TEST_CFG_SECRET""#;
        let val: SecretConfig = toml::from_str(raw).unwrap();
        assert_eq!(val.api_key.expose(), "resolved_value");
    }

    #[test]
    fn optional_server_token_resolves_and_serializes_redacted() {
        let raw = r#"[server]
api_token = "a-long-test-token-value"
"#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(
            config.server.api_token.as_ref().unwrap().expose(),
            "a-long-test-token-value"
        );
        let saved = toml::to_string(&config).unwrap();
        assert!(saved.contains("api_token = \"***\""));
        assert!(!saved.contains("a-long-test-token-value"));
        let empty: Config = toml::from_str("[server]\napi_token = ''\n").unwrap();
        assert!(empty.server.api_token.as_ref().unwrap().is_empty());
        assert!(empty
            .validate()
            .iter()
            .any(|error| error.path == "server.api_token"));
    }

    #[test]
    fn orchestrator_defaults_and_validates_a_bounded_worker_ceiling() {
        let defaults = Config::default();
        assert_eq!(defaults.orchestrator.max_concurrency, 4);
        assert!(!defaults.orchestrator.enable_subagents);
        assert_eq!(defaults.orchestrator.max_delegation_depth, 2);
        let mut invalid = defaults;
        invalid.orchestrator.max_concurrency = 129;
        assert!(invalid
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.max_concurrency"));
        let mut invalid_depth = Config::default();
        invalid_depth.orchestrator.max_delegation_depth = 5;
        assert!(invalid_depth
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.max_delegation_depth"));
        let mut disabled_depth = Config::default();
        disabled_depth.orchestrator.max_delegation_depth = 0;
        assert!(!disabled_depth
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.max_delegation_depth"));
    }
    #[test]
    fn invalid_provider_reference_is_caught_in_validation() {
        let raw = r#"
            [[providers]]
            id = "a"
            kind = "open_ai_compatible"
            [[models]]
            id = "m"
            provider = "b"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let errs = config.validate();
        assert!(!errs.is_empty());
        assert!(errs[0].message.contains("unknown provider"));
    }

    #[test]
    fn shipped_example_config_parses_and_validates() {
        // The example references env:OPENAI_API_KEY; supply a placeholder so deserialization
        // exercises the same secret path as a configured deployment.
        std::env::set_var("OPENAI_API_KEY", "phoenix-test-api-key");
        let raw = include_str!("../../../phoenix.toml.example");
        let config: Config = toml::from_str(raw).unwrap();
        let errors = config.validate();
        assert!(errors.is_empty(), "example config errors: {errors:?}");
    }

    #[test]
    fn shell_access_requires_an_explicit_bounded_allowlist() {
        let mut config = Config::default();
        config.security.allow_shell = true;
        config.security.process_sandbox = ProcessSandboxMode::TrustedLocal;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "tools.shell_allowlist"));

        config.tools.shell_allowlist = vec!["cargo".into(), "cargo".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.message.contains("duplicate")));

        config.tools.shell_allowlist = vec!["C:\\Windows\\System32\\cmd.exe".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.message.contains("bare executable names")));

        config.tools.shell_allowlist = vec!["cargo".into(), "git".into()];
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "tools.shell_allowlist"));
        config.security.process_sandbox = ProcessSandboxMode::OsEnforced;
        let rejected = config
            .validate()
            .iter()
            .any(|error| error.path == "security.process_sandbox");
        assert_eq!(rejected, !phoenix_sandbox::backend_available());
        config.security.process_sandbox = ProcessSandboxMode::TrustedLocal;
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "security.process_sandbox"));
    }

    #[test]
    fn security_config_rejects_unknown_fields_and_legacy_shell_without_explicit_mode() {
        assert!(toml::from_str::<Config>("[security]\nallow_shell = true\n").is_ok());
        let legacy: Config =
            toml::from_str("[security]\nallow_shell = true\n[tools]\nshell_allowlist = ['echo']\n")
                .unwrap();
        assert!(legacy
            .validate()
            .iter()
            .any(|error| error.path == "security.process_sandbox"));
        assert!(
            toml::from_str::<Config>("[security]\nprocess_sandox = 'trusted_local'\n").is_err()
        );
        assert!(toml::from_str::<Config>("[tools]\nshell_allowlilst = ['echo']\n").is_err());
    }

    #[test]
    fn sandbox_host_patterns_and_scope_are_validated() {
        let mut config = Config::default();
        config.security.sandbox_allowed_hosts = vec!["   ".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "security.sandbox_allowed_hosts"));

        config.security.sandbox_allowed_hosts =
            vec!["**.example.com".into(), "*.api.example.com".into()];
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "security.sandbox_allowed_hosts"));

        let scope: Config = toml::from_str("[security]\nsandbox_mode = 'read-only'\n").unwrap();
        assert_eq!(
            scope.security.sandbox_mode,
            phoenix_sandbox::SandboxScope::ReadOnly
        );
        assert!(toml::from_str::<Config>("[security]\nsandbox_mode = 'nonsense'\n").is_err());
        assert!(Config::default().security.sandbox_network_access);
        assert!(toml::from_str::<Config>("[security]\nsandbox_exclude_unknown = true\n").is_err());
    }

    #[test]
    fn profiles_and_overrides_layer_over_the_base_document() {
        let base = r#"
default_model = "base-model"

[[providers]]
id = "p"
kind = "open_ai_compatible"
base_url = "http://localhost:8080/v1"

[profiles.fast]
default_model = "fast-model"

[security]
read_only = true
"#;
        let path = std::path::Path::new("phoenix.toml");
        let options = ConfigLoadOptions {
            profile: Some("fast".into()),
            overrides: vec!["security.read_only=false".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert_eq!(config.default_model.as_deref(), Some("fast-model"));
        // The override wins over the profile layer, which wins over the base document.
        assert!(!config.security.read_only);
        assert_eq!(config.providers.len(), 1);

        // An unknown profile is an error, not a silent no-op.
        let options = ConfigLoadOptions {
            profile: Some("missing".into()),
            ..ConfigLoadOptions::default()
        };
        let error = Config::from_toml_layers(path, base, &options).unwrap_err();
        assert!(error.to_string().contains("missing"));
    }

    #[test]
    fn config_overrides_reject_unknown_keys_and_parse_toml_values() {
        let base = "[security]\nread_only = true\n";
        let path = std::path::Path::new("phoenix.toml");
        let options = ConfigLoadOptions {
            overrides: vec!["security.read_only=false".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert!(!config.security.read_only);

        // A bare word is a literal string; a quoted one is a string too.
        let options = ConfigLoadOptions {
            overrides: vec!["default_model=my-model".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert_eq!(config.default_model.as_deref(), Some("my-model"));

        // An unknown top-level key is rejected with the recognized key list.
        let options = ConfigLoadOptions {
            overrides: vec!["nonsense=1".into()],
            ..ConfigLoadOptions::default()
        };
        let error = Config::from_toml_layers(path, base, &options).unwrap_err();
        assert!(error.to_string().contains("nonsense"));

        // A missing `=` is a clear error.
        let options = ConfigLoadOptions {
            overrides: vec!["security.read_only".into()],
            ..ConfigLoadOptions::default()
        };
        assert!(Config::from_toml_layers(path, base, &options).is_err());
    }

    #[test]
    fn local_providers_are_keyless_and_model_aliases_resolve() {
        let mut config = Config::default();
        let model_id = config.apply_local_provider(OLLAMA_ID).unwrap();
        assert_eq!(model_id, format!("{OLLAMA_ID}/{OLLAMA_DEFAULT_MODEL}"));
        let provider = config
            .providers
            .iter()
            .find(|p| p.id == OLLAMA_ID)
            .expect("ollama provider");
        assert!(provider.api_key.is_empty());
        assert_eq!(config.default_model.as_deref(), Some(model_id.as_str()));

        config.models[0].aliases = vec!["fast".into()];
        assert_eq!(
            config.resolve_model_id("fast").as_deref(),
            Some(model_id.as_str())
        );
        assert!(config.apply_local_provider("nonsense").is_err());
    }

    #[test]
    fn max_auto_risk_must_name_a_known_risk_level() {
        let mut config = Config::default();
        config.security.max_auto_risk = "everything".into();
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "security.max_auto_risk"));

        config.security.max_auto_risk = "destructive".into();
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "security.max_auto_risk"));
    }

    #[test]
    fn strict_mode_rejects_unknown_top_level_keys_but_accepts_known_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("phoenix.toml");
        std::fs::write(
            &path,
            "default_model = \"m\"\nmystery_section = { enabled = true }\n",
        )
        .unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        let error = Config::reject_unknown_top_level_keys(&path, &raw).unwrap_err();
        let ConfigError::Validation(errors) = error else {
            panic!("expected validation error");
        };
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, "mystery_section");
        assert!(errors[0].message.contains("strict mode"));

        // `default_model` must not be misreported even though a default Config omits it when
        // serializing (skip_serializing_if).
        let raw = "default_model = \"m\"\n[security]\nread_only = true\n";
        Config::reject_unknown_top_level_keys(&path, raw).expect("known keys are accepted");
    }

    #[test]
    fn ignore_user_config_returns_defaults_without_touching_disk() {
        let options = ConfigLoadOptions {
            ignore_user_config: true,
            strict: true,
            ..ConfigLoadOptions::default()
        };
        let config = Config::load_with_options(options).unwrap();
        assert!(config.providers.is_empty());
        assert!(config.default_model.is_none());
    }
}

/// The shared, reloadable configuration.
///
/// The agent reads the settings it needs per turn from here, so a reload takes effect on
/// the next turn rather than the next process. A configuration file that needs a restart
/// to take effect is a configuration file that gets edited wrong.
#[derive(Clone)]
pub struct LiveConfig {
    inner: std::sync::Arc<std::sync::RwLock<Config>>,
}

impl LiveConfig {
    /// A live configuration.
    pub fn new(config: Config) -> Self {
        Self {
            inner: std::sync::Arc::new(std::sync::RwLock::new(config)),
        }
    }

    /// The current configuration.
    ///
    /// A poisoned lock falls back to the last configuration that was read, rather than
    /// panicking: a configuration that cannot be read is a problem for the watcher to
    /// report, not a reason to take the agent down.
    pub fn current(&self) -> Config {
        match self.inner.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Replace the configuration.
    pub fn replace(&self, config: Config) {
        match self.inner.write() {
            Ok(mut guard) => *guard = config,
            Err(poisoned) => *poisoned.into_inner() = config,
        }
    }
}